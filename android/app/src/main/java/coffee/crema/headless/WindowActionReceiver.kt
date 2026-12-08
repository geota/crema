package coffee.crema.headless

import android.app.AlarmManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.util.Log
import coffee.crema.SessionOwner

/**
 * A headless window's notification actions (Sleep now, Keep awake) and its
 * backstop alarm (#821). Not exported: only Crema's own immutable pending
 * intents reach it. Each carries the window's id; one for a window that is
 * over does nothing, and nothing here ever builds a session: with no live
 * session there is no window to act on.
 */
class WindowActionReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val id = intent.getIntExtra(EXTRA_WINDOW_ID, 0)
        val action = intent.action ?: return
        val session = (context.applicationContext as? SessionOwner)?.liveSession()
        if (session == null) {
            Log.i(TAG, "$action for window $id with no session: ignored")
            return
        }
        session.onWindowAction(action, id)
    }

    companion object {
        const val ACTION_SLEEP_NOW = "coffee.crema.headless.SLEEP_NOW"
        const val ACTION_KEEP_AWAKE = "coffee.crema.headless.KEEP_AWAKE"
        const val ACTION_TURN_OFF_SCHEDULE = "coffee.crema.headless.TURN_OFF_SCHEDULE"
        const val ACTION_BACKSTOP = "coffee.crema.headless.BACKSTOP"
        const val EXTRA_WINDOW_ID = "coffee.crema.headless.WINDOW_ID"
        private const val TAG = "HeadlessWindow"

        /** One request code per action: the window id rides in the extras,
         *  and FLAG_UPDATE_CURRENT moves it to the running window. */
        private fun requestCode(action: String) = when (action) {
            ACTION_SLEEP_NOW -> 0x5101
            ACTION_KEEP_AWAKE -> 0x5102
            ACTION_TURN_OFF_SCHEDULE -> 0x5104
            else -> 0x5103
        }

        /** The immutable broadcast for [action] on window [windowId]. */
        fun pending(context: Context, action: String, windowId: Int): PendingIntent = PendingIntent.getBroadcast(
            context,
            requestCode(action),
            Intent(context, WindowActionReceiver::class.java)
                .setAction(action)
                .putExtra(EXTRA_WINDOW_ID, windowId)
                .apply {
                    if (action == ACTION_TURN_OFF_SCHEDULE) data = android.net.Uri.fromParts("crema-window", windowId.toString(), null)
                },
            PendingIntent.FLAG_IMMUTABLE or (if (action == ACTION_TURN_OFF_SCHEDULE) 0 else PendingIntent.FLAG_UPDATE_CURRENT),
        )

        /**
         * Arm window [windowId]'s backstop at monotonic [atMs], so Doze can't
         * stretch the window: exact when Crema may schedule exact alarms,
         * else the inexact allow-while-idle alarm (#821 design check, Q4).
         * Logs which kind it armed.
         */
        fun armBackstop(context: Context, windowId: Int, atMs: Long) {
            val alarms = context.getSystemService(AlarmManager::class.java) ?: return
            val pi = pending(context, ACTION_BACKSTOP, windowId)
            val exact = runCatching { alarms.canScheduleExactAlarms() }.getOrDefault(false)
            runCatching {
                if (exact) {
                    alarms.setExactAndAllowWhileIdle(AlarmManager.ELAPSED_REALTIME_WAKEUP, atMs, pi)
                } else {
                    alarms.setAndAllowWhileIdle(AlarmManager.ELAPSED_REALTIME_WAKEUP, atMs, pi)
                }
            }.onSuccess {
                Log.i(TAG, "window $windowId backstop armed (${if (exact) "exact" else "inexact"})")
            }.onFailure { Log.w(TAG, "window $windowId backstop not armed", it) }
        }

        /** Cancel the backstop, whichever window armed it. */
        fun cancelBackstop(context: Context) {
            val alarms = context.getSystemService(AlarmManager::class.java) ?: return
            val pi = PendingIntent.getBroadcast(
                context,
                requestCode(ACTION_BACKSTOP),
                Intent(context, WindowActionReceiver::class.java).setAction(ACTION_BACKSTOP),
                PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_NO_CREATE,
            ) ?: return
            alarms.cancel(pi)
            pi.cancel()
        }
    }
}
