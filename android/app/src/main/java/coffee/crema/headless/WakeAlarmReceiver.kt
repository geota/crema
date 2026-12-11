package coffee.crema.headless

import android.app.AlarmManager
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.util.Log
import coffee.crema.SessionOwner

/**
 * The scheduled wake's alarm, the unattended wake's sleep backstop, and
 * their re-arm triggers (B1-4, session-holder deep dive §7.4). Not
 * exported: the system's protected broadcasts and Crema's own immutable
 * alarms reach it.
 *
 * The wake alarm starts a headless window for its ticket
 * ([SessionOwner.startWindow], [WindowReason.ScheduledWake]) in this call,
 * inside the alarm's background-start exemption; with Crema running it is
 * delivered to the live session, with no second service. Only the alarm
 * armed now, with the committed prefs still arming it, starts one (a stale
 * one is dropped). The window hands the ticket to the core, which wakes the
 * DE1 only if it still holds and something is due. The next wake is armed
 * first.
 *
 * The backstop sleeps a machine an unattended wake left awake once its cap
 * ran out: a live session whose core still counts toward a sleep moves it
 * there; otherwise (Crema's process died, or the core lost count) a
 * headless sleep window asks the Sleep.
 */
class WakeAlarmReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val app = context.applicationContext
        val owner = app as? SessionOwner
        when (intent.action) {
            WakeAlarms.ACTION_WAKE -> {
                val ticket = WakeAlarms.ticketOf(intent)
                val current = ticket != null && WakeAlarms.claim(app, ticket)
                WakeAlarms.rearm(app)
                when {
                    ticket == null || !current -> Log.i(TAG, "Scheduled wake: a stale alarm, dropped")
                    owner == null -> Unit
                    !owner.startWindow(WindowReason.ScheduledWake(ticket)) -> Log.i(TAG, "Scheduled wake: held back by the safe-mode gate")
                }
            }
            WakeAlarms.ACTION_BACKSTOP -> {
                WakeAlarms.backstopFired(app)
                val later = owner?.liveSession()?.unattendedSleepAtWallMs()
                when {
                    later != null -> WakeAlarms.armBackstop(app, later + WakeAlarms.BACKSTOP_MARGIN_MS)
                    owner == null -> Unit
                    owner.liveSession()?.attended == true -> Log.i(TAG, "Sleep backstop: Crema is open")
                    !owner.startWindow(WindowReason.SleepBackstop) -> Log.i(TAG, "Sleep backstop: held back by the safe-mode gate")
                }
            }
            // The system dropped the alarms, or their time moved (a DST night
            // is a zone rule, recomputed in local time).
            Intent.ACTION_BOOT_COMPLETED, Intent.ACTION_MY_PACKAGE_REPLACED,
            Intent.ACTION_TIME_CHANGED, Intent.ACTION_TIMEZONE_CHANGED,
            AlarmManager.ACTION_SCHEDULE_EXACT_ALARM_PERMISSION_STATE_CHANGED,
            -> {
                WakeAlarms.rearm(app, force = true)
                WakeAlarms.rearmBackstop(app)
            }
        }
    }

    private companion object {
        const val TAG = "WakeAlarms"
    }
}
