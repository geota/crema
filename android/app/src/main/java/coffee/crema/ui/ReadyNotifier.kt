package coffee.crema.ui

import android.Manifest
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import androidx.core.app.NotificationCompat
import androidx.core.content.ContextCompat
import coffee.crema.R

/**
 * The remote's "Tell me when ready" notification (#671): one, when the DE1
 * the hub drives leaves Heating for Ready. Needs `POST_NOTIFICATIONS` on
 * Android 13+, asked on the button's first tap.
 */
object ReadyNotifier {
    private const val CHANNEL_ID = "crema_machine_ready"
    private const val NOTIFICATION_ID = 0x7EAD

    /** Whether the app may post it (always below Android 13). */
    fun granted(context: Context): Boolean =
        Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU ||
            ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) ==
            PackageManager.PERMISSION_GRANTED

    /** Post "Ready to brew"; a no-op without the permission or with
     *  Settings › Notifications off (X37). */
    fun post(context: Context) {
        if (!granted(context) || !coffee.crema.NotificationSwitches.master(context)) return
        val manager = context.getSystemService(NotificationManager::class.java) ?: return
        manager.createNotificationChannel(
            NotificationChannel(CHANNEL_ID, "Machine ready", NotificationManager.IMPORTANCE_DEFAULT),
        )
        val open = context.packageManager.getLaunchIntentForPackage(context.packageName)
            ?.addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP)
            ?.let { PendingIntent.getActivity(context, 0, it, PendingIntent.FLAG_IMMUTABLE) }
        val notification = NotificationCompat.Builder(context, CHANNEL_ID)
            .setSmallIcon(R.drawable.ic_stat_ready)
            .setContentTitle("Ready to brew")
            .setContentText("The DE1 has warmed up.")
            .setAutoCancel(true)
            .setContentIntent(open)
            .build()
        runCatching { manager.notify(NOTIFICATION_ID, notification) }
    }
}
