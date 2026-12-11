package coffee.crema.headless

import android.app.AlarmManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.util.Log
import androidx.annotation.VisibleForTesting
import coffee.crema.core.MachineSchedule
import coffee.crema.core.hasCupWarmer
import coffee.crema.persist.SafeFile
import coffee.crema.persist.SafeLoad
import coffee.crema.settings.AppPrefs
import coffee.crema.settings.SettingsStore
import coffee.crema.settings.decodePrefs
import coffee.crema.ui.coreJson
import java.io.File
import java.time.ZoneId
import java.util.Locale

/**
 * The scheduled wake's exact alarm for a classic DE1 (B1-4, session-holder
 * deep dive §7.4). One `setExactAndAllowWhileIdle(RTC_WAKEUP)` for the next
 * wake ([WakeAlarmTimes.next]) to [WakeAlarmReceiver], which starts a
 * headless window that hands the occurrence to the core. The alarm is only
 * a trigger: the core decides whether the occurrence still wakes the
 * machine (the schedule it loaded from the prefs, its grace, its latch), and
 * the window's PowerIntent ask is the only thing that writes.
 *
 * It arms only on the device holding the DE1 (a normal device or a hub,
 * never a remote or a replay), for a paired DE1 last seen as a classic one
 * (a Bengle keeps its wake windows in its firmware), with exact-alarm
 * access (without it the schedule wakes only while Crema runs, B1-alarm; no
 * inexact alarm). Re-armed, idempotently, from the prefs as committed: on
 * every prefs save (an edit, a pairing, a role change), the model learned
 * on a link, boot, a clock or zone change, a package replace, the
 * exact-alarm permission changing, and after each alarm.
 *
 * Its own file, device-local and never backed up: the DE1 model it last saw
 * and the alarm armed.
 */
internal object WakeAlarms {
    const val ACTION_WAKE = "coffee.crema.headless.SCHEDULED_WAKE"
    const val EXTRA_OCCURRENCE = "coffee.crema.headless.OCCURRENCE_LOCAL_MS"
    const val EXTRA_DUE = "coffee.crema.headless.DUE_UTC_MS"
    const val FILE = "classic-wake-alarm"
    private const val KEY_ADDRESS = "address"
    private const val KEY_MODEL = "model"
    private const val KEY_OCCURRENCE = "armedOccurrence"
    private const val KEY_AT = "armedAt"
    private const val REQUEST = 0x5201
    private const val TAG = "WakeAlarms"

    @VisibleForTesting
    internal var wallNow: () -> Long = System::currentTimeMillis

    @VisibleForTesting
    internal var zone: () -> ZoneId = ZoneId::systemDefault

    /** What arming reads: the schedule and the device it belongs to. */
    data class Plan(val schedule: MachineSchedule?, val address: String?, val role: String, val replay: Boolean) {
        companion object {
            fun of(p: AppPrefs) = Plan(p.machineSchedule, p.de1Address, p.proxyRole, p.replayPrimary)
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
    fun armed(context: Context): WakeInstant? = runCatching {
        val prefs = file(context)
        if (!prefs.contains(KEY_OCCURRENCE)) return null
        WakeInstant(prefs.getLong(KEY_OCCURRENCE, 0L), prefs.getLong(KEY_AT, 0L))
    }.getOrNull()

    /** Re-arm from the committed prefs. [force]: arm again even if the same
     *  wake is armed (the system dropped it: boot, a package replace). */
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
        val next = plan?.takeIf { eligible(context, it) }?.schedule?.let { WakeAlarmTimes.next(it, wallNow(), zone()) }
        if (!force && next == armed(context)) return
        cancel(context)
        if (next == null) return
        val alarms = alarms(context) ?: return
        val pi = PendingIntent.getBroadcast(
            context,
            REQUEST,
            Intent(context, WakeAlarmReceiver::class.java)
                .setAction(ACTION_WAKE)
                .putExtra(EXTRA_OCCURRENCE, next.occurrenceLocalMs)
                .putExtra(EXTRA_DUE, next.atUtcMs),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        runCatching { alarms.setExactAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, next.atUtcMs, pi) }
            .onSuccess {
                file(context).edit().putLong(KEY_OCCURRENCE, next.occurrenceLocalMs).putLong(KEY_AT, next.atUtcMs).apply()
                Log.i(TAG, "Scheduled wake armed")
            }
            .onFailure { Log.w(TAG, "Scheduled wake not armed", it) }
    }

    /** The armed alarm went off: it is no longer armed. */
    @Synchronized
    fun fired(context: Context) {
        runCatching { file(context).edit().remove(KEY_OCCURRENCE).remove(KEY_AT).apply() }
    }

    private fun eligible(context: Context, plan: Plan): Boolean =
        plan.schedule?.enabled == true &&
            !plan.replay &&
            plan.role in setOf("normal", "primary") &&
            !plan.address.isNullOrBlank() &&
            classic(context, plan.address) &&
            exactAllowed(context)

    private fun cancel(context: Context) {
        file(context).edit().remove(KEY_OCCURRENCE).remove(KEY_AT).apply()
        val pi = PendingIntent.getBroadcast(
            context,
            REQUEST,
            Intent(context, WakeAlarmReceiver::class.java).setAction(ACTION_WAKE),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_NO_CREATE,
        ) ?: return
        runCatching { alarms(context)?.cancel(pi) }
        pi.cancel()
    }

    /** The prefs as committed: never a backup, a migration or a default. */
    private fun committedPlan(context: Context): Plan? {
        val read = SafeFile.peek(File(context.filesDir, SettingsStore.FILE_NAME)) { decodePrefs(coreJson, it) }
        return (read as? SafeLoad.Loaded)?.takeIf { it.recoveredFrom == null }?.value?.let(Plan::of)
    }
}
