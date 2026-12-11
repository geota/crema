package coffee.crema.headless

import android.app.AlarmManager
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.util.Log
import coffee.crema.SessionOwner

/**
 * The scheduled wake's alarm and its re-arm triggers (B1-4, session-holder
 * deep dive §7.4). Not exported: the system's protected broadcasts and
 * Crema's own immutable alarm reach it.
 *
 * The alarm starts a headless window for its occurrence
 * ([SessionOwner.startWindow], [WindowReason.ScheduledWake]) in this call,
 * inside the alarm's background-start exemption; with Crema running it is
 * delivered to the live session, with no second service. The window hands
 * the occurrence to the core, which wakes the DE1 only if it is still due,
 * once. Then the next wake is armed.
 */
class WakeAlarmReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val app = context.applicationContext
        when (intent.action) {
            WakeAlarms.ACTION_WAKE -> {
                WakeAlarms.fired(app)
                val occurrence = intent.getLongExtra(WakeAlarms.EXTRA_OCCURRENCE, Long.MIN_VALUE)
                val due = intent.getLongExtra(WakeAlarms.EXTRA_DUE, Long.MIN_VALUE)
                val owner = app as? SessionOwner
                if (owner != null && occurrence != Long.MIN_VALUE && due != Long.MIN_VALUE) {
                    if (!owner.startWindow(WindowReason.ScheduledWake(occurrence, due))) {
                        Log.i(TAG, "Scheduled wake: held back by the safe-mode gate")
                    }
                }
                WakeAlarms.rearm(app)
            }
            // The system dropped the alarm, or its time moved (a DST night is
            // a zone rule, recomputed in local time).
            Intent.ACTION_BOOT_COMPLETED, Intent.ACTION_MY_PACKAGE_REPLACED,
            Intent.ACTION_TIME_CHANGED, Intent.ACTION_TIMEZONE_CHANGED,
            AlarmManager.ACTION_SCHEDULE_EXACT_ALARM_PERMISSION_STATE_CHANGED,
            -> WakeAlarms.rearm(app, force = true)
        }
    }

    private companion object {
        const val TAG = "WakeAlarms"
    }
}
