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
import coffee.crema.ui.theme.CremaTheme

/** A scale's short id (#665): the last four of its address ("…4F21"), so two
 *  scales of the same model tell apart. */
fun shortScaleId(address: String?): String? =
    address?.filter { it.isLetterOrDigit() }?.takeLast(4)?.uppercase()?.let { "…$it" }

/** "Skale II · …4F21": a scale's name and short id. */
fun scaleLabel(name: String?, address: String?): String =
    listOfNotNull(name?.takeIf { it.isNotBlank() } ?: "Scale", shortScaleId(address)).joinToString(" · ")

/** Devices shows the dose scale's card: not on a remote, which holds no
 *  scale links (the hub's dose follow reaches Brew instead). */
fun MainUiState.showsDoseScale(): Boolean = proxyRole != "secondary"

/** Swap roles shows with both scales remembered, off a remote. */
fun MainUiState.showsSwapRoles(): Boolean =
    showsDoseScale() && rememberedScaleAddress != null && doseScale.rememberedAddress != null

/** A sole scale may move roles too; both roles occupied means swap. */
internal fun MainUiState.scaleRoleChangeLabel(): String? {
    if (!showsDoseScale()) return null
    val cup = rememberedScaleAddress != null || scaleState == ScaleBleManager.State.READY
    val dose = doseScale.rememberedAddress != null || doseScale.link == ScaleBleManager.State.READY
    return when {
        cup && dose -> "Swap roles"
        cup -> "Use as dose scale"
        dose -> "Use as brew scale"
        else -> null
    }
}

internal fun MainUiState.scaleRoleChangeBlocked(): String? = when {
    shotInProgress || shotStarting -> "Finish the shot first"
    scaleState.isConnectingScale() || scaleReconnecting || doseScale.link.isConnectingScale() || doseScale.reconnecting ->
        "Finish or cancel the scale connections first"
    !bluetoothOn -> "Turn Bluetooth on first"
    else -> null
}

@Composable
internal fun ScaleRoleChangeButton(ui: MainUiState, onSwapRoles: () -> Unit) {
    val label = ui.scaleRoleChangeLabel() ?: return
    val blocked = ui.scaleRoleChangeBlocked()
    CremaButton(onClick = onSwapRoles, enabled = blocked == null, variant = CremaButtonVariant.Outlined,
        icon = "arrows-left-right", label = label)
    if (blocked != null) Text(blocked, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
}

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
    modifier: Modifier = Modifier,
    /** The dose role's Scale buttons rows, under Buttons › Open (#665 a4). */
    buttonsRows: @Composable () -> Unit = {},
) {
    if (!ui.showsDoseScale()) return
    val sp = CremaTheme.spacing
    val dose = ui.doseScale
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
                CremaButton(onClick = onDisconnect, variant = CremaButtonVariant.Outlined, label = "Cancel connection")
                return@Column
            }
            if (dose.rememberedAddress == null && !connected) {
                Text(
                    "A second scale beside the grinder. Its steady weight fills Brew's dose; it never touches the shot.",
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                CremaButton(onClick = onAdd, variant = CremaButtonVariant.Outlined, icon = "plus", label = "Add a dose scale")
                return@Column
            }
            if (!connected) {
                CremaButton(onClick = onAdd, variant = CremaButtonVariant.Outlined, icon = "bluetooth", label = "Pair dose scale")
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
            CremaButton(onClick = onDisconnect, variant = CremaButtonVariant.Text, danger = true, label = "Disconnect dose scale")
        }
    }
}

/**
 * The role sheet (#665, the design's RoleSheet): a new scale connected beside
 * the cup scale. Each shows its live weight; the one something was just put
 * on is highlighted, and the primary button names it. "Not now" disconnects
 * the new scale and remembers nothing.
 */
@Composable
fun DoseRoleSheet(
    ui: MainUiState,
    liveCupG: Float?,
    liveDoseG: Float?,
    onConfirm: (doseIsNew: Boolean) -> Unit,
    onNotNow: () -> Unit,
) {
    // The weights when the sheet opened: the one that moves is the dose scale.
    var cupAtOpen by remember { mutableStateOf<Float?>(null) }
    var doseAtOpen by remember { mutableStateOf<Float?>(null) }
    LaunchedEffect(Unit) {
        cupAtOpen = liveCupG ?: 0f
        doseAtOpen = liveDoseG ?: 0f
    }
    val moved = { now: Float?, at: Float? -> now != null && at != null && kotlin.math.abs(now - at) >= MOVED_G }
    var selected by remember { mutableStateOf<Boolean?>(null) }
    val cupName = scaleLabel(ui.scaleName ?: ui.rememberedScaleName, ui.rememberedScaleAddress)
    val doseName = scaleLabel(ui.doseScale.rememberedName, ui.doseScale.rememberedAddress)
    AlertDialog(
        onDismissRequest = onNotNow,
        title = { Text("Which one weighs the dose?") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Text(
                    "Put your dosing cup on the scale by the grinder. The other stays under the cup and runs the shot as it does today.",
                    style = MaterialTheme.typography.bodyMedium,
                )
                RoleRow(cupName, "your scale until now", liveCupG, moved(liveCupG, cupAtOpen), ui.weightUnit, selected == false) { selected = false }
                RoleRow(doseName, "just connected", liveDoseG, moved(liveDoseG, doseAtOpen), ui.weightUnit, selected == true) { selected = true }
                Text(
                    "You can change roles later in Devices › Scale › Swap roles.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        },
        confirmButton = {
            CremaButton(
                onClick = { selected?.let(onConfirm) },
                enabled = selected != null,
                label = "Confirm dose scale",
            )
        },
        dismissButton = { CremaButton(onClick = onNotNow, variant = CremaButtonVariant.Text, label = "Not now") },
    )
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

/** A weight change that says "something went on this one", grams. */
private const val MOVED_G = 1f

@Composable
private fun RoleRow(name: String, sub: String, liveG: Float?, moved: Boolean, weightUnit: String, selected: Boolean, onSelect: () -> Unit) {
    val sp = CremaTheme.spacing
    CremaCard(
        Modifier.fillMaxWidth().selectable(selected = selected, role = Role.RadioButton, onClick = onSelect),
        border = if (selected) BorderStroke(2.dp, MaterialTheme.colorScheme.primary) else null,
    ) {
        Row(Modifier.padding(sp.s3), verticalAlignment = Alignment.CenterVertically) {
            RadioButton(selected = selected, onClick = null)
            Spacer(Modifier.width(sp.s2))
            Column(Modifier.weight(1f)) {
                Text(name, style = MaterialTheme.typography.titleSmall)
                Text(
                    if (moved) "Something just went on this one" else sub,
                    style = MaterialTheme.typography.bodySmall,
                    color = if (moved) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            Spacer(Modifier.width(sp.s3))
            val w = convertWeight(liveG ?: 0f, weightUnit)
            Text(fmt("%s %s", w.value, w.unit), style = CremaTheme.readout.readoutMd)
        }
    }
}
