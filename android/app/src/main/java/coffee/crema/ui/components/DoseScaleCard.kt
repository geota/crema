package coffee.crema.ui.components

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.selection.selectable
import androidx.compose.ui.semantics.Role
import androidx.compose.material3.RadioButton
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.unit.dp
import coffee.crema.ble.ScaleBleManager
import coffee.crema.core.DoseFollowStatus
import coffee.crema.core.DoseFollowView
import coffee.crema.ui.MainUiState
import coffee.crema.ui.convertWeight
import coffee.crema.ui.fmt
import coffee.crema.ui.mainAction
import coffee.crema.ui.isConnectingScale
import coffee.crema.ui.scaleAssignmentIdle
import coffee.crema.ui.theme.CremaTheme

/** A scale's short id (#665): the last four of its address ("…4F21"), so two
 *  scales of the same model tell apart. */
fun shortScaleId(address: String?): String? =
    address?.filter { it.isLetterOrDigit() }?.takeLast(4)?.uppercase()?.let { "…$it" }

/** "Skale II · …4F21": a scale's name and short id. */
fun scaleLabel(name: String?, address: String?): String =
    listOfNotNull(name?.takeIf { it.isNotBlank() } ?: "Scale", shortScaleId(address)).joinToString(" · ")

/** Roles are shown on a remote as hub-owned; never expose its local assignments. */
fun MainUiState.showsDoseScale(): Boolean = true

/** The wall clock's "7:38" for a Unix ms time. */
private fun clockTime(ms: Long): String =
    java.text.SimpleDateFormat("H:mm", java.util.Locale.getDefault()).format(java.util.Date(ms))

/**
 * The Dose card's status line (the dual-scale design's DoseStates): what the
 * dose follow is doing, in words. The badge and stepper on Brew read the same
 * view (a3).
 */
fun doseStatusLine(view: DoseFollowView?, scale: String, weightUnit: String): String {
    val g = { v: Float -> convertWeight(v, weightUnit).let { "${it.value} ${it.unit}" } }
    val v = view ?: return "Waiting for $scale"
    return when (v.status) {
        DoseFollowStatus.Off -> "Not connected"
        DoseFollowStatus.Waiting -> if (v.aboveRange == true && v.liveG != null) {
            "${g(v.liveG!!)} on the scale · tare with the cup on"
        } else {
            "$scale · tare, then weigh"
        }
        DoseFollowStatus.Weighing -> "weighing… holds when steady"
        DoseFollowStatus.Captured -> v.doseG?.let { "Steady · Brew's dose is ${g(it)}" } ?: "Steady"
        DoseFollowStatus.Used -> v.usedAtMs?.let { "used by the ${clockTime(it)} shot · weigh again" } ?: "used · weigh again"
        DoseFollowStatus.Typed -> "the next steady weigh replaces it"
        DoseFollowStatus.Held -> v.doseG?.let { "next shot: ${g(it)} weighed" } ?: "held for the next shot"
        DoseFollowStatus.Paused -> "following paused for today"
        DoseFollowStatus.Stale -> v.capturedAtMs?.let { "$scale disconnected · last weigh ${clockTime(it)}" } ?: "$scale disconnected"
    }
}

/**
 * Devices' Dose scale card (#665, the dual-scale design's Main): its role,
 * live weight and Tare, the follow's status, "Fill Brew's dose", what its
 * buttons do, and Disconnect. With no dose scale, "Add a dose scale".
 */
