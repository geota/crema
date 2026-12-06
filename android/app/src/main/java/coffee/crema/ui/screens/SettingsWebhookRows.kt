package coffee.crema.ui.screens

import coffee.crema.ui.components.CremaButton
import coffee.crema.ui.components.CremaButtonVariant
import coffee.crema.ui.components.CremaSettingsRow
import coffee.crema.ui.components.CremaSwitch
import coffee.crema.ui.components.CremaTextField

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
import coffee.crema.ui.WEBHOOK_EVENT_TITLES
import coffee.crema.ui.on
import coffee.crema.ui.availability
import coffee.crema.ui.remoteHubLabel
import kotlinx.coroutines.launch

/** When each event sends, by wire name. */
private val WEBHOOK_EVENT_SUBS = mapOf(
    "shotCompleted" to "Sends after each shot ends.",
    "machineError" to "Sends when the DE1 reports a fault.",
    "profileUploaded" to "Sends after a profile loads on the DE1.",
    "scaleConnected" to "Sends when the scale connects.",
    "de1Connected" to "Sends when the DE1 connects.",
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
    for ((event, title) in WEBHOOK_EVENT_TITLES) {
        CremaSettingsRow(title, WEBHOOK_EVENT_SUBS[event]) {
            CremaSwitch(w.events.on(event), { vm.setWebhookEvent(event, it) }, enabled = w.enabled)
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
