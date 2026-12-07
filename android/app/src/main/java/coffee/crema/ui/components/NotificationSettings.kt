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

/** A row that can't be changed right now. */
private const val DIMMED = 0.4f

/** Settings › Notifications' master sub-text (X37). */
const val NOTIFICATIONS_MASTER_HINT =
    "Crema's own alerts. The ongoing notice Android shows while Crema keeps your DE1 connected in the background can't be turned off; it stays silent."

/**
 * Settings › Notifications (X37), shared by the tablet and phone settings:
 * the permission row while Android won't let Crema post, the master switch,
 * and Background wake updates dimmed under it. [group] is the shell's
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
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    DisposableEffect(lifecycle) {
        vm.refreshNotifications()
        val observer = LifecycleEventObserver { _, event ->
            if (event == Lifecycle.Event.ON_RESUME) vm.refreshNotifications()
        }
        lifecycle.addObserver(observer)
        onDispose { lifecycle.removeObserver(observer) }
    }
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
        Column(Modifier.alpha(if (n.backgroundWakeEnabled) 1f else DIMMED)) {
            CremaSettingsRow("Background wake updates", "Waking, couldn't reach, still awake.", last = true) {
                CremaSwitch(
                    n.backgroundWakeShown,
                    { on ->
                        vm.setBackgroundWakeUpdates(on)
                        // Blocked in Android's settings: only Android can unblock it.
                        if (on && n.backgroundWakeBlocked) {
                            openSettings(context, NotificationSwitches.BACKGROUND_WAKE_CHANNEL)
                        }
                    },
                    Modifier.testTag(TAG_BACKGROUND_WAKE),
                    enabled = n.backgroundWakeEnabled,
                )
            }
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
