package coffee.crema.headless

import android.app.AlarmManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.os.SystemClock
import android.util.Log
import coffee.crema.SessionOwner

/**
 * Debug builds only: start a headless window from adb (#821, design check
 * change 12). It doesn't start the window itself: it arms an exact alarm a
 * few seconds out, whose broadcast carries the background-start exemption a
 * real wake has, so the window runs the path a widget or the schedule will.
 *
 * ```
 * adb shell appops set dev.maceiras.crema SCHEDULE_EXACT_ALARM allow
 * adb shell am broadcast -a coffee.crema.debug.HEADLESS_WINDOW -p dev.maceiras.crema --es reason wake
 * ```
 *
 * `reason`: `wake` (the widget's Wake, the default) or `sleep` (its Sleep).
 * A scheduled wake is not offered: the core schedule wakes for that, never
 * the window (design check, Q3).
 *
 * `hold-load` / `release-load` (B1-4 smoke): hold the next session's
 * startup load in this process, and let it go, so a window's actions can be
 * tried while the prefs are still unloaded (Turn off schedule before the
 * load). Send `hold-load` with Crema closed, shortly before its alarm.
 */
class DebugHeadlessReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val reason = intent.getStringExtra(EXTRA_REASON) ?: "wake"
        when (reason) {
            "hold-load" -> {
                coffee.crema.ui.MainViewModel.holdStartupLoad = kotlinx.coroutines.CompletableDeferred<Unit>()
                Log.i(TAG, "the next session's startup load is held")
                return
            }
            "release-load" -> {
                (coffee.crema.ui.MainViewModel.holdStartupLoad as? kotlinx.coroutines.CompletableDeferred<Unit>)?.complete(Unit)
                coffee.crema.ui.MainViewModel.holdStartupLoad = null
                Log.i(TAG, "the startup load is released")
                return
            }
        }
        if (reason != "wake" && reason != "sleep") {
            Log.w(TAG, "unknown reason \"$reason\": use wake or sleep")
            return
        }
        val alarms = context.getSystemService(AlarmManager::class.java) ?: return
        if (!alarms.canScheduleExactAlarms()) {
            Log.w(TAG, "exact alarms not allowed: adb shell appops set ${context.packageName} SCHEDULE_EXACT_ALARM allow")
            return
        }
        val fire = PendingIntent.getBroadcast(
            context,
            0x5199,
            Intent(context, DebugHeadlessAlarmReceiver::class.java).putExtra(EXTRA_REASON, reason),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        alarms.setExactAndAllowWhileIdle(AlarmManager.ELAPSED_REALTIME_WAKEUP, SystemClock.elapsedRealtime() + DELAY_MS, fire)
        Log.i(TAG, "headless $reason window in ${DELAY_MS / 1000} s (exact alarm)")
    }

    internal companion object {
        const val EXTRA_REASON = "reason"
        const val TAG = "HeadlessWindow"
        const val DELAY_MS = 3_000L
    }
}

/** The debug alarm's target: starts the window inside the alarm's exemption. */
class DebugHeadlessAlarmReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val reason = when (intent.getStringExtra(DebugHeadlessReceiver.EXTRA_REASON)) {
            "sleep" -> WindowReason.WidgetSleep
            else -> WindowReason.WidgetWake
        }
        Log.i(DebugHeadlessReceiver.TAG, "debug alarm fired: $reason")
        val started = (context.applicationContext as? SessionOwner)?.startWindow(reason)
        if (started != true) Log.i(DebugHeadlessReceiver.TAG, "window held back (the safe-mode gate)")
    }
}
