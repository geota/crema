package coffee.crema.headless

import android.app.AlarmManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.util.Log
import coffee.crema.core.MachineSchedule
import coffee.crema.core.isClassicModel
import coffee.crema.settings.AppPrefs
import coffee.crema.ui.ScheduleClock
import coffee.crema.ui.coreJson
import kotlinx.serialization.Serializable
import java.time.ZoneId
import java.util.Locale
import java.util.UUID

/** The committed settings which make a wake authoritative on this device. */
@Serializable
internal data class WakeAlarmConfig(val address: String, val role: String, val schedule: MachineSchedule) {
    companion object {
        fun of(address: String?, role: String, replay: Boolean, schedule: MachineSchedule?): WakeAlarmConfig? {
            if (role !in setOf("normal", "primary") || replay) return null
            val rows = schedule ?: MachineSchedule(enabled = false)
            // Core serde writes default vectors as [], whereas untouched
            // generated Kotlin rows use null. They are the same schedule;
            // a disk round trip must not look like an owner edit.
            val canonical = rows.copy(
                wakes = rows.wakes.orEmpty().map { it.copy(days = it.days.orEmpty()) },
                sleeps = rows.sleeps.orEmpty().map { it.copy(days = it.days.orEmpty()) },
            )
            return address?.takeIf { it.isNotBlank() }?.let {
                WakeAlarmConfig(it.uppercase(Locale.ROOT), role, canonical)
            }
        }

        fun of(prefs: AppPrefs) = of(prefs.de1Address, prefs.proxyRole, prefs.replayPrimary, prefs.machineSchedule)
    }
}

/** Immutable receipt, bound to this committed schedule revision and DE1. */
@Serializable
data class WakeAlarmToken(
    val generation: String,
    val address: String,
    val model: UInt,
    val instant: WakeInstant,
) {
    override fun toString() = "WakeAlarmToken(redacted)"
}

@Serializable
private data class ArmedWake(val id: String, val token: WakeAlarmToken)

@Serializable
private data class WakeAlarmState(
    val config: WakeAlarmConfig? = null,
    val invalidated: Boolean = false,
    // The latest desired configuration and the process which prepared it.
    // Null is a valid desired config (unpair/remote), distinguished by invalidated.
    val desired: WakeAlarmConfig? = null,
    val preparingProcess: String? = null,
    // A restart found that the latest desired edit never reached disk. Only
    // an explicit new schedule edit may settle this, not an unrelated save.
    val recoveryBlocked: Boolean = false,
    val generation: String = "",
    val model: UInt? = null,
    // An edit moves this floor forward; a fresh VM does not. Claims advance
    // it before any core output can be generated or dispatched.
    val highWater: Long = Long.MIN_VALUE,
    val armed: ArmedWake? = null,
)

/** One process-wide alarm and occurrence latch. Unlike app prefs this small
 * device-local journal is never backed up or restored. A failed commit or
 * unreadable journal cannot authorize a wake. Neither a VM teardown nor a
 * clock rollback resets its high-water. */
internal object WakeAlarms {
    private const val WAKE_JOURNAL = "classic-wake-alarm"
    private const val STATE = "state"
    private const val TAG = "WakeAlarms"
    const val ACTION_WAKE = "coffee.crema.headless.SCHEDULED_WAKE"

    @androidx.annotation.VisibleForTesting
    internal var wallNow: () -> Long = System::currentTimeMillis

    private fun statePrefs(context: Context) = context.getSharedPreferences(WAKE_JOURNAL, Context.MODE_PRIVATE)
    private fun read(context: Context): WakeAlarmState? = runCatching {
        val value = statePrefs(context).getString(STATE, null)
        if (value == null) WakeAlarmState() else coreJson.decodeFromString(WakeAlarmState.serializer(), value)
    }.onFailure { Log.w(TAG, "Wake occurrence journal unreadable") }.getOrNull()

    private fun save(context: Context, state: WakeAlarmState): Boolean = runCatching {
        statePrefs(context).edit().putString(STATE, coreJson.encodeToString(WakeAlarmState.serializer(), state)).commit()
    }.getOrDefault(false)

    private fun newId() = UUID.randomUUID().toString()
    @androidx.annotation.VisibleForTesting
    internal var processId = newId()
    private fun alarms(context: Context) = requireNotNull(context.getSystemService(AlarmManager::class.java))
    fun exactAllowed(context: Context): Boolean = runCatching { alarms(context).canScheduleExactAlarms() }.getOrDefault(false)

