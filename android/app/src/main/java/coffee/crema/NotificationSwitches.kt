package coffee.crema

import android.app.NotificationChannel
import android.app.NotificationManager
import android.content.Context
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.edit
import coffee.crema.ui.NotificationsUi
import coffee.crema.ui.ReadyNotifier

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
    private const val KEY_SHOT_DONE = "shot_done"
    private const val KEY_DESCALE_DUE = "descale_due"
    private const val KEY_PERMISSION_ASKED = "permission_asked"
    private const val KEY_DESCALE_NOTIFIED_FOR = "descale_notified_for"

    /** The Background wake updates channel ([WakeNotices]). */
    const val BACKGROUND_WAKE_CHANNEL = "crema_machine_wake"

    /** The Shot done channel ([MachineNotices]). */
    const val SHOT_DONE_CHANNEL = "crema_shot_done"

    /** The Descale due channel ([MachineNotices]). */
    const val DESCALE_DUE_CHANNEL = "crema_descale_due"

    private fun prefs(context: Context) =
        context.applicationContext.getSharedPreferences(FILE, Context.MODE_PRIVATE)

    /** The master switch. */
    fun master(context: Context): Boolean = prefs(context).getBoolean(KEY_MASTER, true)

    /** Background wake updates (its own switch, whatever the master says). */
    fun backgroundWake(context: Context): Boolean = prefs(context).getBoolean(KEY_BACKGROUND_WAKE, true)

    fun setMaster(context: Context, on: Boolean) {
        prefs(context).edit { putBoolean(KEY_MASTER, on) }
        if (!on) MachineNotices.clearShotDone(context)
    }

    fun setBackgroundWake(context: Context, on: Boolean) = prefs(context).edit { putBoolean(KEY_BACKGROUND_WAKE, on) }

    /** Shot done (#825). */
    fun shotDone(context: Context): Boolean = prefs(context).getBoolean(KEY_SHOT_DONE, true)

    fun setShotDone(context: Context, on: Boolean) {
        prefs(context).edit { putBoolean(KEY_SHOT_DONE, on) }
        if (!on) MachineNotices.clearShotDone(context)
    }

    /** Descale due (#825). */
    fun descaleDue(context: Context): Boolean = prefs(context).getBoolean(KEY_DESCALE_DUE, true)

    fun setDescaleDue(context: Context, on: Boolean) = prefs(context).edit { putBoolean(KEY_DESCALE_DUE, on) }

    /** Whether a background-wake notice may post: both switches on. */
    fun backgroundWakeNotices(context: Context): Boolean = master(context) && backgroundWake(context)

    /** Whether a Shot done notice may post: both switches on. */
    fun shotDoneNotices(context: Context): Boolean = master(context) && shotDone(context)

    /** Whether a Descale due notice may post: both switches on. */
    fun descaleDueNotices(context: Context): Boolean = master(context) && descaleDue(context)

    /** The descale cycle (its `descaleAtMs`) whose Descale due was handled
     *  already: posted, or found due with the notice off. Once per cycle. */
    fun descaleNotifiedFor(context: Context): Long? =
        prefs(context).getLong(KEY_DESCALE_NOTIFIED_FOR, Long.MIN_VALUE).takeIf { it != Long.MIN_VALUE }

    fun setDescaleNotifiedFor(context: Context, cycle: Long) = prefs(context).edit { putLong(KEY_DESCALE_NOTIFIED_FOR, cycle) }

    /** Settings has asked for the notification permission once: after a
     *  denial, Allow opens Android's notification settings instead. */
    fun permissionAsked(context: Context): Boolean = prefs(context).getBoolean(KEY_PERMISSION_ASKED, false)

    fun markPermissionAsked(context: Context) = prefs(context).edit { putBoolean(KEY_PERMISSION_ASKED, true) }

    /** Create the channels the switches stand for, so Android's settings list
     *  them from the start. Re-creating one only refreshes its name. */
    fun ensureChannels(context: Context) {
        val manager = context.getSystemService(NotificationManager::class.java) ?: return
        manager.createNotificationChannel(
            NotificationChannel(SHOT_DONE_CHANNEL, "Shot done", NotificationManager.IMPORTANCE_DEFAULT).apply {
                description = SHOT_DONE_HINT
            },
        )
        manager.createNotificationChannel(
            NotificationChannel(DESCALE_DUE_CHANNEL, "Descale due", NotificationManager.IMPORTANCE_DEFAULT).apply {
                description = DESCALE_DUE_HINT
            },
        )
        manager.createNotificationChannel(
            NotificationChannel(BACKGROUND_WAKE_CHANNEL, "Background wake updates", NotificationManager.IMPORTANCE_DEFAULT).apply {
                description = BACKGROUND_WAKE_HINT
            },
        )
    }

    /** What each kind covers: its Settings row and its channel say the same. */
    const val SHOT_DONE_HINT = "When a shot finishes while Crema is in the background."
    const val DESCALE_DUE_HINT = "Once, when the water since the last descale passes your interval."
    const val BACKGROUND_WAKE_HINT = "Waking, couldn't reach, still awake."

    /** The switches with Android's say folded in, for Settings. */
    fun state(context: Context): NotificationsUi {
        ensureChannels(context)
        val manager = context.getSystemService(NotificationManager::class.java)
        fun blocked(channel: String) = manager?.getNotificationChannel(channel)?.importance == NotificationManager.IMPORTANCE_NONE
        return NotificationsUi(
            allowed = ReadyNotifier.granted(context) && NotificationManagerCompat.from(context).areNotificationsEnabled(),
            master = master(context),
            backgroundWake = backgroundWake(context),
            backgroundWakeBlocked = blocked(BACKGROUND_WAKE_CHANNEL),
            shotDone = shotDone(context),
            shotDoneBlocked = blocked(SHOT_DONE_CHANNEL),
            descaleDue = descaleDue(context),
            descaleDueBlocked = blocked(DESCALE_DUE_CHANNEL),
        )
    }
}
