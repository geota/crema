package coffee.crema

import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.util.Log
import coffee.crema.headless.WindowReason

/**
 * The actions on Crema's own notices (#825). Not exported: only Crema's
 * immutable pending intents reach it.
 *
 * Shot done's Sleep now is a headless sleep (session-holder deep dive §7.3):
 * [SessionOwner.startWindow] with [WindowReason.NotificationAction], so it
 * reaches the machine only through the core's gated `headless_sleep` (#933),
 * on the live session or a new headless one. The notification tap is the
 * background-start exemption the window's leg uses, in this call.
 */
class NotificationActionReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        when (intent.action) {
            ACTION_SHOT_SLEEP_NOW -> {
                MachineNotices.clearShotDone(context)
                val owner = context.applicationContext as? SessionOwner ?: return
                if (!owner.startWindow(WindowReason.NotificationAction(sleep = true))) {
                    Log.i(TAG, "Sleep now: held back by the safe-mode gate")
                }
            }
        }
    }

    companion object {
        const val ACTION_SHOT_SLEEP_NOW = "coffee.crema.notice.SHOT_SLEEP_NOW"
        private const val TAG = "NotificationAction"

        /** The immutable broadcast for [action]. */
        fun pending(context: Context, action: String): PendingIntent = PendingIntent.getBroadcast(
            context,
            0x5201,
            Intent(context, NotificationActionReceiver::class.java).setAction(action),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
    }
}
