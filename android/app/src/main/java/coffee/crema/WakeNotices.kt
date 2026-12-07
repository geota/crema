package coffee.crema

import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import androidx.core.app.NotificationCompat
import coffee.crema.headless.WindowNotice
import coffee.crema.ui.ReadyNotifier

/**
 * Notifications about waking the DE1 with no screen (session-holder deep dive
 * §7.2, §7.3). Like [ReadyNotifier], a no-op without `POST_NOTIFICATIONS`,
 * and behind Settings › Notifications › Background wake updates (X37). The
 * newest notice replaces the last.
 */
object WakeNotices {
    internal const val CHANNEL_ID = "crema_machine_wake"
    internal const val COULD_NOT_WAKE_ID = 0x3A4E

    /** A headless start was held back by the safe-mode gate. */
    fun couldNotWake(context: Context) = post(context, "Crema couldn't wake your DE1", "Open Crema.")

    /** A headless window's notice; [timeLabel] formats a wall-clock time. */
    fun post(context: Context, notice: WindowNotice, timeLabel: (Long) -> String) {
        val (title, text) = when (notice) {
            is WindowNotice.CouldNotWake -> "Crema couldn't wake your DE1" to notice.why
            is WindowNotice.CouldNotSleep -> "Crema couldn't put your DE1 to sleep" to notice.why
            is WindowNotice.Unreachable ->
                "Couldn't reach your DE1 at ${timeLabel(notice.atWallMs)}" to
                    if (notice.sleep) "It wasn't put to sleep." else "It wasn't woken."
            WindowNotice.Busy -> "Your DE1 is busy" to "Crema didn't put it to sleep."
            WindowNotice.StillAwake -> "Your DE1 is still awake" to "Crema couldn't put it to sleep. Open Crema."
        }
        post(context, title, text)
    }

    private fun post(context: Context, title: String, text: String) {
        if (!ReadyNotifier.granted(context) || !NotificationSwitches.backgroundWakeNotices(context)) return
        val manager = context.getSystemService(NotificationManager::class.java) ?: return
        manager.createNotificationChannel(
            NotificationChannel(CHANNEL_ID, "Waking your DE1", NotificationManager.IMPORTANCE_DEFAULT),
        )
        val open = context.packageManager.getLaunchIntentForPackage(context.packageName)
            ?.addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP)
            ?.let { PendingIntent.getActivity(context, 0, it, PendingIntent.FLAG_IMMUTABLE) }
        val notification = NotificationCompat.Builder(context, CHANNEL_ID)
            .setSmallIcon(R.drawable.ic_stat_ready)
            .setContentTitle(title)
            .setContentText(text)
            .setAutoCancel(true)
            .setContentIntent(open)
            .build()
        runCatching { manager.notify(COULD_NOT_WAKE_ID, notification) }
    }
}
