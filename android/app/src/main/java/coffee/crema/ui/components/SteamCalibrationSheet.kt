package coffee.crema.ui.components

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import coffee.crema.core.CalibrationPoint
import coffee.crema.core.SteamCalibrating
import coffee.crema.core.SteamCalibrationFlow
import coffee.crema.core.SteamMilkStatus
import coffee.crema.core.steamFinishesC
import coffee.crema.ui.CoreCopy
import coffee.crema.ui.MainUiState
import coffee.crema.ui.MainViewModel
import coffee.crema.ui.SheetSteam
import coffee.crema.ui.SteamCalibrationDraft
import coffee.crema.ui.SteamMilkUi
import coffee.crema.ui.addFlowSub
import coffee.crema.ui.beans.shotRowDateFormat
import coffee.crema.ui.convertWeight
import coffee.crema.ui.finishText
import coffee.crema.ui.fmt
import coffee.crema.ui.milkText
import coffee.crema.ui.pointSub
import coffee.crema.ui.sheetSteam
import coffee.crema.ui.sheetSteamReady
import coffee.crema.ui.steamFlowSub
import coffee.crema.ui.steamJug
import coffee.crema.ui.steamRun
import coffee.crema.ui.steamSeconds
import coffee.crema.ui.theme.CremaTheme
import java.util.Date
import kotlin.math.roundToInt

/*
 * Calibrating steam from milk weight (#848), as drawn in
 * planning/designs/steam/steam.html sections 6 and 7: one sheet (a dialog on
 * the tablet), each flow's points, and the Settings rows that open them.
 */

/** A number and its unit never wrap apart. */
private fun unbroken(text: String) = text.replace(' ', '\u00A0')

/** A bottom sheet on the phone, a dialog of [title] and a close button on the tablet. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun SheetFrame(
    title: String,
    wide: Boolean,
    tag: String,
    onClose: () -> Unit,
    /** Stays under the scrolling content. */
    foot: @Composable () -> Unit = {},
    content: @Composable ColumnScope.() -> Unit,
) {
    val body: @Composable () -> Unit = {
        Column(Modifier.fillMaxWidth().imePadding().testTag(tag)) {
            Column(Modifier.fillMaxWidth().weight(1f, fill = false).verticalScroll(rememberScrollState())) {
                Row(Modifier.fillMaxWidth().padding(start = 20.dp, end = 8.dp, top = if (wide) 12.dp else 0.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text(title, Modifier.weight(1f), style = MaterialTheme.typography.titleLarge, color = MaterialTheme.colorScheme.onSurface)
                    CremaIconButton("x", onClose)
                }
                content()
            }
            foot()
        }
    }
    coffee.crema.ui.brewlog.CoversBrew()
    if (wide) Dialog(onDismissRequest = onClose, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Surface(
            Modifier.widthIn(max = 560.dp).padding(24.dp),
            shape = RoundedCornerShape(16.dp),
            color = MaterialTheme.colorScheme.surfaceContainerHigh,
            border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
        ) { body() }
    } else ModalBottomSheet(
        onDismissRequest = onClose,
        sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true),
        containerColor = MaterialTheme.colorScheme.surfaceContainerHigh,
    ) { body() }
}

/** [CalibrateSteamSheet] over the app while it is open. */
@Composable
fun CalibrateSteamSheet(ui: MainUiState, vm: MainViewModel, wide: Boolean) {
    val draft = ui.steamMilk.draft ?: return
    val live by vm.live.collectAsStateWithLifecycle()
    CalibrateSteamSheet(
        steam = ui.steamMilk,
        draft = draft,
        edit = vm.steamMilk::editCalibration,
        liveS = if (ui.steamRun() != null) (live.modeElapsedMs / 1000).toInt() else null,
        jug = ui.steamJug(),
        unit = ui.weightUnit,
        tempUnit = ui.tempUnit,
        wide = wide,
        timerHeld = ui.steamMilk.view?.calibrating == SteamCalibrating.Set,
        exampleG = ui.steamMilk.exampleMilkG,
        preview = vm.steamMilk::preview,
        save = vm.steamMilk::addPoint,
        onClose = vm.steamMilk::closeCalibration,
        button = ui.sheetSteam(),
        steamReady = ui.sheetSteamReady(),
        onButton = vm::tapSheetSteam,
    )
}

