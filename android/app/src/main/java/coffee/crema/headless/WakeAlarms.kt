package coffee.crema.headless

import android.app.AlarmManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.util.Log
import androidx.annotation.VisibleForTesting
import coffee.crema.core.MachineSchedule
import coffee.crema.core.ScheduleLatch
import coffee.crema.core.ScheduleTicket
import coffee.crema.core.hasCupWarmer
import coffee.crema.persist.SafeFile
import coffee.crema.persist.SafeLoad
import coffee.crema.settings.AppPrefs
import coffee.crema.settings.SettingsStore
import coffee.crema.settings.decodePrefs
import coffee.crema.settings.sanitizeCommonSettings
import coffee.crema.settings.toCommonSettings
import coffee.crema.ui.coreJson
import java.io.File
import java.time.ZoneId
import java.util.Locale
import kotlinx.serialization.builtins.nullable

/**
 * The scheduled wake's exact alarm for a classic DE1 (B1-4, session-holder
 * deep dive §7.4), and the unattended wake's sleep backstop. One
 * `setExactAndAllowWhileIdle(RTC_WAKEUP)` for the next wake
 * ([WakeAlarmTimes.next]) to [WakeAlarmReceiver], which starts a headless
 * window that hands the alarm's [ScheduleTicket] to the core. The alarm is
 * only a trigger with its own authority: the core admits a wake only for the
 * schedule revision it was armed under, the DE1 it was armed for (seen as a
 * classic one), inside the grace after its instant, and as the tick would
 * fire it (its selection and its latch); the window's PowerIntent ask is the
 * only thing that writes.
 *
 * It arms only on the device holding the DE1 (a normal device or a hub,
 * never a remote or a replay), for a paired DE1 last seen as a classic one
 * (a Bengle keeps its wake windows in its firmware), with exact-alarm
 * access (without it the schedule wakes only while Crema runs, B1-alarm; no
 * inexact alarm). Re-armed, idempotently, from the prefs as committed: on
 * every prefs save (an edit, a pairing, a role change), the model learned
 * on a link, boot, a clock or zone change, a package replace, the
 * exact-alarm permission changing, and after each alarm. The revision moves
 * on with every committed change to the schedule, so an alarm already on its
 * way when the schedule changed (even back again) is refused.
 *
 * Its own file, device-local and never backed up: the DE1 model it last saw,
 * the alarm armed, the schedule revision, the core's occurrence latch (kept
 * across a restart, so an occurrence never fires twice), and the backstop.
 */
internal object WakeAlarms {
    const val ACTION_WAKE = "coffee.crema.headless.SCHEDULED_WAKE"
    const val ACTION_BACKSTOP = "coffee.crema.headless.SLEEP_BACKSTOP"
    const val EXTRA_OCCURRENCE = "coffee.crema.headless.OCCURRENCE_LOCAL_MS"
    const val EXTRA_DUE = "coffee.crema.headless.DUE_UTC_MS"
    const val EXTRA_REVISION = "coffee.crema.headless.SCHEDULE_REVISION"
    const val EXTRA_MACHINE = "coffee.crema.headless.MACHINE"
    const val FILE = "classic-wake-alarm"
    private const val KEY_ADDRESS = "address"
    private const val KEY_MODEL = "model"
    private const val KEY_OCCURRENCE = "armedOccurrence"
    private const val KEY_AT = "armedAt"
    private const val KEY_ARMED_REVISION = "armedRevision"
    private const val KEY_ARMED_MACHINE = "armedMachine"
    private const val KEY_SCHEDULE = "schedule"
    private const val KEY_REVISION = "revision"
    private const val KEY_LATCH_WAKE = "latchWake"
    private const val KEY_LATCH_SLEEP = "latchSleep"
    private const val KEY_BACKSTOP = "backstopAt"
    private const val REQUEST = 0x5201
    private const val REQUEST_BACKSTOP = 0x5202

    /** How long after the unattended cap the backstop fires: the live
     *  core's own sleep goes first. */
    const val BACKSTOP_MARGIN_MS = 2 * 60_000L
    private const val TAG = "WakeAlarms"

    @VisibleForTesting
    internal var wallNow: () -> Long = System::currentTimeMillis

    @VisibleForTesting
    internal var zone: () -> ZoneId = ZoneId::systemDefault

    /** What arming reads: the schedule and the device it belongs to. */
    data class Plan(val schedule: MachineSchedule?, val address: String?, val role: String, val replay: Boolean) {
        companion object {
            /** The schedule as a load reads it back (the core's sanitizer),
             *  so a snapshot and the same prefs read from the file arm alike
             *  and share a revision. */
            fun of(p: AppPrefs) = Plan(
                runCatching { sanitizeCommonSettings(p.toCommonSettings()).machineSchedule }.getOrDefault(p.machineSchedule),
                p.de1Address,
                p.proxyRole,
                p.replayPrimary,
            )
        }
    }

