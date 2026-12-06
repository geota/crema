package coffee.crema.ui.components

import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import coffee.crema.settings.Setting
import coffee.crema.ui.MainUiState
import coffee.crema.ui.MainViewModel
import coffee.crema.ui.SettingAvailability
import coffee.crema.ui.availability
import coffee.crema.ui.remoteHubLabel
import kotlinx.coroutines.launch

/** The event switches, by wire name: title and when it sends. */
private val WEBHOOK_EVENT_ROWS = listOf(
    Triple("shotCompleted", "Shot completed", "Sends after each shot ends."),
    Triple("machineError", "Machine error", "Sends when the DE1 reports a fault."),
    Triple("profileUploaded", "Profile uploaded", "Sends after a profile loads on the DE1."),
    Triple("scaleConnected", "Scale connected", "Sends when the scale connects."),
    Triple("de1Connected", "DE1 connected", "Sends when the DE1 connects."),
)

/**
 * Settings › Advanced › Webhooks (#661), on the tablet and the phone: the
 * switch, the URL with the core's rule and its reason, the five events, and
 * Send test with its result line. The values are shared and backed up; only
 * the device holding the DE1 sends, so a remote shows "Set on ‹hub›".
 */
@Composable
fun WebhookSettingsRows(ui: MainUiState, vm: MainViewModel, stacked: Boolean) {
    if (ui.availability(Setting.WEBHOOK_ENABLED) != SettingAvailability.EDITABLE) {
        CremaSettingsRow("Send webhooks", "Set on ${ui.remoteHubLabel()}", last = true)
        return
    }
    val w = ui.webhooks
    CremaSettingsRow("Send webhooks", "POST shot and machine events to your URL. Off by default.") {
        CremaSwitch(w.enabled, vm::setWebhookEnabled)
    }
    val problem = vm.webhookUrlProblem(w.url)
    CremaSettingsRow(
        "Webhook URL",
        problem ?: "Must be https:// (http:// only to localhost, for testing).",
        stacked = stacked,
    ) {
        CremaTextField(
            value = w.url,
            onValueChange = vm::setWebhookUrl,
            placeholder = "https://example.com/crema-hook",
            singleLine = true,
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri),
            modifier = if (stacked) Modifier.fillMaxWidth() else Modifier.width(320.dp),
        )
    }
    for ((event, title, sub) in WEBHOOK_EVENT_ROWS) {
        CremaSettingsRow(title, sub) {
            CremaSwitch(eventOn(w.events, event), { vm.setWebhookEvent(event, it) }, enabled = w.enabled)
        }
    }
    val scope = rememberCoroutineScope()
    var busy by remember { mutableStateOf(false) }
    var result by remember { mutableStateOf<String?>(null) }
    val canSend = w.enabled && w.url.isNotBlank() && problem == null
    CremaSettingsRow("Send test", result ?: "POST a test event to the URL above.", last = true) {
        CremaButton(
            onClick = {
                busy = true
                scope.launch {
                    result = try {
                        vm.sendTestWebhook()
                    } finally {
                        busy = false
                    }
                }
            },
            enabled = canSend && !busy,
            variant = CremaButtonVariant.Outlined,
            label = if (busy) "Sending…" else "Send test",
        )
    }
}

private fun eventOn(e: coffee.crema.core.WebhookEvents, event: String): Boolean = when (event) {
    "shotCompleted" -> e.shotCompleted
    "machineError" -> e.machineError
    "profileUploaded" -> e.profileUploaded
    "scaleConnected" -> e.scaleConnected
    "de1Connected" -> e.de1Connected
    else -> false
}
