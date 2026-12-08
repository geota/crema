package coffee.crema

import android.app.NotificationChannel
import android.app.NotificationManager
import android.content.Context
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.edit
import coffee.crema.ui.NotificationsUi

/**
 * Settings › Notifications (X37): a master switch and one per kind, all on
 * by default. Kept in their own small preferences file, read synchronously,
 * because a notice can be due before any session or settings load exists (a
 * headless start held back by the safe-mode gate). The ongoing notification
 * Android requires while Crema holds the DE1 in the background is not one of
 * them: it always shows, silent.
 *
 * Each kind is its own Android notification channel, kept in step with its
 * switch: an in-app off posts nothing to the channel, and a channel the user
 * blocked in Android's settings reads as off here ([state]).
 */
object NotificationSwitches {
    private const val FILE = "crema_notifications"
    private const val KEY_MASTER = "master"
    private const val KEY_BACKGROUND_WAKE = "background_wake"
    private const val KEY_PERMISSION_ASKED = "permission_asked"

    /** The Background wake updates channel ([WakeNotices]). */
    const val BACKGROUND_WAKE_CHANNEL = "crema_machine_wake"

    private fun prefs(context: Context) =
        context.applicationContext.getSharedPreferences(FILE, Context.MODE_PRIVATE)

    /** The master switch. */
    fun master(context: Context): Boolean = prefs(context).getBoolean(KEY_MASTER, true)

    /** Background wake updates (its own switch, whatever the master says). */
    fun backgroundWake(context: Context): Boolean = prefs(context).getBoolean(KEY_BACKGROUND_WAKE, true)

    fun setMaster(context: Context, on: Boolean) = prefs(context).edit { putBoolean(KEY_MASTER, on) }

    fun setBackgroundWake(context: Context, on: Boolean) = prefs(context).edit { putBoolean(KEY_BACKGROUND_WAKE, on) }

    /** Whether a background-wake notice may post: both switches on. */
    fun backgroundWakeNotices(context: Context): Boolean = master(context) && backgroundWake(context)

    /** Settings has asked for the notification permission once: after a
     *  denial, Allow opens Android's notification settings instead. */
    fun permissionAsked(context: Context): Boolean = prefs(context).getBoolean(KEY_PERMISSION_ASKED, false)

    fun markPermissionAsked(context: Context) = prefs(context).edit { putBoolean(KEY_PERMISSION_ASKED, true) }

    /** Create the channels the switches stand for, so Android's settings list
     *  them from the start. Re-creating one only refreshes its name. */
    fun ensureChannels(context: Context) {
        val manager = context.getSystemService(NotificationManager::class.java) ?: return
        manager.createNotificationChannel(
            NotificationChannel(BACKGROUND_WAKE_CHANNEL, "Background wake updates", NotificationManager.IMPORTANCE_DEFAULT).apply {
                description = "Waking, couldn't reach, still awake."
            },
        )
    }

    /** The switches with Android's say folded in, for Settings. */
    fun state(context: Context): NotificationsUi {
        ensureChannels(context)
        val manager = context.getSystemService(NotificationManager::class.java)
        val wakeChannel = manager?.getNotificationChannel(BACKGROUND_WAKE_CHANNEL)
        return NotificationsUi(
            allowed = NotificationManagerCompat.from(context).areNotificationsEnabled(),
            master = master(context),
            backgroundWake = backgroundWake(context),
            backgroundWakeBlocked = wakeChannel?.importance == NotificationManager.IMPORTANCE_NONE,
        )
    }
}
