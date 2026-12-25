package coffee.crema.widget

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.util.Log
import coffee.crema.SessionOwner
import coffee.crema.headless.WindowNotice
import coffee.crema.headless.WindowReason

/**
 * The widget's Wake and Sleep (#824). Not exported: only the pending intents
 * Crema put in its own widget reach it.
 *
 * Each is a headless window ([SessionOwner.startWindow], session-holder deep
 * dive §7.3), on the live session or a new one, so it reaches the DE1 only
 * through the core's one-way wake and guarded sleep: a Wake tapped on an old
 * widget never sleeps an awake DE1, nor a Sleep wakes one. The tap is the
 * background-start exemption the window's keep-alive uses, in this call.
 */
class WidgetPowerReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val reason = when (intent.action) {
            ACTION_WAKE -> WindowReason.WidgetWake
            ACTION_SLEEP -> WindowReason.WidgetSleep
            else -> return
        }
        val app = context.applicationContext
        val owner = app as? SessionOwner ?: return
        val pending = goAsync()
        WidgetStore.asked(app, reason.sleep)
        if (!owner.startWindow(reason)) {
            Log.i(TAG, "$reason held back by the safe-mode gate")
            WidgetStore.failed(
                app,
                if (reason.sleep) WindowNotice.CouldNotSleep(OPEN_CREMA) else WindowNotice.CouldNotWake(OPEN_CREMA),
            )
        }
        // Once the widget says it: a process with no window may stop after this.
        WidgetStore.post { pending?.finish() }
    }

    companion object {
        const val ACTION_WAKE = "coffee.crema.widget.WAKE"
        const val ACTION_SLEEP = "coffee.crema.widget.SLEEP"
        private const val OPEN_CREMA = "Open Crema."
        private const val TAG = "CremaWidget"
    }
}
