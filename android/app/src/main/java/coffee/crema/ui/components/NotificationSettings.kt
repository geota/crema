package coffee.crema.ui.components

import android.Manifest
import android.app.Activity
import android.content.Context
import android.content.ContextWrapper
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.provider.Settings
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Column
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.platform.LocalContext
import androidx.core.content.ContextCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import coffee.crema.NotificationSwitches
import coffee.crema.ui.MainViewModel
import coffee.crema.ui.NotificationsUi

internal const val TAG_MASTER = "notifications-master"
internal const val TAG_BACKGROUND_WAKE = "notifications-background-wake"
internal const val TAG_SHOT_DONE = "notifications-shot-done"
internal const val TAG_DESCALE_DUE = "notifications-descale-due"

/** A row that can't be changed right now. */
private const val DIMMED = 0.4f

/** Settings › Notifications' master sub-text (X37). */
const val NOTIFICATIONS_MASTER_HINT =
    "Crema's own alerts. The ongoing notice Android shows while Crema keeps your DE1 connected in the background can't be turned off; it stays silent."

/** Re-read Android's permission, channels and the stored switches on entry and resume. */
@Composable
internal fun RefreshNotificationsOnResume(vm: MainViewModel) {
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    DisposableEffect(lifecycle, vm) {
        vm.refreshNotifications()
        val observer = LifecycleEventObserver { _, event ->
            if (event == Lifecycle.Event.ON_RESUME) vm.refreshNotifications()
        }
        lifecycle.addObserver(observer)
        onDispose { lifecycle.removeObserver(observer) }
    }
}

/**
 * Settings › Notifications (X37), shared by the tablet and phone settings:
 * the permission row while Android won't let Crema post, the master switch,
 * and one switch per kind dimmed under it (Shot done, Descale due,
 * Background wake updates). [group] is the shell's
 * settings card. Android's side (the permission, a channel the user blocked)
 * is read again on every resume, so a trip to Android's settings shows on
 * return.
 */
@Composable
fun NotificationSettingsRows(
    vm: MainViewModel,
    n: NotificationsUi,
    group: @Composable (title: String, content: @Composable () -> Unit) -> Unit,
) {
    val context = LocalContext.current
    RefreshNotificationsOnResume(vm)
    val ask = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) {
        vm.refreshNotifications()
    }
    val allow = {
        if (canPrompt(context)) {
            NotificationSwitches.markPermissionAsked(context)
            ask.launch(Manifest.permission.POST_NOTIFICATIONS)
        } else {
            openSettings(context, null)
        }
    }
    group("Alerts") {
        if (!n.allowed) {
            CremaSettingsRow("Notifications are off for Crema", "Android isn't letting Crema post notifications.") {
                CremaButton(onClick = allow, variant = CremaButtonVariant.Tonal, label = "Allow")
            }
        }
        Column(Modifier.alpha(if (n.masterEnabled) 1f else DIMMED)) {
            CremaSettingsRow("Notifications", NOTIFICATIONS_MASTER_HINT) {
                CremaSwitch(n.master, vm::setNotificationsOn, Modifier.testTag(TAG_MASTER), enabled = n.masterEnabled)
            }
        }
        KindRow(n, "Shot done", NotificationSwitches.SHOT_DONE_HINT, n.shotDone, n.shotDoneBlocked, NotificationSwitches.SHOT_DONE_CHANNEL, TAG_SHOT_DONE, vm::setShotDoneNotices)
        KindRow(n, "Descale due", NotificationSwitches.DESCALE_DUE_HINT, n.descaleDue, n.descaleDueBlocked, NotificationSwitches.DESCALE_DUE_CHANNEL, TAG_DESCALE_DUE, vm::setDescaleDueNotices)
        KindRow(
            n, "Background wake updates", NotificationSwitches.BACKGROUND_WAKE_HINT, n.backgroundWake, n.backgroundWakeBlocked,
            NotificationSwitches.BACKGROUND_WAKE_CHANNEL, TAG_BACKGROUND_WAKE, vm::setBackgroundWakeUpdates, last = true,
        )
    }
}

/**
 * One kind's switch, dimmed and fixed while Android won't let Crema post or
 * the master is off. A channel blocked in Android's settings reads as off;
 * turning it on opens that channel's settings, as only Android can unblock it.
 */
@Composable
private fun KindRow(
    n: NotificationsUi,
    title: String,
    hint: String,
    stored: Boolean,
    blocked: Boolean,
    channel: String,
    tag: String,
    set: (Boolean) -> Unit,
    last: Boolean = false,
) {
    val context = LocalContext.current
    val description = if (blocked) {
        val recovery = if (n.kindsEnabled) " Turn on to open settings." else ""
        "$hint\nBlocked in Android settings.$recovery"
    } else hint
    Column(Modifier.alpha(if (n.kindsEnabled) 1f else DIMMED)) {
        CremaSettingsRow(title, description, last = last) {
            CremaSwitch(
                stored && !blocked,
                { on ->
                    set(on)
                    if (on && blocked) openSettings(context, channel)
                },
                Modifier.testTag(tag),
                enabled = n.kindsEnabled,
            )
        }
    }
}

/** The permission prompt can still show: Android 13+, not granted, and
 *  either never asked or Android still offers it after a first denial. */
private fun canPrompt(context: Context): Boolean {
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) return false
    val granted = ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) ==
        PackageManager.PERMISSION_GRANTED
    if (granted) return false
    return !NotificationSwitches.permissionAsked(context) ||
        context.findActivity()?.shouldShowRequestPermissionRationale(Manifest.permission.POST_NOTIFICATIONS) == true
}

/** Android's notification settings for Crema, or for one of its channels. */
private fun openSettings(context: Context, channel: String?) {
    val intent = if (channel != null) {
        Intent(Settings.ACTION_CHANNEL_NOTIFICATION_SETTINGS).putExtra(Settings.EXTRA_CHANNEL_ID, channel)
    } else {
        Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS)
    }.putExtra(Settings.EXTRA_APP_PACKAGE, context.packageName)
    runCatching { context.startActivity(intent) }
}

private tailrec fun Context.findActivity(): Activity? = when (this) {
    is Activity -> this
    is ContextWrapper -> baseContext.findActivity()
    else -> null
}
