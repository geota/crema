package coffee.crema.ui

import android.app.AlarmManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.os.PowerManager
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.SharedFlow
import java.time.Instant
import java.time.LocalDateTime
import java.time.ZoneId
import java.time.ZoneOffset
import java.time.ZonedDateTime

/**
 * The scheduled wake / sleep's alarm (`de1_domain::wake_schedule`): an exact
 * alarm for the next wake or sleep time ticks the core's schedule on time
 * while Crema runs in the background and its 30 s tick is throttled.
 *
 * It reaches only a running Crema: the receiver hands [fired] a completion,
 * which the live [PresenceController] runs the tick for; with no session
 * listening it completes at once. With Crema swiped away or killed nothing
 * happens; the settings say so ("works while Crema is open or kept connected
 * in the background"). A Bengle needs none of this: it keeps its wake windows
 * in its firmware.
 *
 * **Exact only.** `setExactAndAllowWhileIdle` needs `SCHEDULE_EXACT_ALARM`,
 * which Android 14+ denies by default for apps that aren't alarm clocks
 * (`USE_EXACT_ALARM` is reserved for those by Play policy, so Crema doesn't
 * declare it). Without it no alarm is set: an inexact one can be an hour late
 * and can't start anything in the background, so the schedule then runs only
 * while Crema is open, and the settings offer "Allow exact alarms". The
 * permission is re-checked when it changes ([ACTION_PERMISSION_CHANGED]) and
 * when Crema returns to the foreground.
 */
object ScheduleAlarm {
    private const val REQUEST_CODE = 0x5C4E

    /** How long the receiver keeps the CPU for the tick's writes. */
    const val HOLD_MS = 10_000L

    /** The platform's exact-alarm permission broadcast. */
    const val ACTION_PERMISSION_CHANGED = AlarmManager.ACTION_SCHEDULE_EXACT_ALARM_PERMISSION_STATE_CHANGED

    private val _fired = MutableSharedFlow<() -> Unit>(extraBufferCapacity = 4)

    /** Each alarm, with the completion to call once its tick's writes are out. */
    val fired: SharedFlow<() -> Unit> = _fired

    private val _permissionChanged = MutableSharedFlow<Unit>(extraBufferCapacity = 1)

    /** The exact-alarm permission changed: re-arm. */
    val permissionChanged: SharedFlow<Unit> = _permissionChanged

    /** Local wall-clock ms: Unix ms plus the zone's offset now (the schedule's clock). */
    fun localNowMs(nowUtcMs: Long = System.currentTimeMillis(), zone: ZoneId = ZoneId.systemDefault()): Long =
        nowUtcMs + zone.rules.getOffset(Instant.ofEpochMilli(nowUtcMs)).totalSeconds * 1000L

    /**
     * The Unix ms of local wall-clock [localMs]: its next valid instant after
     * [nowUtcMs]. A time the clock skips (spring forward) is the instant the
     * clock jumps; a time it repeats (fall back) is its first instance unless
     * that is past, then its second.
     */
    fun utcOf(localMs: Long, nowUtcMs: Long = System.currentTimeMillis(), zone: ZoneId = ZoneId.systemDefault()): Long {
        val ldt = LocalDateTime.ofEpochSecond(
            Math.floorDiv(localMs, 1000L),
            (Math.floorMod(localMs, 1000L) * 1_000_000L).toInt(),
            ZoneOffset.UTC,
        )
        val transition = zone.rules.getTransition(ldt)
        if (transition != null && transition.isGap) return transition.instant.toEpochMilli()
        val zdt = ZonedDateTime.ofLocal(ldt, zone, null)
        val early = zdt.withEarlierOffsetAtOverlap().toInstant().toEpochMilli()
        return if (early > nowUtcMs) early else zdt.withLaterOffsetAtOverlap().toInstant().toEpochMilli()
    }

    /** Whether exact alarms are allowed (Settings → Apps → Alarms & reminders). */
    fun canScheduleExact(context: Context): Boolean =
        context.getSystemService(AlarmManager::class.java)?.canScheduleExactAlarms() == true

    /** Set the alarm for local [nextLocalMs]; cancel it when there's none or
     *  exact alarms aren't allowed. */
    fun arm(context: Context, nextLocalMs: Long?) {
        val am = context.getSystemService(AlarmManager::class.java) ?: return
        val pi = PendingIntent.getBroadcast(
            context,
            REQUEST_CODE,
            Intent(context, ScheduleAlarmReceiver::class.java),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        if (nextLocalMs == null || !am.canScheduleExactAlarms()) {
            am.cancel(pi)
            return
        }
        runCatching { am.setExactAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, utcOf(nextLocalMs), pi) }
    }

    /** Hand the alarm to the running session; complete at once when none listens. */
    internal fun fire(done: () -> Unit) {
        if (_fired.subscriptionCount.value == 0 || !_fired.tryEmit(done)) done()
    }

    internal fun notePermissionChanged() {
        _permissionChanged.tryEmit(Unit)
    }
}

/** The alarm's receiver: keeps the CPU (a short wake lock and `goAsync`) until
 *  the running session's tick has sent its writes, or [ScheduleAlarm.HOLD_MS]. */
class ScheduleAlarmReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent?) {
        if (intent?.action == ScheduleAlarm.ACTION_PERMISSION_CHANGED) {
            ScheduleAlarm.notePermissionChanged()
            return
        }
        val pending = goAsync()
        val lock = context.getSystemService(PowerManager::class.java)
            ?.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "crema:schedule")
            ?.apply { acquire(ScheduleAlarm.HOLD_MS) }
        val once = java.util.concurrent.atomic.AtomicBoolean(false)
        ScheduleAlarm.fire {
            if (once.compareAndSet(false, true)) {
                runCatching { if (lock?.isHeld == true) lock.release() }
                pending.finish()
            }
        }
    }
}