@Composable
fun DoseScaleCard(
    ui: MainUiState,
    liveDoseG: Float?,
    onAdd: () -> Unit,
    onTare: () -> Unit,
    onFill: (Boolean) -> Unit,
    onDisconnect: () -> Unit,
    onForget: () -> Unit,
    onChooseAnother: () -> Unit,
    modifier: Modifier = Modifier,
    /** "Retry now" while connecting: abandons a stuck attempt for a fresh one. */
    onRetry: () -> Unit = {},
    /** The dose role's Scale buttons rows, under Buttons › Open (#665 a4). */
    buttonsRows: @Composable () -> Unit = {},
) {
    val sp = CremaTheme.spacing
    val dose = ui.doseScale
    val remote = ui.proxyRole == "secondary"
    val hubDose = ui.mirror?.doseScale
    val idle = ui.scaleAssignmentIdle()
    if (remote) {
        CremaCard(modifier.fillMaxWidth()) {
            Column(Modifier.padding(sp.s4), verticalArrangement = Arrangement.spacedBy(sp.s3)) {
                Eyebrow("Dose scale · Hub")
                Text(hubDose?.let { listOfNotNull(it.name ?: "Scale", it.shortId).joinToString(" · ") } ?: "No hub scale reported")
                Text(if (hubDose?.connected == true) "Connected" else "Not connected")
                if (hubDose?.connected == true) CremaButton(onClick = onTare, label = "Tare", variant = CremaButtonVariant.Tonal)
            }
        }
        return
    }
    val connected = dose.link == ScaleBleManager.State.READY
    val busy = dose.link.isConnectingScale() || dose.reconnecting
    // "Skale II · …4F21 · 64%": the battery while connected and reported.
    val label = listOfNotNull(
        scaleLabel(dose.rememberedName, dose.rememberedAddress),
        dose.battery?.takeIf { connected }?.let { "$it%" },
    ).joinToString(" · ")
    CremaCard(modifier.fillMaxWidth(), border = if (connected) BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant) else null) {
        Column(Modifier.padding(sp.s4), verticalArrangement = Arrangement.spacedBy(sp.s3)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Eyebrow("Dose scale")
                Box(
                    Modifier.size(8.dp).clip(CircleShape)
                        .background(if (connected) CremaTheme.telemetry.success else MaterialTheme.colorScheme.outline),
                )
                if (dose.rememberedAddress != null) {
                    Text(label, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            }
            if (busy) {
                Text(if (dose.reconnecting) "Reconnecting…" else if (dose.link == ScaleBleManager.State.SCANNING) "Scanning…" else "Connecting…")
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    CremaButton(onClick = onDisconnect, variant = CremaButtonVariant.Outlined, label = "Cancel connection")
                    if (dose.rememberedAddress != null) CremaButton(onClick = onRetry, variant = CremaButtonVariant.Text, label = "Retry now")
                }
                // A scale that never comes back must not hide these (owner
                // report 2026-12-11); each cancels the attempt first.
                if (dose.rememberedAddress != null) {
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        CremaButton(onClick = onChooseAnother, enabled = idle && ui.bluetoothOn, variant = CremaButtonVariant.Outlined, label = "Choose another")
                        CremaButton(onClick = onForget, enabled = idle, variant = CremaButtonVariant.Text, danger = true, label = "Forget")
                    }
                }
                return@Column
            }
            if (dose.rememberedAddress == null && !connected) {
                Text(
                    "No scale assigned. Its steady weight fills Brew's dose; it never touches the shot.",
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                CremaButton(onClick = onAdd, variant = CremaButtonVariant.Outlined, icon = "plus", label = "Pair", enabled = idle && ui.bluetoothOn)
                return@Column
            }
            if (!connected) {
                Text("Not connected", style = MaterialTheme.typography.bodySmall)
                CremaButton(onClick = onAdd, variant = CremaButtonVariant.Outlined, icon = "bluetooth", label = "Reconnect", enabled = ui.bluetoothOn)
            }
            Text(
                "Beside the grinder. A steady weight fills Brew's dose. Never touches the shot.",
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            Row(verticalAlignment = Alignment.CenterVertically) {
                val w = convertWeight(if (connected) (liveDoseG ?: 0f) else 0f, ui.weightUnit)
                Text(
                    w.value,
                    style = CremaTheme.readout.readoutLg,
                    color = if (connected) MaterialTheme.colorScheme.onSurface else MaterialTheme.colorScheme.outline,
                )
                Text(" ${w.unit}", style = MaterialTheme.typography.bodyLarge, color = MaterialTheme.colorScheme.onSurfaceVariant)
                Spacer(Modifier.weight(1f))
                CremaButton(onClick = onTare, enabled = connected, variant = CremaButtonVariant.Tonal, label = "Tare")
            }
            Text(
                doseStatusLine(ui.doseFollow, dose.rememberedName ?: "Dose scale", ui.weightUnit),
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            CremaSettingsRow(
                "Fill Brew's dose",
                "Off: the scale just shows a weight. Pause for today from the Dose card.",
            ) { CremaSwitch(dose.fillBrew, onFill) }
            // What its buttons do, for a scale whose buttons reach Crema, and
            // Open: its own Scale buttons rows (the dose role's map).
            val kind = dose.caps?.buttons?.kind
            val model = dose.model
            if (kind != null && model != null) {
                var open by remember { mutableStateOf(false) }
                CremaSettingsRow(
                    "Buttons",
                    doseButtonsSub(
                        kind,
                        ui.scaleButtons.mainAction(model, 1, role = coffee.crema.core.ScaleRole.Dose),
                        ui.scaleButtons.mainAction(model, 2, role = coffee.crema.core.ScaleRole.Dose),
                    ),
                ) {
                    CremaButton(onClick = { open = !open }, variant = CremaButtonVariant.Text, label = if (open) "Close" else "Open")
                }
                if (open) buttonsRows()
            }
            if (connected) CremaButton(onClick = onDisconnect, variant = CremaButtonVariant.Text, label = "Disconnect")
            if (dose.rememberedAddress != null) {
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    CremaButton(onClick = onChooseAnother, enabled = idle && ui.bluetoothOn, variant = CremaButtonVariant.Outlined, label = "Choose another")
                    CremaButton(onClick = onForget, enabled = idle, variant = CremaButtonVariant.Text, danger = true, label = "Forget")
                }
            }
        }
    }
}

/** The dose card's Buttons row (the design's wording, the button named as
 *  the scale names it). */
fun doseButtonsSub(
    kind: coffee.crema.core.ButtonKind,
    first: coffee.crema.core.ButtonAction = coffee.crema.core.ButtonAction.Tare,
    second: coffee.crema.core.ButtonAction = coffee.crema.core.ButtonAction.Nothing,
): String {
    val tail = "Start / stop shot isn't offered here."
    val one = coffee.crema.ui.scaleButtonTitle(kind, 1)
    // The defaults in the design's words; a changed map says what each does.
    if (first == coffee.crema.core.ButtonAction.Tare && second == coffee.crema.core.ButtonAction.Nothing) return "$one tares this scale. $tail"
    val two = coffee.crema.ui.scaleButtonTitle(kind, 2)
    return "$one: ${coffee.crema.ui.buttonActionLabel(first)} · $two: ${coffee.crema.ui.buttonActionLabel(second)}. $tail"
}