    private fun file(context: Context) = context.getSharedPreferences(FILE, Context.MODE_PRIVATE)

    private fun alarms(context: Context) = context.getSystemService(AlarmManager::class.java)

    /** Crema may set exact alarms (special access on 12+, B1-alarm). */
    fun exactAllowed(context: Context): Boolean = runCatching { alarms(context)?.canScheduleExactAlarms() == true }.getOrDefault(false)

    /** The DE1 at [address] reported model [model] on a ready link. A change re-arms. */
    @Synchronized
    fun noteModel(context: Context, address: String, model: UInt) {
        val key = address.uppercase(Locale.ROOT)
        val changed = runCatching {
            val prefs = file(context)
            val same = prefs.getString(KEY_ADDRESS, null) == key && prefs.getLong(KEY_MODEL, -1L) == model.toLong()
            if (!same) prefs.edit().putString(KEY_ADDRESS, key).putLong(KEY_MODEL, model.toLong()).apply()
            !same
        }.getOrDefault(false)
        if (changed) rearm(context)
    }

    /** The DE1 at [address] was last seen as a classic DE1 (known, not a Bengle). */
    @Synchronized
    fun classic(context: Context, address: String?): Boolean = runCatching {
        val prefs = file(context)
        val model = prefs.getLong(KEY_MODEL, -1L)
        address != null && prefs.getString(KEY_ADDRESS, null) == address.uppercase(Locale.ROOT) &&
            model > 0 && !hasCupWarmer(model.toUInt())
    }.getOrDefault(false)

    /** What is armed now, or null. */
    @Synchronized
    fun armed(context: Context): ScheduleTicket? = runCatching {
        val prefs = file(context)
        if (!prefs.contains(KEY_OCCURRENCE)) return null
        ScheduleTicket(
            prefs.getLong(KEY_OCCURRENCE, 0L),
            prefs.getLong(KEY_AT, 0L),
            prefs.getLong(KEY_ARMED_REVISION, 0L).toULong(),
            prefs.getString(KEY_ARMED_MACHINE, "") ?: "",
        )
    }.getOrNull()

    /** The schedule revision as committed: what an alarm armed now carries
     *  and what the core checks a handed-over ticket against. */
    @Synchronized
    fun revision(context: Context): ULong = runCatching { file(context).getLong(KEY_REVISION, 0L).toULong() }.getOrDefault(0uL)

    /** The revision for committed [schedule]: moved on when it differs from
     *  the last one seen (an edit, a turn off and on again, a restore). */
    @Synchronized
    private fun revisionFor(context: Context, schedule: MachineSchedule?): ULong {
        val prefs = file(context)
        val text = coreJson.encodeToString(MachineSchedule.serializer().nullable, schedule)
        val current = prefs.getLong(KEY_REVISION, 0L)
        if (prefs.getString(KEY_SCHEDULE, null) == text) return current.toULong()
        val next = current + 1
        prefs.edit().putString(KEY_SCHEDULE, text).putLong(KEY_REVISION, next).commit()
        return next.toULong()
    }

    /**
     * Reconcile the alarm with the committed prefs (B1-4 review 11): the
     * prefs are read inside the same lock as the arm, so a re-arm that read
     * older prefs can never land after a newer one and undo it. [force]: set
     * the alarm again even if it is armed (the system dropped it: boot, a
     * package replace).
     */
    @Synchronized
    fun rearm(context: Context, force: Boolean = false) = arm(context, runCatching { committedPlan(context) }.getOrNull(), force)

    /**
     * Arm the next wake for [plan], replacing any other; disarm for a plan
     * that can't arm (null: no prefs). [force]: see [rearm].
     */
    @Synchronized
    fun arm(context: Context, plan: Plan?, force: Boolean = false) {
        // Never fails its caller (a prefs save, a receiver): a wake that
        // can't be armed only wakes while Crema runs.
        runCatching { armNow(context, plan, force) }.onFailure { Log.w(TAG, "Scheduled wake not armed", it) }
    }

