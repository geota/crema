package coffee.crema

import android.app.KeyguardManager
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import androidx.core.app.NotificationCompat
import coffee.crema.ui.MainActivity
import coffee.crema.ui.ReadyNotifier
import coffee.crema.ui.formatWeight
import java.util.Locale
import java.util.UUID
import kotlin.math.roundToLong

/** Local, remembered machine authority, not a mirrored or replayed link. */
@ConsistentCopyVisibility
data class NoticeMachine internal constructor(val address: String, val role: String) {
    companion object {
        internal fun of(address: String?, role: String, replay: Boolean): NoticeMachine? =
            address?.takeIf { it.isNotBlank() && !replay && role in setOf("normal", "primary") }
                ?.let { NoticeMachine(it.uppercase(Locale.ROOT), role) }
    }
}

/** Immutable one-use notice identity. Retained only in this process: after
 *  process death a notice can still open History, but cannot control a machine. */
@ConsistentCopyVisibility
data class ShotSleepReceipt internal constructor(val token: String, val shotId: String, val machine: NoticeMachine) {
    override fun toString() = "ShotSleepReceipt"
}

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

    /** The widget's: "brew" or "history" (#824). */
    const val EXTRA_OPEN_PAGE = "coffee.crema.OPEN_PAGE"

    /** Settings › Water & maintenance, the section Descale due opens. */
    const val MAINTENANCE_SECTION = "water"

    private val PAGES = setOf("brew", "history")

    private const val EXTRA_RECEIPT = "coffee.crema.SHOT_NOTICE_RECEIPT"
    private var receipt: ShotSleepReceipt? = null
    private var consumed = false

    internal sealed interface Destination {
        data class History(val shotId: String) : Destination
        data object Maintenance : Destination
        data class Page(val route: String) : Destination
    }

    /** MainActivity is exported; extras are untrusted input, not routes. */
    internal fun takeDestination(intent: Intent): Destination? = runCatching {
        val shot = intent.getStringExtra(EXTRA_OPEN_SHOT)
        val section = intent.getStringExtra(EXTRA_OPEN_SETTINGS)
        val page = intent.getStringExtra(EXTRA_OPEN_PAGE)
        intent.removeExtra(EXTRA_OPEN_PAGE)
        intent.removeExtra(EXTRA_OPEN_SHOT)
        intent.removeExtra(EXTRA_OPEN_SETTINGS)
        when {
            page != null -> Destination.Page(page).takeIf { shot == null && section == null && page in PAGES }
            shot != null && section == null && validNoticeShotId(shot) -> Destination.History(shot)
            shot == null && section == MAINTENANCE_SECTION -> Destination.Maintenance
            else -> null
        }
    }.getOrNull()

    /** Only locally minted shot IDs can arrive via this notification's nav. */
    internal fun validNoticeShotId(id: String): Boolean {
        if (!id.startsWith("shot:") || id.length != 41) return false
        val uuid = id.removePrefix("shot:")
        return runCatching { UUID.fromString(uuid).let { it.version() == 7 && it.variant() == 2 && it.toString() == uuid } }
            .getOrDefault(false)
    }

    /** A recorded shot, posted when Crema isn't on screen. An unbound shot
     * still opens History but cannot issue a machine action. */
    @Synchronized
    fun shotDone(context: Context, shotId: String, text: String, machine: NoticeMachine? = null) {
        clearShotDone(context)
        if (!NotificationSwitches.shotDoneNotices(context) || !ReadyNotifier.granted(context)) return
        val next = machine?.takeIf { validNoticeShotId(shotId) }?.let { ShotSleepReceipt(UUID.randomUUID().toString(), shotId, it) }
        receipt = next
        post(
            context,
            NotificationSwitches.SHOT_DONE_CHANNEL,
            SHOT_DONE_ID,
            "Shot done",
            text,
            open(context, SHOT_DONE_ID) { putExtra(EXTRA_OPEN_SHOT, shotId) },
        ) {
            next?.let {
                // minSdk is 31, where the platform enforces authentication for this action.
                val action = NotificationCompat.Action.Builder(0, "Sleep now", NotificationActionReceiver.pending(context, it.token, NotificationActionReceiver.ACTION_SHOT_SLEEP_NOW))
                    .setAuthenticationRequired(true).build()
                addAction(action)
                setDeleteIntent(NotificationActionReceiver.pending(context, it.token, NotificationActionReceiver.ACTION_DISMISS_SHOT))
                addExtras(android.os.Bundle().apply { putString(EXTRA_RECEIPT, it.token) })
            }
        }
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

    /** Replacement, dismissal, switch-off and reassociation revoke this token. */
    @Synchronized
    fun clearShotDone(context: Context) {
        receipt = null
        consumed = false
        cancelShotDone(context)
    }

    private fun cancelShotDone(context: Context) {
        runCatching { context.getSystemService(NotificationManager::class.java)?.cancel(SHOT_DONE_ID) }
    }

    @Synchronized
    internal fun dismissShotDone(context: Context, token: String) {
        if (receipt?.token == token && !consumed) clearShotDone(context)
    }

    @Synchronized
    internal fun revokeIfMachineChanged(context: Context, machine: NoticeMachine?) {
        if (receipt?.let { it.machine != machine } == true) clearShotDone(context)
    }

    @Synchronized
    internal fun revokeIfRoleChanged(context: Context, role: String) {
        if (receipt?.let { it.machine.role != role } == true) clearShotDone(context)
    }

    private fun allowed(context: Context): Boolean {
        val manager = context.getSystemService(NotificationManager::class.java) ?: return false
        return NotificationSwitches.shotDoneNotices(context) && ReadyNotifier.granted(context) &&
            manager.areNotificationsEnabled() &&
            manager.getNotificationChannel(NotificationSwitches.SHOT_DONE_CHANNEL)?.importance
                ?.let { it != NotificationManager.IMPORTANCE_NONE } == true
    }

    private fun unlocked(context: Context): Boolean = context.getSystemService(KeyguardManager::class.java)
        ?.let { !it.isDeviceLocked && !it.isKeyguardLocked } == true

    /** The platform requires unlock on the action; also fail closed if the
     * device has since locked. The displayed receipt must still be current. */
    @Synchronized
    internal fun consumeSleep(context: Context, token: String, machine: NoticeMachine?): ShotSleepReceipt? {
        val current = receipt?.takeIf { !consumed && it.token == token && it.machine == machine } ?: return null
        if (!allowed(context) || !unlocked(context)) return null
        val manager = context.getSystemService(NotificationManager::class.java) ?: return null
        val displayed = runCatching { manager.activeNotifications.any {
            it.id == SHOT_DONE_ID && it.notification.extras.getString(EXTRA_RECEIPT) == token
        } }.getOrDefault(false)
        if (!displayed) return null
        consumed = true
        cancelShotDone(context)
        return current
    }

    /** The consumed receipt stays bound through a headless connection wait;
     * association or notice changes can still revoke it before dispatch. */
    @Synchronized
    internal fun acceptedSleep(context: Context, binding: ShotSleepReceipt, machine: NoticeMachine?): Boolean =
        consumed && receipt == binding && binding.machine == machine && allowed(context) && unlocked(context)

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