/**
 * Calibrate steam. Milk fills in from the scale and Time from the steam the
 * user stops; either can be typed. [preview] is how long [exampleG] would
 * steam with the point saved, from the core. [save] returns why it can't be
 * saved, or null when it was.
 */
@Composable
fun CalibrateSteamSheet(
    steam: SteamMilkUi,
    draft: SteamCalibrationDraft,
    edit: ((SteamCalibrationDraft) -> SteamCalibrationDraft) -> Unit,
    /** The seconds steamed so far, while steam runs: Time shows them, and nothing can be saved. */
    liveS: Int?,
    jug: String?,
    unit: String,
    tempUnit: String,
    wide: Boolean,
    /** The DE1 holds 120 s while the sheet is open. */
    timerHeld: Boolean,
    exampleG: Float?,
    preview: (CalibrationPoint, Float) -> Float?,
    save: (CalibrationPoint) -> String?,
    onClose: () -> Unit,
    /** Starts and stops the steam, as the sheet covers Brew's own buttons (X55); null where the app can't. */
    button: SheetSteam? = null,
    /** Steam can start now; Stop and Purge always can be pressed. */
    steamReady: Boolean = true,
    onButton: (SheetSteam) -> Unit = {},
) {
    var refused by remember { mutableStateOf<String?>(null) }
    val view = steam.view
    val point = if (liveS != null) null else draft.point(view?.flowMlS, unit, nowMs = System.currentTimeMillis())
    SheetFrame("Calibrate steam", wide, "calibrate-steam", onClose) {
        CremaSettingsRow("Steam flow", "What the DE1 is set to now.") {
            CremaMonoReadout(view?.flowMlS?.let { fmt("%.1f ml/s", it) } ?: "—")
        }
        val where = jug?.let { " in $it" }.orEmpty()
        val milkSub = when {
            draft.milkTyped == null && view?.milkG != null && view.status == SteamMilkStatus.Weighing -> "Weighing$where."
            draft.milkTyped == null && draft.milkWeighedG != null -> "Steady$where."
            else -> CoreCopy.steamCalibrationMilk.sub
        }
        CremaSettingsRow(CoreCopy.steamCalibrationMilk.title, "$milkSub Start with it fridge-cold.") {
            NumberField(
                draft.milkTyped ?: draft.milkWeighedG?.let { convertWeight(it, unit).value }.orEmpty(),
                unit, "Milk", "steam-milk",
            ) { typed -> edit { it.copy(milkTyped = typed) }; refused = null }
        }
        CremaSettingsRow(
            "Time",
            if (liveS == null && draft.timeSteamedS != null && draft.timeTyped == null) "From the steam you just stopped. Type over it, or steam again."
            else "Steam it, and stop when it’s right. Crema counts only while steam flows.",
        ) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                // One button per label: a press begun on Stop must not land as Purge, the jug still under the wand.
                if (button != null) key(button) {
                    CremaButton(
                        { onButton(button) }, Modifier.widthIn(min = 96.dp).testTag("calibrate-steam-button"), CremaButtonVariant.Tonal,
                        enabled = steamReady || button != SheetSteam.Steam, label = button.name,
                    )
                }
                NumberField(
                    liveS?.toString() ?: draft.timeTyped ?: draft.timeSteamedS?.let { it.roundToInt().toString() }.orEmpty(),
                    "s", "Time", "steam-time", live = liveS != null,
                ) { typed -> edit { it.copy(timeTyped = typed) }; refused = null }
            }
        }
        CremaSettingsRow(
            "About how hot was it?",
            "Your guess. Crema doesn’t measure the milk. Too hot to hold is about ${unbroken(coffee.crema.ui.formatTempCompact(60f, tempUnit))}.",
            stacked = true, last = true,
        ) {
            CremaSegmentedButton(
                options = remember { steamFinishesC() }.map { SegOption(it.toString(), unbroken(finishText(it, tempUnit))) },
                value = draft.finishC.toString(),
                onChange = { picked -> edit { it.copy(finishC = picked.toFloat()) } },
                uniform = true,
            )
        }
        val example = exampleG?.takeIf { point != null && it.roundToInt() != point.milkG.roundToInt() }
        val exampleS = remember(point?.copy(atMs = 0), example) { if (point != null && example != null) preview(point, example) else null }
        val line = when {
            refused != null -> refused
            point != null -> "${milkText(point.milkG, unit)} in ${steamSeconds(point.seconds)} at ${fmt("%.1f ml/s", point.flowMlS)}" +
                (if (exampleS != null) ", so ${milkText(example, unit)} would steam for ${steamSeconds(exampleS)}." else ".")
            timerHeld -> "The DE1’s timer is at 120 s while this is open, so it won’t stop first. Your own time comes back after."
            else -> null
        }
        if (line != null) Text(
            line,
            Modifier.padding(horizontal = 20.dp, vertical = 8.dp).testTag("calibrate-line"),
            style = MaterialTheme.typography.bodySmall,
            color = if (refused != null) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurfaceVariant,
        )
        Row(Modifier.fillMaxWidth().padding(horizontal = 20.dp, vertical = 12.dp), horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.End)) {
            CremaButton(onClose, variant = CremaButtonVariant.Outlined, label = "Cancel")
            CremaButton({ point?.let { p -> save(p).also { refused = it } ?: onClose() } }, enabled = point != null, label = "Save")
        }
    }
}

