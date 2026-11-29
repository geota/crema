package coffee.crema.ui

import android.app.AlarmManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import kotlinx.coroutines.channels.BufferOverflow
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.SharedFlow
import java.util.TimeZone

/**
 * The scheduled wake / sleep's alarm (`de1_domain::wake_schedule`): set for
 * the next wake or sleep time, it ticks the core's schedule on time even
 * when the app is in the background and its 30 s tick is throttled.
 *
 * It reaches only a running Crema: the receiver pings [fired], which the
 * live [PresenceController] collects. With Crema swiped away or killed there
 * is no machine session to act, so nothing happens; the settings say so
 * ("works while Crema is open or kept connected in the background"). A
 * Bengle needs none of this: it keeps its wake windows in its firmware.
 *
 * **Exact or not.** `setExactAndAllowWhileIdle` needs `SCHEDULE_EXACT_ALARM`,
 * which Android 14+ denies by default for apps that aren't alarm clocks
 * (`USE_EXACT_ALARM` is reserved for those by Play policy, so Crema doesn't
 * declare it). When it isn't granted, `setAndAllowWhileIdle` fires up to a
 * few minutes late, so the alarm is set [INEXACT_LEAD_MS] early and the
 * core's 10-minute grace window (`SCHEDULE_GRACE_MS`) absorbs the rest;
 * an early tick does nothing, and the 30 s tick then lands on time.
 */
object ScheduleAlarm {
    /** How early an inexact alarm is set. */
    const val INEXACT_LEAD_MS = 2 * 60_000L

    private const val REQUEST_CODE = 0x5C4E

    private val _fired = MutableSharedFlow<Unit>(extraBufferCapacity = 1, onBufferOverflow = BufferOverflow.DROP_OLDEST)

    /** Each alarm, for the running session to tick the schedule on. */
    val fired: SharedFlow<Unit> = _fired

    /** Local wall-clock ms: Unix ms plus the zone's offset now (the schedule's clock). */
    fun localNowMs(nowUtcMs: Long = System.currentTimeMillis()): Long =
        nowUtcMs + TimeZone.getDefault().getOffset(nowUtcMs)

    /** The Unix ms of local wall-clock [localMs], in the zone's offset at that time. */
    fun utcOf(localMs: Long): Long {
        val tz = TimeZone.getDefault()
        val guess = localMs - tz.getOffset(localMs)
        return localMs - tz.getOffset(guess)
    }

    /** Whether exact alarms are allowed (Settings → Apps → Alarms & reminders). */
    fun canScheduleExact(context: Context): Boolean =
        context.getSystemService(AlarmManager::class.java)?.canScheduleExactAlarms() == true

    /** Set the alarm for local [nextLocalMs], or cancel it when there's none. */
    fun arm(context: Context, nextLocalMs: Long?) {
        val am = context.getSystemService(AlarmManager::class.java) ?: return
        val pi = PendingIntent.getBroadcast(
            context,
            REQUEST_CODE,
            Intent(context, ScheduleAlarmReceiver::class.java),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        if (nextLocalMs == null) {
            am.cancel(pi)
            return
        }
        val at = utcOf(nextLocalMs)
        runCatching {
            if (am.canScheduleExactAlarms()) {
                am.setExactAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, at, pi)
            } else {
                // Early, unless that is already past (an early tick re-arms here):
                // then the time itself.
                val early = at - INEXACT_LEAD_MS
                am.setAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, if (early > System.currentTimeMillis()) early else at, pi)
            }
        }
    }

    internal fun ping() {
        _fired.tryEmit(Unit)
    }
}

/** The alarm's receiver: wakes the running session's schedule tick. */
class ScheduleAlarmReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent?) {
        ScheduleAlarm.ping()
    }
}
