package coffee.crema

import android.content.Context
import androidx.core.content.edit

/**
 * Settings › Notifications (X37): a master switch and one per kind, all on
 * by default. Kept in their own small preferences file, read synchronously,
 * because a notice can be due before any session or settings load exists (a
 * headless start held back by the safe-mode gate). The ongoing notification
 * Android requires while Crema holds the DE1 in the background is not one of
 * them: it always shows, silent.
 */
object NotificationSwitches {
    private const val FILE = "crema_notifications"
    private const val KEY_MASTER = "master"
    private const val KEY_BACKGROUND_WAKE = "background_wake"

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
}