    private fun armNow(context: Context, plan: Plan?, force: Boolean) {
        val revision = revisionFor(context, plan?.schedule)
        val next = plan?.takeIf { eligible(context, it) }?.let { p ->
            p.schedule?.let { WakeAlarmTimes.next(it, wallNow(), zone()) }?.let {
                ScheduleTicket(it.occurrenceLocalMs, it.atUtcMs, revision, p.address.orEmpty().uppercase(Locale.ROOT))
            }
        }
        // The record is only what was last set: whether the system still
        // holds the alarm is asked of it (B1-4 review 12). A dropped alarm
        // is set again; a set one with no record (a crash between the two)
        // is replaced or cancelled.
        if (!force && next == armed(context) && (next != null) == pending(context)) return
        cancel(context)
        if (next == null) return
        val alarms = alarms(context) ?: return
        val pi = PendingIntent.getBroadcast(
            context,
            REQUEST,
            Intent(context, WakeAlarmReceiver::class.java)
                .setAction(ACTION_WAKE)
                .putExtra(EXTRA_OCCURRENCE, next.occurrenceMs)
                .putExtra(EXTRA_DUE, next.dueUtcMs)
                .putExtra(EXTRA_REVISION, next.revision.toLong())
                .putExtra(EXTRA_MACHINE, next.machine),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        runCatching { alarms.setExactAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, next.dueUtcMs, pi) }
            .onSuccess {
                file(context).edit()
                    .putLong(KEY_OCCURRENCE, next.occurrenceMs)
                    .putLong(KEY_AT, next.dueUtcMs)
                    .putLong(KEY_ARMED_REVISION, next.revision.toLong())
                    .putString(KEY_ARMED_MACHINE, next.machine)
                    .commit()
                Log.i(TAG, "Scheduled wake armed")
            }
            .onFailure { Log.w(TAG, "Scheduled wake not armed", it) }
    }

    /** The ticket an alarm's intent carries, or null for a malformed one. */
    fun ticketOf(intent: Intent): ScheduleTicket? {
        val occurrence = intent.getLongExtra(EXTRA_OCCURRENCE, Long.MIN_VALUE)
        val due = intent.getLongExtra(EXTRA_DUE, Long.MIN_VALUE)
        val revision = intent.getLongExtra(EXTRA_REVISION, -1L)
        val machine = intent.getStringExtra(EXTRA_MACHINE)
        if (occurrence == Long.MIN_VALUE || due == Long.MIN_VALUE || revision < 0 || machine.isNullOrBlank()) return null
        return ScheduleTicket(occurrence, due, revision.toULong(), machine)
    }

    /**
     * An alarm went off with [ticket]: true, the armed record cleared, only
     * if it is the alarm armed now and the committed prefs still arm it (B1-4
     * review 13). Anything else is a stale alarm, dropped, leaving a newer
     * alarm's record alone.
     */
    @Synchronized
    fun claim(context: Context, ticket: ScheduleTicket): Boolean = runCatching {
        if (armed(context) != ticket) return@runCatching false
        val plan = committedPlan(context) ?: return@runCatching false
        val ok = eligible(context, plan) &&
            plan.address.orEmpty().uppercase(Locale.ROOT) == ticket.machine &&
            revisionFor(context, plan.schedule) == ticket.revision
        file(context).edit().remove(KEY_OCCURRENCE).remove(KEY_AT).remove(KEY_ARMED_REVISION).remove(KEY_ARMED_MACHINE).apply()
        ok
    }.getOrDefault(false)

    private fun eligible(context: Context, plan: Plan): Boolean =
        plan.schedule?.enabled == true &&
            !plan.replay &&
            plan.role in setOf("normal", "primary") &&
            !plan.address.isNullOrBlank() &&
            classic(context, plan.address) &&
            exactAllowed(context)

    /** Whether the system holds Crema's wake alarm: its PendingIntent
     *  exists (a force stop, a reboot or a package replace drops it with
     *  the alarm). */
    private fun pending(context: Context): Boolean = PendingIntent.getBroadcast(
        context,
        REQUEST,
        Intent(context, WakeAlarmReceiver::class.java).setAction(ACTION_WAKE),
        PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_NO_CREATE,
    ) != null

    private fun cancel(context: Context) {
        file(context).edit().remove(KEY_OCCURRENCE).remove(KEY_AT).remove(KEY_ARMED_REVISION).remove(KEY_ARMED_MACHINE).apply()
        val pi = PendingIntent.getBroadcast(
            context,
            REQUEST,
            Intent(context, WakeAlarmReceiver::class.java).setAction(ACTION_WAKE),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_NO_CREATE,
        ) ?: return
        runCatching { alarms(context)?.cancel(pi) }
        pi.cancel()
    }

    /**
     * Erase all data: neither alarm stays armed, and nothing is kept of the
     * DE1 it was armed for, the schedule or the latch. True when the file is
     * empty; a later prefs save starts it again, as on a new install.
     */
    @Synchronized
    fun erase(context: Context): Boolean {
        runCatching { cancel(context) }
        runCatching {
            backstopIntent(context, PendingIntent.FLAG_NO_CREATE)?.let { pi ->
                runCatching { alarms(context)?.cancel(pi) }
                pi.cancel()
            }
        }
        return runCatching { file(context).edit().clear().commit() }.getOrDefault(false)
    }

