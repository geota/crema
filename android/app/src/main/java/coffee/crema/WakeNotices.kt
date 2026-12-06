package coffee.crema

import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import androidx.core.app.NotificationCompat
import coffee.crema.ui.ReadyNotifier

/**
 * Notifications about waking the DE1 with no screen (session-holder deep dive
 * §7.2). Like [ReadyNotifier], a no-op without `POST_NOTIFICATIONS`.
 */
object WakeNotices {
    internal const val CHANNEL_ID = "crema_machine_wake"
    internal const val COULD_NOT_WAKE_ID = 0x3A4E

    /** A headless start was held back by the safe-mode gate. */
    fun couldNotWake(context: Context) {
        if (!ReadyNotifier.granted(context)) return
        val manager = context.getSystemService(NotificationManager::class.java) ?: return
        manager.createNotificationChannel(
            NotificationChannel(CHANNEL_ID, "Waking your DE1", NotificationManager.IMPORTANCE_DEFAULT),
        )
        val open = context.packageManager.getLaunchIntentForPackage(context.packageName)
            ?.addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP)
            ?.let { PendingIntent.getActivity(context, 0, it, PendingIntent.FLAG_IMMUTABLE) }
        val notification = NotificationCompat.Builder(context, CHANNEL_ID)
            .setSmallIcon(R.drawable.ic_stat_ready)
            .setContentTitle("Crema couldn't wake your DE1")
            .setContentText("Open Crema.")
            .setAutoCancel(true)
            .setContentIntent(open)
            .build()
        runCatching { manager.notify(COULD_NOT_WAKE_ID, notification) }
    }
}
