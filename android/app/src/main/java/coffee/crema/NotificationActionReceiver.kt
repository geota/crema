package coffee.crema

import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.util.Log
import coffee.crema.headless.WindowReason
import coffee.crema.persist.SafeFile
import coffee.crema.persist.SafeLoad
import coffee.crema.settings.SettingsStore
import coffee.crema.settings.decodePrefs
import coffee.crema.ui.coreJson
import java.io.File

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
        val token = intent.data?.takeIf { it.scheme == SCHEME }?.schemeSpecificPart ?: return
        when (intent.action) {
            ACTION_DISMISS_SHOT -> MachineNotices.dismissShotDone(context, token)
            ACTION_SHOT_SLEEP_NOW -> {
                val owner = context.applicationContext as? SessionOwner ?: return
                val live = owner.liveSession()
                val machine = if (live != null) live.noticeMachine() else committedMachine(context)
                val receipt = MachineNotices.consumeSleep(context, token, machine) ?: return
                if (!owner.startWindow(WindowReason.NotificationAction(receipt))) {
                    Log.i(TAG, "Sleep now: held back by the safe-mode gate")
                }
            }
        }
    }

    /** Cold lookup is read-only, and only from the committed file. No backup
     *  or migration can authorize a machine notification action. */
    private fun committedMachine(context: Context): NoticeMachine? {
        val prefs = SafeFile.peek(File(context.filesDir, SettingsStore.FILE_NAME)) { decodePrefs(coreJson, it) }
        val p = (prefs as? SafeLoad.Loaded)?.takeIf { it.recoveredFrom == null }?.value ?: return null
        return NoticeMachine.of(p.de1Address, p.proxyRole, p.replayPrimary)
    }

    companion object {
        const val ACTION_SHOT_SLEEP_NOW = "coffee.crema.notice.SHOT_SLEEP_NOW"
        internal const val ACTION_DISMISS_SHOT = "coffee.crema.notice.SHOT_DISMISSED"
        private const val SCHEME = "crema-shot-notice"
        private const val TAG = "NotificationAction"

        /** Unique data identity, one use, no updating a previous token. */
        internal fun pending(context: Context, token: String, action: String): PendingIntent = PendingIntent.getBroadcast(
            context,
            0,
            Intent(context, NotificationActionReceiver::class.java).setAction(action).setData(Uri.fromParts(SCHEME, token, null)),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_ONE_SHOT,
        )
    }
}