    private fun alarmIntent(context: Context, id: String) = Intent(context, WakeAlarmReceiver::class.java)
        .setAction(ACTION_WAKE).setData(Uri.fromParts("crema-wake", id, null))

    private fun cancel(context: Context, armed: ArmedWake?) {
        if (armed == null) return
        runCatching {
            PendingIntent.getBroadcast(context, 0, alarmIntent(context, armed.id), PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_NO_CREATE)?.let {
                alarms(context).cancel(it)
                it.cancel()
            }
        }.onFailure { Log.w(TAG, "Could not cancel scheduled wake") }
    }

    private fun rotate(context: Context, old: WakeAlarmState, config: WakeAlarmConfig?, invalidated: Boolean): WakeAlarmState {
        cancel(context, old.armed)
        return old.copy(
            config = config,
            invalidated = invalidated,
            desired = null,
            preparingProcess = null,
            recoveryBlocked = false,
            generation = newId(),
            model = old.model.takeIf { old.config?.address == config?.address && config != null },
            highWater = maxOf(old.highWater, ScheduleClock.localNowMs(wallNow())),
            armed = null,
        )
    }

    /** A change is immediately disarmed, even while its numbered preference save is queued. */
    @Synchronized
    fun beforePrefsSave(context: Context, config: WakeAlarmConfig?, settleRecovery: Boolean = false): String? {
        val old = read(context) ?: return null
        if (!old.invalidated && old.config == config) return old.generation
        if (old.invalidated && (old.recoveryBlocked || old.preparingProcess != processId) && !settleRecovery) return null
        if (old.invalidated && !old.recoveryBlocked && old.preparingProcess == processId && old.desired == config) return old.generation
        val next = rotate(context, old, old.config, invalidated = true).copy(
            desired = config,
            preparingProcess = processId,
        )
        return next.generation.takeIf { save(context, next) }
    }

    /** Only the latest prepared revision may clear its invalidation. An
     * older asynchronous save, or a boot/clock/permission/foreground read
     * of the old disk value, must not rearm that version. After a restart,
     * recover only if the desired change actually reached the committed file. */
    @Synchronized
    fun committed(context: Context, config: WakeAlarmConfig?, force: Boolean = false, clockChanged: Boolean = false,
                  revision: String? = null) {
        val old = read(context) ?: return
        if (old.invalidated) {
            if (old.recoveryBlocked) return
            if (old.preparingProcess == processId) {
                if (revision != old.generation || config != old.desired) return
            } else if (config != old.desired) {
                save(context, old.copy(recoveryBlocked = true))
                return
            }
        } else if (revision != null && revision != old.generation) {
            return
        }
        val next = if (old.invalidated || old.config != config || clockChanged) rotate(context, old, config, invalidated = false) else old
        if (next != old && !save(context, next)) return
        armNext(context, next, force)
    }

    /** A wake edit is still uncommitted; no classic scheduled wake is authorized. */
    @Synchronized
    fun savePending(context: Context): Boolean = read(context)?.invalidated != false

    /** Learned only on a ready link to the remembered address. A model
     * change invalidates all old receipts, even if the address stayed put. */
    @Synchronized
    fun observeModel(context: Context, config: WakeAlarmConfig, address: String, model: UInt) {
        val old = read(context) ?: return
        if (old.invalidated || old.config != config || config.address != address.uppercase(Locale.ROOT) || old.model == model) return
        val next = rotate(context, old, config, invalidated = false).copy(model = model)
        if (save(context, next)) armNext(context, next, false)
    }

    @Synchronized
    fun knownClassic(context: Context, config: WakeAlarmConfig): Boolean {
        val state = read(context) ?: return false
        return state.config?.address == config.address && state.model?.let(::isClassicModel) == true
    }

    private fun token(state: WakeAlarmState, instant: WakeInstant): WakeAlarmToken? {
        val cfg = state.config ?: return null
        val model = state.model ?: return null
        if (state.invalidated || !isClassicModel(model)) return null
        return WakeAlarmToken(state.generation, cfg.address, model, instant)
    }

    private fun matches(state: WakeAlarmState, config: WakeAlarmConfig?, receipt: WakeAlarmToken, now: Long, zone: ZoneId): Boolean =
        config != null && state.config == config && token(state, receipt.instant) == receipt &&
            WakeAlarmTimes.current(config.schedule, now, zone) == receipt.instant

