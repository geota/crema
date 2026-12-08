package coffee.crema.headless

import android.app.AlarmManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.util.Log
import coffee.crema.SessionOwner

/**
 * A headless window's notification actions and backstop alarm (#821, #823).
 * Not exported: immutable intents carry the exact window lifetime and its
 * original schedule revision. With no live session there is no window to act on.
 */
class WindowActionReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val action = intent.action?.takeIf(requestCodes::containsKey) ?: return
        val binding = runCatching {
            val identity = intent.getStringExtra(EXTRA_IDENTITY) ?: return
            if (identity.isBlank() || intent.data != Uri.fromParts(SCHEME, identity, null)) return
            WindowActionBinding(intent.getIntExtra(EXTRA_WINDOW_ID, 0), identity, intent.getStringExtra(EXTRA_REVISION))
        }.getOrNull() ?: return
        val session = (context.applicationContext as? SessionOwner)?.liveSession() ?: return
        session.onWindowAction(action, binding)
    }

    companion object {
        const val ACTION_SLEEP_NOW = "coffee.crema.headless.SLEEP_NOW"
        const val ACTION_KEEP_AWAKE = "coffee.crema.headless.KEEP_AWAKE"
        const val ACTION_TURN_OFF_SCHEDULE = "coffee.crema.headless.TURN_OFF_SCHEDULE"
        const val ACTION_BACKSTOP = "coffee.crema.headless.BACKSTOP"
        const val EXTRA_WINDOW_ID = "coffee.crema.headless.WINDOW_ID"
        private const val EXTRA_IDENTITY = "coffee.crema.headless.WINDOW_IDENTITY"
        private const val EXTRA_REVISION = "coffee.crema.headless.SCHEDULE_REVISION"
        private const val SCHEME = "crema-window"
        private const val TAG = "HeadlessWindow"

        private val requestCodes = mapOf(
            ACTION_SLEEP_NOW to 0x5101,
            ACTION_KEEP_AWAKE to 0x5102,
            ACTION_BACKSTOP to 0x5103,
            ACTION_TURN_OFF_SCHEDULE to 0x5104,
        )

        private fun actionIntent(context: Context, action: String, binding: WindowActionBinding) =
            Intent(context, WindowActionReceiver::class.java)
                .setAction(action)
                .setData(Uri.fromParts(SCHEME, binding.identity, null))
                .putExtra(EXTRA_WINDOW_ID, binding.windowId)
                .putExtra(EXTRA_IDENTITY, binding.identity)
                .putExtra(EXTRA_REVISION, binding.scheduleRevision)

        /** Repeated posts for a window reuse its immutable action; a new
         * window never relabels an old one. */
        fun pending(context: Context, action: String, binding: WindowActionBinding): PendingIntent = PendingIntent.getBroadcast(
            context,
            requestCodes.getValue(action),
            actionIntent(context, action, binding),
            PendingIntent.FLAG_IMMUTABLE,
        )

        /** Arm this window's backstop at monotonic [atMs]. Exact when Crema
         * may schedule exact alarms, otherwise inexact allow-while-idle. */
        fun armBackstop(context: Context, binding: WindowActionBinding, atMs: Long) {
            val alarms = context.getSystemService(AlarmManager::class.java) ?: return
            val pi = pending(context, ACTION_BACKSTOP, binding)
            val exact = runCatching { alarms.canScheduleExactAlarms() }.getOrDefault(false)
            runCatching {
                if (exact) {
                    alarms.setExactAndAllowWhileIdle(AlarmManager.ELAPSED_REALTIME_WAKEUP, atMs, pi)
                } else {
                    alarms.setAndAllowWhileIdle(AlarmManager.ELAPSED_REALTIME_WAKEUP, atMs, pi)
                }
            }.onSuccess {
                Log.i(TAG, "window ${binding.windowId} backstop armed (${if (exact) "exact" else "inexact"})")
            }.onFailure { Log.w(TAG, "window ${binding.windowId} backstop not armed") }
        }

        /** Cancel every outstanding action and backstop for this exact lifetime. */
        fun cancelActions(context: Context, binding: WindowActionBinding) {
            val alarms = context.getSystemService(AlarmManager::class.java)
            for ((action, code) in requestCodes) {
                val pi = PendingIntent.getBroadcast(
                    context, code, actionIntent(context, action, binding),
                    PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_NO_CREATE,
                ) ?: continue
                if (action == ACTION_BACKSTOP) alarms?.cancel(pi)
                pi.cancel()
            }
        }
    }
}
