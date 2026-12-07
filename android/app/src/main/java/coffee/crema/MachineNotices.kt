package coffee.crema

import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import androidx.core.app.NotificationCompat
import coffee.crema.ui.MainActivity
import coffee.crema.ui.ReadyNotifier
import coffee.crema.ui.formatWeight
import kotlin.math.roundToLong

/**
 * Shot done and Descale due (#825, session-holder deep dive §7.5 PR 6),
 * posted by the session, each on its own channel behind its switch in
 * Settings › Notifications (X37). A no-op without `POST_NOTIFICATIONS`.
 *
 * - **Shot done:** a shot this device recorded while Crema isn't on screen.
 *   Opens the shot in History; Sleep now goes to [NotificationActionReceiver].
 *   A newer shot replaces the older notice.
 * - **Descale due:** once per descale cycle, when the water since the last
 *   descale passes the interval ([descaleNoticeDue]). Opens Settings ›
 *   Water & maintenance.
 */
object MachineNotices {
    internal const val SHOT_DONE_ID = 0x3A50
    internal const val DESCALE_DUE_ID = 0x3A51

    /** MainActivity's extras: the shot to open in History, or a Settings section. */
    const val EXTRA_OPEN_SHOT = "coffee.crema.OPEN_SHOT"
    const val EXTRA_OPEN_SETTINGS = "coffee.crema.OPEN_SETTINGS"

    /** Settings › Water & maintenance, the section Descale due opens. */
    const val MAINTENANCE_SECTION = "water"

    /** A recorded shot, posted when Crema isn't on screen. */
    fun shotDone(context: Context, shotId: String, text: String) {
        if (!NotificationSwitches.shotDoneNotices(context)) return
        val sleep = NotificationActionReceiver.pending(context, NotificationActionReceiver.ACTION_SHOT_SLEEP_NOW)
        post(
            context,
            NotificationSwitches.SHOT_DONE_CHANNEL,
            SHOT_DONE_ID,
            "Shot done",
            text,
            open(context, SHOT_DONE_ID) { putExtra(EXTRA_OPEN_SHOT, shotId) },
        ) { addAction(0, "Sleep now", sleep) }
    }

    /** The descale interval passed: [sinceLitres] since the last descale. */
    fun descaleDue(context: Context, sinceLitres: Double) {
        if (!NotificationSwitches.descaleDueNotices(context)) return
        post(
            context,
            NotificationSwitches.DESCALE_DUE_CHANNEL,
            DESCALE_DUE_ID,
            "Descale due",
            descaleDueText(sinceLitres),
            open(context, DESCALE_DUE_ID) { putExtra(EXTRA_OPEN_SETTINGS, MAINTENANCE_SECTION) },
        )
    }

    /** Take the Shot done notice down (its Sleep now was tapped). */
    fun clearShotDone(context: Context) {
        runCatching { context.getSystemService(NotificationManager::class.java)?.cancel(SHOT_DONE_ID) }
    }

    /** Crema in front, on [extras]; one request code per notice, so each
     *  keeps its own target. */
    private fun open(context: Context, requestCode: Int, extras: Intent.() -> Unit): PendingIntent =
        PendingIntent.getActivity(
            context,
            requestCode,
            Intent(context, MainActivity::class.java)
                .addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP)
                .apply(extras),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )

    private fun post(
        context: Context,
        channel: String,
        id: Int,
        title: String,
        text: String,
        open: PendingIntent,
        more: NotificationCompat.Builder.() -> Unit = {},
    ) {
        if (!ReadyNotifier.granted(context)) return
        val manager = context.getSystemService(NotificationManager::class.java) ?: return
        NotificationSwitches.ensureChannels(context)
        val notification = NotificationCompat.Builder(context, channel)
            .setSmallIcon(R.drawable.ic_stat_ready)
            .setContentTitle(title)
            .setContentText(text)
            .setAutoCancel(true)
            .setContentIntent(open)
            .apply(more)
            .build()
        runCatching { manager.notify(id, notification) }
    }
}

/**
 * Shot done's line: "36.4 g in 29 s · Adaptive v2" in the user's weight
 * unit, or "29 s · Adaptive v2" with no scale weight (History shows no
 * yield for it either).
 */
fun shotDoneText(yieldG: Float?, durationMs: Long, profileName: String?, weightUnit: String): String {
    val secs = "${(durationMs / 1000.0).roundToLong()} s"
    val head = yieldG?.let { "${formatWeight(it, weightUnit)} in $secs" } ?: secs
    return listOfNotNull(head, profileName?.trim()?.takeIf { it.isNotEmpty() }).joinToString(" · ")
}

/** Descale due's line: "Descale due · 121 L since the last descale". */
fun descaleDueText(sinceLitres: Double): String = "Descale due · ${sinceLitres.roundToLong()} L since the last descale"

/**
 * Whether Descale due should post now: the reminder is on, the interval has
 * passed, and this descale cycle ([cycle], its `descaleAtMs`) hasn't had its
 * notice. Marking a descale starts a new cycle.
 */
fun descaleNoticeDue(reminderOn: Boolean, ok: Boolean, cycle: Long, notifiedFor: Long?): Boolean =
    reminderOn && !ok && cycle != notifiedFor