    private fun armNext(context: Context, state: WakeAlarmState, force: Boolean) {
        runCatching {
            val now = wallNow()
            val zone = ZoneId.systemDefault()
            val cfg = state.config
            val eligible = cfg != null && !state.invalidated && state.model?.let(::isClassicModel) == true && exactAllowed(context)
            val old = state.armed
            // An unrelated prefs save or model report must not cancel a due alarm
            // that the OS has not delivered yet. Boot/clock changes rearm afresh.
            if (!force && eligible && old != null && old.token.instant.occurrenceLocalMs > state.highWater &&
                matches(state, cfg, old.token, now, zone)) return
            val next = if (eligible) WakeAlarmTimes.next(cfg!!.schedule, now, zone, state.highWater)?.let { token(state, it) } else null
            if (!force && old?.token == next) return
            cancel(context, old)
            val armed = next?.let { ArmedWake(newId(), it) }
            if (!save(context, state.copy(armed = armed)) || armed == null) return
            // Different data identity for each token: no UPDATE_CURRENT, which
            // would relabel a delivery already queued for an earlier date.
            val pi = PendingIntent.getBroadcast(context, 0, alarmIntent(context, armed.id), PendingIntent.FLAG_IMMUTABLE)
            try {
                alarms(context).setExactAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, armed.token.instant.atUtcMs, pi)
            } catch (e: Exception) {
                cancel(context, armed)
                save(context, state.copy(armed = null))
                Log.w(TAG, "Exact scheduled wake could not be armed", e)
            }
        }.onFailure { Log.w(TAG, "Scheduled wake planning failed") }
    }

    /** A delivered immutable PI is accepted only once, and only from the
     * current committed config. No claim yet: the connection may still fail. */
    @Synchronized
    fun receive(context: Context, id: String, config: WakeAlarmConfig?): WakeAlarmToken? = runCatching {
        val old = read(context) ?: return null
        val armed = old.armed ?: return null
        if (armed.id != id) return null
        val receipt = armed.token
        val valid = exactAllowed(context) && receipt.instant.occurrenceLocalMs > old.highWater &&
            matches(old, config, receipt, wallNow(), ZoneId.systemDefault())
        cancel(context, armed)
        val next = old.copy(armed = null)
        if (!save(context, next)) return null
        armNext(context, next, false)
        receipt.takeIf { valid }
    }.getOrNull()

    /** Foreground/charging tick and alarm use exactly the same candidate and journal. */
    @Synchronized
    fun candidate(context: Context, config: WakeAlarmConfig?): WakeAlarmToken? = runCatching {
        val old = read(context) ?: return null
        if (config == null || old.config != config || old.invalidated) return null
        val instant = WakeAlarmTimes.current(config.schedule, wallNow(), ZoneId.systemDefault()) ?: return null
        if (instant.occurrenceLocalMs <= old.highWater) return null
        token(old, instant)
    }.getOrNull()

    @Synchronized
    fun pending(context: Context, config: WakeAlarmConfig?, receipt: WakeAlarmToken): Boolean = runCatching {
        val old = read(context) ?: return false
        receipt.instant.occurrenceLocalMs > old.highWater && matches(old, config, receipt, wallNow(), ZoneId.systemDefault())
    }.getOrDefault(false)

    /** The durable monotonic claim is the one admission point. If commit
     * fails, there is no write. A missed/refused attempt is not requeued. */
    @Synchronized
    fun claim(context: Context, config: WakeAlarmConfig?, receipt: WakeAlarmToken): Boolean = runCatching {
        val old = read(context) ?: return false
        if (receipt.instant.occurrenceLocalMs <= old.highWater ||
            !matches(old, config, receipt, wallNow(), ZoneId.systemDefault())) return false
        val next = old.copy(highWater = receipt.instant.occurrenceLocalMs)
        if (!save(context, next)) return false
        armNext(context, next, false)
        true
    }.getOrDefault(false)

    /** A notification may turn off the same committed schedule even after
     * its wake's grace elapsed, not a new target or edited revision. */
    @Synchronized
    fun sameRevision(context: Context, config: WakeAlarmConfig?, receipt: WakeAlarmToken): Boolean {
        val old = read(context) ?: return false
        return config != null && old.config == config && token(old, receipt.instant) == receipt
    }

    /** Recheck after the core prepares the output, at the actual shell dispatch. */
    @Synchronized
    fun claimed(context: Context, config: WakeAlarmConfig?, receipt: WakeAlarmToken): Boolean = runCatching {
        val old = read(context) ?: return false
        old.highWater == receipt.instant.occurrenceLocalMs && matches(old, config, receipt, wallNow(), ZoneId.systemDefault())
    }.getOrDefault(false)
}