@Composable
private fun NumberField(value: String, unit: String, name: String, tag: String, live: Boolean = false, onValue: (String) -> Unit) {
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        CremaTextField(
            value, onValue, Modifier.width(96.dp).testTag(tag),
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal), fieldName = name,
            liveColor = CremaTheme.telemetry.modeSteam.takeIf { live },
        )
        Text(unit, style = MaterialTheme.typography.bodySmall.copy(fontFamily = FontFamily.Default), color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

/** One flow's points, each with Delete. */
@Composable
fun SteamPointsSheet(row: SteamCalibrationFlow, unit: String, tempUnit: String, wide: Boolean, onDelete: (Long) -> Unit, onClose: () -> Unit) {
    val date = { ms: Long -> shotRowDateFormat().format(Date(ms)) }
    SheetFrame(fmt("%.1f ml/s", row.flowMlS), wide, "steam-points", onClose) {
        row.points.forEachIndexed { i, point ->
            CremaSettingsRow(
                "${milkText(point.milkG, unit)} in ${steamSeconds(point.seconds)}", pointSub(point, tempUnit, date),
                last = i == row.points.lastIndex,
            ) { CremaButton({ onDelete(point.atMs) }, variant = CremaButtonVariant.Outlined, label = "Delete") }
        }
        if (wide) HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
        Row(Modifier.fillMaxWidth().padding(horizontal = 20.dp, vertical = 12.dp), horizontalArrangement = Arrangement.End) {
            CremaButton(onClose, label = "Done")
        }
    }
}

/** The rows of Settings › Brew defaults › Steam from milk weight. */
@Composable
fun SteamFromMilkRows(
    on: Boolean,
    onToggle: (Boolean) -> Unit,
    flows: List<SteamCalibrationFlow>,
    /** The milk the rows' example times are for. */
    exampleG: Float?,
    unit: String,
    learn: Boolean,
    onLearn: (Boolean) -> Unit,
    stops: Int,
    gate: RowGate,
    learnGate: RowGate,
    onEdit: (SteamCalibrationFlow) -> Unit,
    onCalibrate: () -> Unit,
) {
    CremaSettingsRow("Steam from milk weight", "Sets the steam time when milk settles on a scale. Off puts your own time back.", gate = gate) {
        CremaSwitch(on, onToggle)
    }
    // A remote doesn't know the hub's flows or stops: just the two switches.
    if (!gate.unknown) {
        flows.forEach { row ->
            CremaSettingsRow(fmt("%.1f ml/s", row.flowMlS), steamFlowSub(row, exampleG, unit), gate = gate) {
                CremaButton({ onEdit(row) }, variant = CremaButtonVariant.Outlined, label = "Edit")
            }
        }
        CremaSettingsRow("Add a flow", addFlowSub(flows.map { it.flowMlS }), gate = gate) {
            CremaButton(onCalibrate, variant = CremaButtonVariant.Outlined, label = "Calibrate")
        }
    }
    CremaSettingsRow("Learn from my stops", "When you stop steam before the timer, add that time at a quarter weight.", last = gate.unknown, gate = learnGate) {
        CremaSwitch(learn, onLearn)
    }
    if (!gate.unknown) CremaSettingsRow(
        "Recorded stops", "Kept on this device for this DE1. It keeps the newest 500; after that each new stop drops the oldest.",
        last = true, gate = gate,
    ) { CremaMonoReadout(stops.toString(), strong = true) }
}
