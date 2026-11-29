package coffee.crema.ui.components

import android.content.ClipData
import android.content.Intent
import android.widget.Toast
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.compose.ui.platform.ClipEntry
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import coffee.crema.diag.CrashReporter
import kotlinx.coroutines.launch

/**
 * Settings row that hands the user a diagnostics snapshot — app + device + build,
 * the recent event log, and any Rust panic the FFI swallowed — for a bug report.
 *
 * This is the *didn't-crash* path: when the app merely misbehaved there's no
 * pending crash report, so the user pulls one on demand. No personal data, no
 * auto-upload — Copy to the clipboard or Share via the system chooser. Shared by
 * the tablet `SettingsScreen` and the phone `PhoneSettingsScreen` (one source).
 */
@Composable
fun CopyDiagnosticsRow(last: Boolean = true) {
    val context = LocalContext.current
    val clipboard = LocalClipboard.current
    val scope = rememberCoroutineScope()
    CremaSettingsRow(
        "Copy diagnostics",
        "App, device, recent event log, and any Rust panic — for a bug report.",
        last = last,
    ) {
        Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
            CremaButton(
                onClick = {
                    val text = CrashReporter.diagnostics(context)
                    scope.launch {
                        clipboard.setClipEntry(ClipEntry(ClipData.newPlainText("Crema diagnostics", text)))
                        Toast.makeText(context, "Diagnostics copied", Toast.LENGTH_SHORT).show()
                    }
                },
                variant = CremaButtonVariant.Text,
                label = "Copy",
            )
            CremaButton(
                onClick = {
                    val send = Intent(Intent.ACTION_SEND).apply {
                        type = "text/plain"
                        putExtra(Intent.EXTRA_SUBJECT, "Crema diagnostics")
                        putExtra(Intent.EXTRA_TEXT, CrashReporter.diagnostics(context))
                    }
                    context.startActivity(Intent.createChooser(send, "Share diagnostics"))
                },
                variant = CremaButtonVariant.Text,
                label = "Share",
            )
        }
    }
}

/**
 * "Send logs to Decent support" (de1app's `applog_upload`, on demand only):
 * shows what goes — the account, the DE1, the size, the same text Copy
 * diagnostics gives — and sends it once the user confirms. The result line
 * replaces the row's subtitle. Never in the background.
 */
@Composable
fun SendLogsToDecentRow(vm: coffee.crema.ui.MainViewModel, last: Boolean = false) {
    val decent by vm.decent.state.collectAsStateWithLifecycle()
    var plan by remember { mutableStateOf<coffee.crema.decent.DecentSync.AppLogPlan?>(null) }
    var refusal by remember { mutableStateOf<String?>(null) }
    CremaSettingsRow(
        "Send logs to Decent support",
        refusal ?: decent.appLogResult
            ?: "Upload the diagnostics above to your Decent account, so Decent support can see what the machine did. Shows what goes first; never in the background.",
        last = last,
    ) {
        CremaButton(
            onClick = {
                vm.appLogPlan()
                    .onSuccess { refusal = null; plan = it }
                    .onFailure { refusal = it.message }
            },
            variant = CremaButtonVariant.Text,
            enabled = !decent.appLogBusy,
            label = if (decent.appLogBusy) "Sending…" else "Send logs",
        )
    }
    plan?.let { p ->
        val kb = maxOf(1u, p.body.logBytes / 1024u)
        val dropped = if (p.body.droppedLines > 0u) " (the oldest ${p.body.droppedLines} left out)" else ""
        val fw = if (p.firmware.isNotEmpty()) " (firmware ${p.firmware})" else ""
        CremaConfirmDialog(
            title = "Send logs to Decent support?",
            body = "Goes to decentespresso.com under ${p.email}, with this app's version, DE1 ${p.serial}$fw and " +
                "${p.body.lines} lines, $kb KB$dropped: the device and app summary, the recent event log and any " +
                "crash detail, as Copy diagnostics shows. No shot history, notes or passwords.",
            confirmLabel = "Send",
            onConfirm = { vm.sendAppLog(p); plan = null },
            onDismiss = { plan = null },
        )
    }
}