    /** The prefs as committed: never a backup, a migration or a default. */
    private fun committedPlan(context: Context): Plan? {
        val read = SafeFile.peek(File(context.filesDir, SettingsStore.FILE_NAME)) { decodePrefs(coreJson, it) }
        return (read as? SafeLoad.Loaded)?.takeIf { it.recoveredFrom == null }?.value?.let(Plan::of)
    }

    // ── The occurrence latch (B1-4 review 3) ────────────────────────────────

    /** Keep the core's latch, at once (before the write its fire carries). */
    @Synchronized
    fun saveLatch(context: Context, latch: ScheduleLatch) {
        runCatching {
            val edit = file(context).edit()
            latch.wake?.let { edit.putLong(KEY_LATCH_WAKE, it) }
            latch.sleep?.let { edit.putLong(KEY_LATCH_SLEEP, it) }
            edit.commit()
        }
    }

    /** The latch kept from earlier runs, for a new core. */
    @Synchronized
    fun latch(context: Context): ScheduleLatch = runCatching {
        val prefs = file(context)
        ScheduleLatch(
            prefs.getLong(KEY_LATCH_WAKE, 0L).takeIf { prefs.contains(KEY_LATCH_WAKE) },
            prefs.getLong(KEY_LATCH_SLEEP, 0L).takeIf { prefs.contains(KEY_LATCH_SLEEP) },
        )
    }.getOrDefault(ScheduleLatch(null, null))

    // ── The unattended wake's sleep backstop (B1-4 review 4) ────────────────

    /**
     * A wake nobody watches went out: if Crema's process dies before its cap
     * ([capMin] minutes unused, X36) sleeps the machine, this alarm starts a
     * headless window that asks the Sleep (through the core's PowerIntent,
     * like the widget's). Kept in the file, so a boot or a package replace
     * arms it again. Exact where Crema may set exact alarms, else as close as
     * Android allows: a sleep late is better than none.
     */
    @Synchronized
    fun noteUnattendedWake(context: Context, capMin: Int) {
        armBackstop(context, wallNow() + capMin * 60_000L + BACKSTOP_MARGIN_MS)
    }

    /** Arm the backstop for UTC [atMs], replacing any. */
    @Synchronized
    fun armBackstop(context: Context, atMs: Long) {
        runCatching {
            file(context).edit().putLong(KEY_BACKSTOP, atMs).commit()
            setBackstop(context, atMs)
        }.onFailure { Log.w(TAG, "Sleep backstop not armed", it) }
    }

    /** The user took over, or the machine was seen asleep: no backstop. */
    @Synchronized
    fun cancelBackstop(context: Context) {
        runCatching {
            val prefs = file(context)
            if (!prefs.contains(KEY_BACKSTOP)) return@runCatching
            prefs.edit().remove(KEY_BACKSTOP).commit()
            backstopIntent(context, PendingIntent.FLAG_NO_CREATE)?.let { pi ->
                runCatching { alarms(context)?.cancel(pi) }
                pi.cancel()
            }
            Log.i(TAG, "Sleep backstop cancelled")
        }
    }

    /** When the backstop fires, UTC ms, or null with none. */
    @Synchronized
    fun backstopAt(context: Context): Long? = runCatching {
        val prefs = file(context)
        prefs.getLong(KEY_BACKSTOP, 0L).takeIf { prefs.contains(KEY_BACKSTOP) }
    }.getOrNull()

    /** The backstop went off: it is no longer armed. */
    @Synchronized
    fun backstopFired(context: Context) {
        runCatching { file(context).edit().remove(KEY_BACKSTOP).commit() }
    }

    /** The system dropped the alarms (boot, a package replace): the backstop
     *  again, at once if its time passed. */
    @Synchronized
    fun rearmBackstop(context: Context) {
        backstopAt(context)?.let { at -> runCatching { setBackstop(context, maxOf(at, wallNow())) } }
    }

    private fun backstopIntent(context: Context, flags: Int): PendingIntent? = PendingIntent.getBroadcast(
        context,
        REQUEST_BACKSTOP,
        Intent(context, WakeAlarmReceiver::class.java).setAction(ACTION_BACKSTOP),
        PendingIntent.FLAG_IMMUTABLE or flags,
    )

    private fun setBackstop(context: Context, atMs: Long) {
        val alarms = alarms(context) ?: return
        val pi = backstopIntent(context, PendingIntent.FLAG_UPDATE_CURRENT) ?: return
        if (exactAllowed(context)) {
            alarms.setExactAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, atMs, pi)
        } else {
            alarms.setAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, atMs, pi)
        }
        Log.i(TAG, "Sleep backstop armed")
    }
}
