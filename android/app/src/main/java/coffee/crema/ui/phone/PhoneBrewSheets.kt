package coffee.crema.ui.phone

import coffee.crema.ui.doseStepperLine
import coffee.crema.ui.grinderApplyNote

import coffee.crema.ui.fmt
import coffee.crema.ui.formatRatio
import coffee.crema.settings.Setting
import coffee.crema.ui.gate
import coffee.crema.ui.screens.BrewTempOffsetRow
import coffee.crema.ui.screens.PreinfusionNotAdjustableNote
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import coffee.crema.ble.De1BleManager
import coffee.crema.ble.ScaleBleManager
import coffee.crema.profiles.CremaProfile
import coffee.crema.ui.DoseGrindMode
import coffee.crema.ui.MainUiState
import coffee.crema.ui.hasCupChanges
import coffee.crema.ui.fromCup
import coffee.crema.ui.effectivePreinf
import coffee.crema.ui.GrinderDot
import coffee.crema.ui.GrinderLinkAction
import coffee.crema.ui.LiveTelemetry
import coffee.crema.ui.grinderDeviceName
import coffee.crema.ui.grinderDeviceStatus
import coffee.crema.ui.grinderDot
import coffee.crema.ui.probe
import coffee.crema.ui.probeDeviceStat
import coffee.crema.ui.probeRailDot
import coffee.crema.ui.showProbeDevice
import coffee.crema.settings.MilkStopAnswer
import coffee.crema.ui.components.SteamProbeControls
import coffee.crema.ui.components.SteamProbeLine
import coffee.crema.ui.components.steamProbeControls
import coffee.crema.ui.grinderLinkAction
import coffee.crema.ui.showGrinderDevice
import coffee.crema.ui.hasBluetoothGrinder
import coffee.crema.ui.scaleAssignmentBusy
import coffee.crema.ui.scaleRoleView
import coffee.crema.ui.isAppStartedFlow
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import kotlinx.coroutines.flow.StateFlow
import coffee.crema.ui.BrewMode
import coffee.crema.ui.FlushMode
import coffee.crema.ui.yieldTargetOn
import coffee.crema.ui.QcBounds
import coffee.crema.ui.QcSteam
import coffee.crema.ui.SteamMode
import coffee.crema.ui.steamTimeShownS
import coffee.crema.ui.CupSteamRow
import coffee.crema.ui.CupSteamSide
import coffee.crema.ui.rememberCupSteamSide
import coffee.crema.ui.cupSteam
import coffee.crema.ui.WaterMode
import coffee.crema.ui.HotWaterHeader
import coffee.crema.ui.hotWaterDose
import coffee.crema.ui.hotWaterStepper
import coffee.crema.ui.hotWaterSubLine
import coffee.crema.ui.components.StepperExtraChip
import coffee.crema.ui.YieldRatioMode
import coffee.crema.ui.MainViewModel
import coffee.crema.ui.brewGrindView
import coffee.crema.ui.stepperBlank
import coffee.crema.ui.unsavedGrindExplanation
import coffee.crema.ui.effectiveBrew
import coffee.crema.ui.profileNeedsName
import coffee.crema.ui.quickSavePlan
import coffee.crema.ui.components.*
import coffee.crema.ui.doseTyped
import coffee.crema.ui.phone.components.CremaEdge
import coffee.crema.ui.theme.CremaTheme
import coffee.crema.ui.theme.JetBrainsMono

/*
 * The Brew screen's two bottom sheets (proto QuickSheet + DevicesSheet),
 * phone-tabbed re-flows of the tablet QuickControlsSheet with the SAME
 * ViewModel seams:
 *  • dose / yield / brew-temp / pre-inf → this cup's values (#662): shown from
 *    the core's resolved cup, each edit sent alone (vm.setCupValue); Reset
 *    ends the cup (vm.resetCup); Save writes it to the profile.
 *  • grind / steam / water / flush → the VM's persisted QC state.
 *  • Chart tab → vm.toggleChartChannel; Shot tab → the five behaviour setters.
 */

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun PhoneQuickSheet(
    ui: MainUiState,
    active: CremaProfile?,
    vm: MainViewModel,
    onDismiss: () -> Unit,
) {
    // A recipe's own shot has its dose and yield in place of the profile's (X91).
    val shot = coffee.crema.ui.brewlog.rememberQuickShot(vm, ui)
    val (cupDose, cupYield, profileBrewTemp) = ui.effectiveBrew()
    val dose = shot?.dose ?: cupDose
    val yieldOut = shot?.yieldG ?: cupYield
    // The core's dial for the profile on screen: the range (every step shifts
    // with the absolute temperature), the profile's own brew temp, and its
    // pre-infusion seconds (the total of its leading pre-infusion segments).
    val profileDial = remember(ui.activeProfileId, ui.profiles, ui.mirroredProfileJson) { vm.brewDial() }
    val brewDial = if (shot != null) shot.dial else profileDial
    val brewTemp = ui.resolvedCup?.brewTemp?.value?.toDouble() ?: brewDial?.anchor ?: profileBrewTemp

    var tab by remember { mutableStateOf("dial") }
    // Split-stepper modes — tablet QC parity.
    var doseGrindMode by remember { mutableStateOf(DoseGrindMode.Dose) }
    // Grind: Brew's grind (issue 15), shared with the tablet, from the core
    // (#488 round 2): blank when not set, the first + or − from blank goes to
    // the middle of the scale on its step; chips only around a set number.
    val grindView = ui.brewGrindView()
    val grind = grindView.dial ?: grindView.startFromBlank
    val grindScale = grindView.scale
    val savedGrind = coffee.crema.beans.grindNumber(grindView.saved)
    val grindChips = remember(grindScale, grindView.value) { coffee.crema.beans.grindChips(grindScale, grindView.value, count = 4).map { it.value } }
    val unsaved = grindView.marker
    // g | 1:x (#662): this cup's mode, the core's, not a local view.
    val ratioTarget = if (shot != null) shot.ratio else (ui.resolvedCup?.yieldTarget as? coffee.crema.core.YieldTarget.Ratio)?.value?.toDouble()
    val yieldRatioMode = if (ratioTarget != null) YieldRatioMode.Ratio else YieldRatioMode.Yield
    var brewMode by remember { mutableStateOf(BrewMode.Temp) }
    var flushMode by remember { mutableStateOf(FlushMode.Time) }
    val preinf = ui.effectivePreinf()
    val preinfMax = brewDial?.preinfMax ?: QcBounds.PREINF_MAX_S
    // A profile with no pre-infusion step has nothing to adjust.
    val preinfOff = brewMode == BrewMode.Preinf && brewDial?.preinfAdjustable == false
    // Steam / hot-water modes are local UI; the values they edit are the VM's
    // persisted QC state (vm.setQcSteam* / vm.setQcHotWater*), shared with the
    // tablet — no local stub.
    // Not for a recipe's shot: Start loads its profile, which turns the target on again.
    val yieldTarget = ui.yieldTargetOn().takeIf { shot == null }
    var steamMode by remember { mutableStateOf(SteamMode.Time) }
    var waterMode by remember { mutableStateOf(WaterMode.Amount) }
    val cupGate = ui.gate(Setting.BREW_PARAMS)
    val brewGate = shot?.brewGate ?: cupGate
    val setCup: (coffee.crema.core.CupField, Double?) -> Unit = if (shot != null) shot::set else vm::setCupValue
    // Save writes each changed part to its owner (review 2026-11-21 F1), the
    // same as the tablet's: the grind to the bag, the recipe dials to a
    // custom profile in place or, for a built-in, to a named copy.
    val quickSave = ui.quickSavePlan()
    var savePrompt by remember { mutableStateOf<QuickSavePrompt?>(null) }
    val onSave = { if (quickSave.needsName) savePrompt = savePromptOf(quickSave) else vm.quickSave() }

    coffee.crema.ui.brewlog.CoversBrew()
    ModalBottomSheet(
        onDismissRequest = onDismiss,
        sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true),
        containerColor = MaterialTheme.colorScheme.surfaceContainerHigh,
    ) {
        Column(
            Modifier
                .fillMaxWidth()
                .verticalScroll(rememberScrollState())
                .padding(horizontal = CremaEdge)
                .padding(bottom = 20.dp)
                .testTag("quick-controls"),
            verticalArrangement = Arrangement.spacedBy(14.dp),
        ) {
            // Head.
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text("Quick Controls", style = MaterialTheme.typography.headlineSmall.copy(fontSize = 21.sp))
                    Text(
                        if (shot != null) "Applies to this cup — your saved recipe is never changed." else "Applies to the next shot — your saved profile is never changed.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                Box {
                    CremaButton(
                        onClick = onSave,
                        variant = CremaButtonVariant.Text,
                        icon = "bookmark-simple",
                        label = quickSave.label,
                        enabled = quickSave.enabled,
                    )
                    // The dot: Save includes the grind (#488).
                    if (quickSave.includesGrind) coffee.crema.ui.components.SaveGrindDot(Modifier.align(Alignment.TopEnd).padding(top = 6.dp, end = 4.dp))
                }
            }

            // Tabs (proto .pf-qc-tabs).
            Row(
                Modifier
                    .fillMaxWidth()
                    .clip(RoundedCornerShape(999.dp))
                    .background(MaterialTheme.colorScheme.surfaceContainerHighest)
                    .padding(4.dp),
                horizontalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                listOf("dial" to "Dial-in", "chart" to "Chart", "shot" to "Shot").forEach { (id, label) ->
                    val on = tab == id
                    Box(
                        Modifier
                            .weight(1f)
                            .height(34.dp)
                            .clip(RoundedCornerShape(999.dp))
                            .background(if (on) MaterialTheme.colorScheme.secondaryContainer else Color.Transparent)
                            .clickable { tab = id },
                        contentAlignment = Alignment.Center,
                    ) {
                        Text(
                            label,
                            style = MaterialTheme.typography.bodyMedium.copy(fontSize = 13.sp, fontWeight = FontWeight.Medium),
                            color = if (on) MaterialTheme.colorScheme.onSecondaryContainer else MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                }
            }

            when (tab) {
                "dial" -> {
                    Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                            // Dose | Grind. In Dose, a scale's badge and the
                            // line under it (#665).
                            val doseLine = ui.doseStepperLine(coffee.crema.ui.rememberDoseVesselLine(ui, vm.live))
                            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                            QcCell(
                                modifier = Modifier.fillMaxWidth(),
                                header = {
                                    Row(verticalAlignment = Alignment.CenterVertically) {
                                        Box(Modifier.weight(1f)) {
                                            CremaSplitLabel(
                                                prefix = "",
                                                options = listOf(SplitOption("dose", "Dose"), SplitOption("grind", "Grind")),
                                                value = doseGrindMode.value, onChange = { doseGrindMode = DoseGrindMode.of(it) },
                                            )
                                        }
                                        // "● Bag 4.5" while the grind differs from the bag's (#488).
                                        if (unsaved != null) coffee.crema.ui.components.UnsavedGrindMarker(unsaved, ui.unsavedGrindExplanation())
                                        if (doseGrindMode == DoseGrindMode.Dose) (if (shot != null) coffee.crema.ui.brewlog.doseBadge(shot.view.from) else doseLine.badge)?.let { coffee.crema.ui.components.DoseStepperBadge(it) }
                                    }
                                },
                                value = if (doseGrindMode == DoseGrindMode.Dose) dose else grind,
                                unit = if (doseGrindMode == DoseGrindMode.Dose) "g" else grindScale.unit,
                                step = if (doseGrindMode == DoseGrindMode.Dose) shot?.view?.stepG?.toDouble() ?: 0.1 else grindScale.step.toDouble().takeIf { it.isFinite() && it > 0 } ?: 0.1,
                                min = if (doseGrindMode == DoseGrindMode.Dose) shot?.view?.minG?.toDouble() ?: QcBounds.DOSE_MIN_G else minOf(grindScale.min, grindScale.max).toDouble(),
                                max = if (doseGrindMode == DoseGrindMode.Dose) shot?.view?.maxG?.toDouble() ?: QcBounds.DOSE_MAX_G else maxOf(grindScale.min, grindScale.max).toDouble(),
                                presets = if (doseGrindMode == DoseGrindMode.Dose) listOf(16.0, 18.0, 19.0, 20.0) else grindChips,
                                presetRing = if (doseGrindMode == DoseGrindMode.Grind && savedGrind != null) { p -> kotlin.math.abs(p - savedGrind) < 1e-6 } else null,
                                clampTyped = doseGrindMode == DoseGrindMode.Dose,
                                blank = if (doseGrindMode == DoseGrindMode.Grind) grindView.stepperBlank() else null,
                                parse = if (doseGrindMode == DoseGrindMode.Grind) ({ t: String -> coffee.crema.beans.grindNumber(t) }) else null,
                                fullKeyboard = doseGrindMode == DoseGrindMode.Grind && coffee.crema.beans.grindFullKeyboard(grindScale),
                                fmt = if (doseGrindMode == DoseGrindMode.Dose) ({ fmt("%.1f", it) }) else ({ v -> coffee.crema.beans.grindText(v, grindScale) }),
                                onChange = { if (doseGrindMode == DoseGrindMode.Dose) setCup(coffee.crema.core.CupField.Dose, it) else vm.setQcGrind(it.toFloat()) },
                                // A typed text grind is Brew's grind as typed (#28).
                                onText = if (doseGrindMode == DoseGrindMode.Grind) vm::setQcGrindText else null,
                                gate = if (doseGrindMode == DoseGrindMode.Dose) cupGate else ui.gate(Setting.QC_GRIND),
                                changed = doseGrindMode == DoseGrindMode.Dose && shot?.view?.doseTyped == true,
                                valueLabel = shot?.view?.doseLabel.takeIf { doseGrindMode == DoseGrindMode.Dose },
                                editKey = shot?.key,
                            )
                            if (doseGrindMode == DoseGrindMode.Dose) coffee.crema.ui.components.DoseStepperFooter(doseLine, onAction = vm::onDoseStepperAction)
                            // A bag pick's grinder apply (GW3), on either side.
                            coffee.crema.ui.components.GrinderApplyFooter(ui.grinderApplyNote(), onUndo = vm::undoGrinderApply)
                            }
                            // Yield, g | 1:x: the toggle sets this cup's mode in the
                            // core, keeping the number.
                            QcCell(
                                modifier = Modifier.weight(1f),
                                header = {
                                    Row(verticalAlignment = Alignment.CenterVertically) {
                                        CremaSplitLabel(
                                            prefix = "Yield",
                                            // This profile's weight target, off and on; Stop on weight is on the Shot tab.
                                            dot = yieldTarget != null,
                                            dotOn = yieldTarget == true,
                                            onDot = { vm.setYieldTarget(yieldTarget != true) },
                                            dotLabel = yieldTargetLabel(yieldTarget == true),
                                            options = listOf(SplitOption("yield", "g"), SplitOption("ratio", "1:x")),
                                            value = yieldRatioMode.value,
                                            onChange = {
                                                val mode = if (YieldRatioMode.of(it) == YieldRatioMode.Ratio) coffee.crema.core.YieldMode.Ratio
                                                else coffee.crema.core.YieldMode.Grams
                                                if (shot == null) vm.setCupYieldMode(mode) else if (shot.modeEnabled) shot.mode(mode)
                                            },
                                        )
                                        Spacer(Modifier.weight(1f))
                                        Text(
                                            if (ratioTarget != null) "= ${fmt("%.1f", yieldOut)} g" else formatRatio(dose, yieldOut),
                                            style = MaterialTheme.typography.labelSmall,
                                            color = MaterialTheme.colorScheme.primary,
                                        )
                                    }
                                },
                                value = ratioTarget ?: yieldOut,
                                unit = if (yieldRatioMode == YieldRatioMode.Yield) "g" else "",
                                step = if (yieldRatioMode == YieldRatioMode.Yield) 0.5 else 0.1,
                                // Widened to hold the cup's own value (X15).
                                min = minOf(if (yieldRatioMode == YieldRatioMode.Yield) QcBounds.YIELD_MIN_G else QcBounds.RATIO_MIN, ratioTarget ?: yieldOut),
                                max = maxOf(if (yieldRatioMode == YieldRatioMode.Yield) QcBounds.YIELD_MAX_G else QcBounds.RATIO_MAX, ratioTarget ?: yieldOut),
                                presets = if (yieldRatioMode == YieldRatioMode.Yield) listOf(32.0, 36.0, 40.0, 45.0) else listOf(1.5, 2.0, 2.5, 3.0),
                                fmt = { if (yieldRatioMode == YieldRatioMode.Yield) fmt("%.1f", it) else fmt("1:%.1f", it) },
                                onChange = {
                                    if (yieldRatioMode == YieldRatioMode.Yield) setCup(coffee.crema.core.CupField.Yield, it)
                                    else setCup(coffee.crema.core.CupField.Ratio, it)
                                },
                                // A recipe's yield is more than where the shot stops: its hot water goes by it.
                                enabled = shot != null || yieldTarget != false,
                                gate = cupGate,
                                changed = shot?.view?.yieldChanged == true,
                                editKey = shot?.key,
                            )
                        }
                        shot?.Follows(stacked = true, Modifier.padding(horizontal = 4.dp))
                        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                            // Brew temp | Pre-inf, and Flush time | temp beside it: web's phone cells.
                            val onTemp = brewMode == BrewMode.Temp
                            val tempMin = brewDial?.min ?: QcBounds.BREW_TEMP_MIN_C
                            val tempMax = brewDial?.max ?: QcBounds.BREW_TEMP_MAX_C
                            QcCell(
                                modifier = Modifier.weight(1f),
                                header = {
                                    CremaSplitLabel(
                                        prefix = "",
                                        options = listOf(SplitOption("temp", "Brew temp"), SplitOption("preinf", "Pre-inf")),
                                        value = brewMode.value, onChange = { brewMode = BrewMode.of(it) },
                                    )
                                },
                                value = if (onTemp) brewTemp else preinf,
                                unit = if (onTemp) "°C" else "s",
                                step = if (onTemp) 0.5 else 1.0,
                                // The core's pre-infusion range holds the profile's own value.
                                min = if (onTemp) tempMin else QcBounds.PREINF_MIN_S,
                                max = if (onTemp) tempMax else preinfMax,
                                presets = if (onTemp) listOf(90.0, 93.0, 95.0, 97.0).filter { it in tempMin..tempMax } else listOf(0.0, 4.0, 8.0, 12.0).filter { it <= preinfMax },
                                fmt = { fmt(if (onTemp) "%.1f" else "%.0f", it) },
                                onChange = { setCup(if (onTemp) coffee.crema.core.CupField.BrewTemp else coffee.crema.core.CupField.Preinf, it) },
                                enabled = !preinfOff,
                                gate = brewGate,
                                editKey = shot?.key,
                                footer = {
                                    if (preinfOff) PreinfusionNotAdjustableNote()
                                    val offset = if (onTemp && ui.fromCup(coffee.crema.core.CupField.BrewTemp)) brewDial?.offsetLabel(brewTemp) else null
                                    if (offset != null && brewDial != null) {
                                        BrewTempOffsetRow(offset, enabled = brewGate.editable) {
                                            setCup(coffee.crema.core.CupField.BrewTemp, null)
                                        }
                                    }
                                },
                            )
                            // The tablet's saved values, sent to the DE1 as they change.
                            val onTime = flushMode == FlushMode.Time
                            QcCell(
                                modifier = Modifier.weight(1f),
                                header = {
                                    CremaSplitLabel(
                                        prefix = "Flush",
                                        options = listOf(SplitOption("time", "Time"), SplitOption("temp", "Temp")),
                                        value = flushMode.value, onChange = { flushMode = FlushMode.of(it) },
                                    )
                                },
                                value = (if (onTime) ui.qcFlushTimeS else ui.qcFlushTempC).toDouble(),
                                unit = if (onTime) "s" else "°C",
                                step = if (onTime) 1.0 else 0.5,
                                min = if (onTime) QcBounds.FLUSH_TIME_MIN_S else QcBounds.FLUSH_TEMP_MIN_C,
                                max = if (onTime) QcBounds.FLUSH_TIME_MAX_S else QcBounds.FLUSH_TEMP_MAX_C,
                                presets = if (onTime) listOf(2.0, 4.0, 6.0, 8.0) else listOf(88.0, 92.0, 95.0, 97.0),
                                fmt = { if (it % 1.0 == 0.0) fmt("%.0f", it) else fmt("%.1f", it) },
                                onChange = { if (onTime) vm.setQcFlushTime(it.toFloat()) else vm.setQcFlushTemp(it.toFloat()) },
                                gate = ui.gate(if (onTime) Setting.QC_FLUSH_TIME else Setting.QC_FLUSH_TEMP),
                            )
                        }
                        // Steam — Time | Flow | Temp, wired to the same persisted QC
                        // state the tablet uses (vm.setQcSteam*). Temp 0 = heater off:
                        // the dot arms/disarms it and greys the bar; the 135 floor keeps
                        // the user out of the firmware's silent <135 → 0 snap band.
                        // Full-width so the 3-way label + dot never crowd (sheet scrolls).
                        // While a milk probe reads (#857), Time is Stop at and its dot
                        // turns the probe's stop on and off; Change shows the time behind it.
                        val probe = ui.steamProbeControls(vm)
                        var changing by remember { mutableStateOf(false) }
                        // While a recipe's Steam step sets the milk or the time, this card is that step for this cup (#1207).
                        val cupSteam = ui.cupSteam()
                        val steamSide = rememberCupSteamSide(cupSteam)
                        val steamCell = cupSteam?.takeIf { steamMode == SteamMode.Time }?.let(steamSide::cell)
                        val stopAt = probe?.takeIf { steamMode == SteamMode.Time && steamCell?.milk != true && it.stopAt(changing) }
                        // A recipe with no Steam step to set has none.
                        if (shot == null || cupSteam != null) QcCell(
                            modifier = Modifier.fillMaxWidth(),
                            header = {
                                CremaSplitLabel(
                                    prefix = "Steam",
                                    options = listOfNotNull(SplitOption(CupSteamSide.MILK, "Milk").takeIf { steamSide.hasMilk }, SplitOption("time", if (stopAt != null) "Stop at" else "Time"), SplitOption("flow", "Flow"), SplitOption("temp", "Temp")),
                                    value = if (steamCell?.milk == true) CupSteamSide.MILK else steamMode.value, onChange = { steamSide.tap(it); steamMode = SteamMode.of(it); changing = false },
                                    dot = steamMode == SteamMode.Temp || steamMode == SteamMode.Time && probe != null,
                                    dotOn = if (steamMode == SteamMode.Temp) ui.qcSteamTempC > 0 else probe?.allowed == true,
                                    onDot = {
                                        if (steamMode == SteamMode.Temp) vm.setQcSteamTemp(if (ui.qcSteamTempC > 0) 0f else QcSteam.DEFAULT_TEMP_C.toFloat()) else probe?.run { onAllow(!allowed) }
                                        changing = false
                                    },
                                    dotGate = ui.gate(if (steamMode == SteamMode.Temp) Setting.QC_STEAM_TEMP else Setting.QC_STEAM_TIME),
                                )
                            },
                            value = stopAt?.stopAtC?.toDouble() ?: steamCell?.value ?: when (steamMode) { SteamMode.Flow -> ui.qcSteamFlowMlS.toDouble(); SteamMode.Temp -> ui.qcSteamTempC.toDouble(); SteamMode.Time -> ui.steamTimeShownS().toDouble() },
                            editKey = listOf(steamMode, stopAt != null, cupSteam?.runId, cupSteam?.step?.stepId),
                            unit = if (stopAt != null) "°C" else steamCell?.unit ?: when (steamMode) { SteamMode.Flow -> "ml/s"; SteamMode.Temp -> "°C"; SteamMode.Time -> "s" },
                            step = steamCell?.step?.takeIf { stopAt == null } ?: when (steamMode) { SteamMode.Flow -> 0.1; SteamMode.Temp -> 0.5; SteamMode.Time -> 1.0 },
                            min = if (stopAt != null) MilkStopAnswer.LEAST_C.toDouble() else steamCell?.min ?: when (steamMode) { SteamMode.Flow -> QcSteam.MIN_FLOW_ML_S; SteamMode.Temp -> QcSteam.MIN_TEMP_C; SteamMode.Time -> QcSteam.MIN_TIME_S },
                            max = if (stopAt != null) MilkStopAnswer.MOST_C.toDouble() else steamCell?.max ?: when (steamMode) { SteamMode.Flow -> QcSteam.MAX_FLOW_ML_S; SteamMode.Temp -> QcSteam.MAX_TEMP_C; SteamMode.Time -> QcSteam.MAX_TIME_S },
                            presets = if (stopAt != null) SteamProbeControls.PRESETS else steamCell?.chips ?: when (steamMode) { SteamMode.Flow -> listOf(0.6, 0.9, 1.2, 1.6, 2.0); SteamMode.Temp -> listOf(140.0, 145.0, 148.0, 150.0, 155.0); SteamMode.Time -> listOf(5.0, 10.0, 15.0, 20.0, 30.0) },
                            fmt = { if (it % 1.0 == 0.0) fmt("%.0f", it) else fmt("%.1f", it) },
                            enabled = !(steamMode == SteamMode.Temp && ui.qcSteamTempC <= 0f),
                            onChange = { if (stopAt != null) stopAt.onStopAt(it.toFloat()) else if (cupSteam != null && steamCell != null) vm.setSteamStep(cupSteam, steamCell.set(it)) else when (steamMode) { SteamMode.Flow -> vm.setQcSteamFlow(it.toFloat()); SteamMode.Temp -> vm.setQcSteamTemp(it.toFloat()); SteamMode.Time -> vm.setQcSteamTime(it.toFloat()) } },
                            gate = cupSteam?.gate?.takeIf { steamMode == SteamMode.Time } ?: ui.gate(when (steamMode) { SteamMode.Flow -> Setting.QC_STEAM_FLOW; SteamMode.Temp -> Setting.QC_STEAM_TEMP; SteamMode.Time -> Setting.QC_STEAM_TIME }),
                            below = {
                                Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                                    if (cupSteam != null && steamCell != null) CupSteamRow(cupSteam, ui.weightUnit) { vm.setSteamStep(cupSteam, null) }
                                    SteamProbeLine(ui, what = steamMode == SteamMode.Time && steamCell?.milk != true, changing = changing, onChange = { changing = !changing })
                                    coffee.crema.ui.components.SteamCardLine(ui, steamMode == SteamMode.Time, onCalibrate = { onDismiss(); vm.steamMilk.openCalibration() })
                                }
                            },
                        )
                        // Hot water — Temp | ‹mode› ▾ (spec §2.7), wired to the VM
                        // (tablet parity): the mode is a menu in the label and the
                        // full readout sits inline after the value, so the cell
                        // keeps header, stepper and chips like Steam and Flush. No
                        // disable dot: 0 isn't a clean "off" here (the
                        // de1app/Decenza cross-check).
                        val dose = ui.hotWaterDose()
                        val waterHeader: @Composable () -> Unit = {
                            HotWaterHeader(
                                waterMode = waterMode,
                                onWaterMode = { waterMode = it },
                                mode = dose.mode,
                                onMode = { vm.setHotWaterDose(dose.copy(mode = it)) },
                                gate = ui.gate(Setting.QC_HOT_WATER_MODE),
                            )
                        }
                        // Not for a recipe's shot: its ratio goes by the profile's.
                        if (shot != null) Unit
                        else if (waterMode == WaterMode.Temp) {
                            QcCell(
                                modifier = Modifier.fillMaxWidth(),
                                header = waterHeader,
                                value = ui.qcHotWaterTempC.toDouble(),
                                unit = "°C",
                                step = 1.0,
                                min = QcBounds.WATER_TEMP_MIN_C,
                                max = QcBounds.WATER_TEMP_MAX_C,
                                presets = listOf(60.0, 75.0, 85.0, 92.0, 96.0),
                                fmt = { fmt("%.0f", it) },
                                onChange = { vm.setQcHotWaterTemp(it.toFloat()) },
                                gate = ui.gate(Setting.QC_HOT_WATER_TEMP),
                            )
                        } else {
                            val hw = hotWaterStepper(dose, vm::setHotWaterDose)
                            QcCell(
                                modifier = Modifier.fillMaxWidth(),
                                header = waterHeader,
                                value = hw.value,
                                unit = hw.unit.orEmpty(),
                                step = hw.step,
                                min = hw.min,
                                max = hw.max,
                                presets = hw.chips,
                                fmt = hw.fmt,
                                presetFmt = hw.chipFmt,
                                presetActive = hw.chipActive,
                                extra = hw.extraChip,
                                onChange = hw.onChange,
                                gate = ui.gate(hw.setting),
                                sub = hotWaterSubLine(ui.hotWaterTarget, ui.weightUnit, ui.volumeUnit, dose.ratio, long = true, fontSize = 11.sp),
                            )
                        }
                    }
                }
                "chart" -> {
                    val tel = CremaTheme.telemetry
                    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        Text(
                            "Which channels draw on the live chart.",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            modifier = Modifier.padding(bottom = 4.dp),
                        )
                        ChannelGroupRow("gauge", tel.pressure, "pressure" to "Pressure", "resistance" to "Resistance", tel.pressure2, ui, vm)
                        ChannelGroupRow("drop", tel.flow, "flow" to "Flow", "dispensedVolume" to "Volume", tel.flow2, ui, vm) {
                            // Flow calibration's chip (#674): a tap opens the profile's sheet.
                            val flowCalUi by vm.flowCal.ui.collectAsStateWithLifecycle()
                            coffee.crema.ui.components.FlowCalChip(flowCalUi.view, compact = true, onOpen = vm.flowCal::open)
                        }
                        ChannelGroupRow("thermometer", tel.temp, "headTemp" to "Coffee temp", "mixTemp" to "Water temp", tel.temp2, ui, vm)
                        ChannelGroupRow("scales", tel.weight, "weight" to "Weight", "weightFlow" to "Weight flow", tel.weight2, ui, vm)
                    }
                }
                "shot" -> {
                    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        Text(
                            "Behaviour armed for the next shot.",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            modifier = Modifier.padding(bottom = 4.dp),
                        )
                        ShotToggleRow("Stop on weight", ui.stopOnWeight, vm::setStopOnWeight, ui.gate(Setting.STOP_ON_WEIGHT))
                        ShotToggleRow("Auto-tare on start", ui.autoTare, vm::setAutoTare, ui.gate(Setting.AUTO_TARE))
                        ShotToggleRow("Pre-flush before shot", ui.preFlush, vm::setPreFlush, ui.gate(Setting.PRE_FLUSH))
                        ShotToggleRow("Steam purge after", ui.steamPurge, vm::setSteamPurge, ui.gate(Setting.STEAM_PURGE))
                        ShotToggleRow("Steam eco mode", ui.steamEco, vm::setSteamEco, ui.gate(Setting.STEAM_ECO))
                    }
                }
            }

            // Foot: Reset + Save. The dial is a per-shot override (baked into
            // the next shot) that never touches the saved profile — Reset
            // clears it. Save is the header's: each changed part to its owner.
            if (quickSave.offersSaveToProfile == true) {
                CremaButton(
                    modifier = Modifier.align(Alignment.End),
                    onClick = { if (quickSave.profileNeedsName) savePrompt = QuickSavePrompt.Copy else vm.quickSave(toProfile = true) },
                    variant = CremaButtonVariant.Text,
                    label = "Save to profile instead…",
                )
            }
            Row(
                Modifier.fillMaxWidth().padding(top = 2.dp),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                CremaButton(
                    onClick = vm::resetQuickControls,
                    variant = CremaButtonVariant.Tonal,
                    icon = "arrow-counter-clockwise",
                    enabled = ui.hasCupChanges() && cupGate.editable || ui.cupSteam()?.run { isSet && gate.editable } == true,
                    label = "Reset",
                )
                Spacer(Modifier.weight(1f))
                if (quickSave.offersSaveAsNew) {
                    CremaButton(
                        onClick = { savePrompt = QuickSavePrompt.AsNew },
                        variant = CremaButtonVariant.Text,
                        label = "Save as new…",
                    )
                }
                CremaButton(
                    onClick = onSave,
                    variant = CremaButtonVariant.Filled,
                    icon = "bookmark-simple",
                    enabled = quickSave.enabled,
                    label = quickSave.label,
                )
            }
        }
    }

    savePrompt?.let { prompt ->
        QuickSaveNameDialog(
            title = prompt.title,
            seed = quickSave.copyNameSeed,
            label = prompt.fieldLabel,
            onSave = { name -> savePrompt = null; vm.quickSave(name, prompt) },
            onDismiss = { savePrompt = null },
        )
    }
}

// One Quick-Controls stepper cell (proto .pf-qc-step): header, − value +, presets.
@Composable
private fun QcCell(
    modifier: Modifier,
    header: @Composable () -> Unit,
    value: Double,
    unit: String,
    step: Double,
    min: Double,
    max: Double,
    presets: List<Double>,
    fmt: (Double) -> String,
    onChange: (Double) -> Unit,
    enabled: Boolean = true,
    gate: RowGate = RowGate.Open,
    /** Optional content under the stepper row (the brew-temp offset hint). */
    footer: @Composable () -> Unit = {},
    /** Optional content under the presets (the Steam card's milk line, #848). */
    below: @Composable () -> Unit = {},
    /** Optional secondary text inline after the value, on its row (the hot-water
     *  readout): one line, so the cell keeps its height. */
    sub: (@Composable () -> Unit)? = null,
    /** The presets' labels and which is active, when they differ from the value's. */
    presetFmt: ((Double) -> String)? = null,
    presetActive: ((Double) -> Boolean)? = null,
    /** One more preset after [presets] that isn't a number (hot water's No limit). */
    extra: StepperExtraChip? = null,
    /** The preset with a copper ring (the bag's saved grind, #488). */
    presetRing: ((Double) -> Boolean)? = null,
    /** False keeps a typed value outside [min]..[max] as typed (a grind, #488). */
    clampTyped: Boolean = true,
    /** No number to show (a grind not set or not a plain number, #488 round 2):
     *  its text in the value's place, no unit, and the first + or − goes to its start. */
    blank: coffee.crema.ui.components.StepperBlank? = null,
    /** Reads a typed value through the core (the grind: "4⅓", "4 1/3"), with the field starting from [fmt]'s text. */
    parse: ((String) -> Double?)? = null,
    /** The full keyboard for typing (a thirds scale's "4 1/3"). */
    fullKeyboard: Boolean = false,
    /** Takes typed text [parse] doesn't read as a number (Brew's text grind, #28). */
    onText: ((String) -> Unit)? = null,
    /** Whose value this is, with [unit] ([TapToEditValue]). */
    editKey: Any? = null,
    /** Not the recipe's own, for this cup (#1494). */
    changed: Boolean = false,
    /** The value's name for a screen reader. */
    valueLabel: String? = null,
) {
    val presetLabel = gate.fmt(presetFmt ?: fmt)
    val fmt = gate.fmt(fmt)
    Surface(shape = RoundedCornerShape(14.dp), color = MaterialTheme.colorScheme.surfaceContainer, modifier = modifier) {
        Column(Modifier.padding(start = 12.dp, end = 12.dp, top = 10.dp, bottom = 12.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            header()
            Row(
                Modifier.fillMaxWidth().alpha(if (enabled) 1f else 0.4f).gated(gate),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                QcRoundBtn("minus") { onChange(blank?.start ?: (value - step).coerceIn(min, max)) }
                Row(
                    if (sub != null) Modifier.weight(1f).padding(horizontal = 8.dp) else Modifier,
                    horizontalArrangement = Arrangement.Center,
                    verticalAlignment = Alignment.Bottom,
                ) {
                    TapToEditValue(
                        value = blank?.start ?: value,
                        min = min,
                        max = max,
                        onCommit = onChange,
                        editStyle = TextStyle(fontFamily = JetBrainsMono, fontWeight = FontWeight.Medium, fontSize = 23.sp),
                        enabled = enabled,
                        clampTyped = clampTyped,
                        parse = parse,
                        editText = fmt,
                        fullKeyboard = fullKeyboard,
                        initialText = blank?.editText,
                        onText = onText,
                        commitUnchanged = blank != null,
                        editKey = listOf(unit, editKey),
                        modifier = if (valueLabel != null) Modifier.semantics { contentDescription = valueLabel } else Modifier,
                    ) {
                        Text(
                            blank?.text ?: fmt(value),
                            style = TextStyle(fontFamily = JetBrainsMono, fontWeight = FontWeight.Medium, fontSize = 23.sp, fontFeatureSettings = "tnum").changedForCup(changed),
                            color = if (changed) MaterialTheme.colorScheme.primary else Color.Unspecified,
                        )
                    }
                    if (unit.isNotEmpty() && blank == null) Text(
                        unit,
                        style = MaterialTheme.typography.bodySmall.copy(fontSize = 12.sp),
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.padding(start = 2.dp, bottom = 2.dp),
                    )
                    if (sub != null) Box(Modifier.weight(1f, fill = false).padding(start = 8.dp, bottom = 4.dp)) { sub() }
                }
                QcRoundBtn("plus") { onChange(blank?.start ?: (value + step).coerceIn(min, max)) }
            }
            footer()
            Row(Modifier.fillMaxWidth().alpha(if (enabled) 1f else 0.4f).gated(gate), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                presets.forEach { p ->
                    QcPreset(presetLabel(p), presetActive?.invoke(p) ?: (blank == null && kotlin.math.abs(p - value) < 0.001), ringed = presetRing?.invoke(p) == true) { onChange(p) }
                }
                if (extra != null) {
                    QcPreset(extra.label, extra.active, Modifier.semantics { contentDescription = extra.description }, onClick = extra.onClick)
                }
            }
            below()
            GateNote(gate)
        }
    }
}

/** One preset chip under a [QcCell] stepper; secondary-container fill when on. */
@Composable
private fun RowScope.QcPreset(label: String, on: Boolean, modifier: Modifier = Modifier, ringed: Boolean = false, onClick: () -> Unit) {
    Box(
        modifier
            .weight(1f)
            .clip(RoundedCornerShape(8.dp))
            .background(if (on) MaterialTheme.colorScheme.secondaryContainer else MaterialTheme.colorScheme.surfaceContainerHighest)
            // The bag's saved value (#488): a copper ring.
            .then(if (ringed) Modifier.border(1.5.dp, MaterialTheme.colorScheme.primary, RoundedCornerShape(8.dp)).semantics { contentDescription = "$label, saved on the bag" } else Modifier)
            .clickable(onClick = onClick)
            .padding(vertical = 5.dp),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            label,
            style = TextStyle(fontFamily = JetBrainsMono, fontSize = 11.sp, fontFeatureSettings = "tnum"),
            color = if (on) MaterialTheme.colorScheme.onSecondaryContainer else MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
}

@Composable
private fun QcRoundBtn(icon: String, onClick: () -> Unit) {
    // Held, it repeats with acceleration (#488).
    Surface(shape = CircleShape, color = MaterialTheme.colorScheme.surfaceContainerHighest, modifier = Modifier.size(34.dp).clip(CircleShape).repeatingPress(icon, onClick)) {
        Box(contentAlignment = Alignment.Center) { PhIcon(icon, sizeDp = 15) }
    }
}

// Chart tab: one channel family — icon + primary/secondary mini toggles.
@Composable
private fun ChannelGroupRow(
    icon: String,
    color: Color,
    primary: Pair<String, String>,
    secondary: Pair<String, String>,
    secondaryColor: Color,
    ui: MainUiState,
    vm: MainViewModel,
    /** After the toggles (the flow calibration chip on the Flow row). */
    trailing: @Composable () -> Unit = {},
) {
    Surface(shape = RoundedCornerShape(12.dp), color = MaterialTheme.colorScheme.surfaceContainer) {
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 11.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            PhIcon(icon, sizeDp = 18, tint = color)
            MiniToggle(primary.second, primary.first in ui.chartChannels, color, Modifier.weight(1f)) {
                vm.toggleChartChannel(primary.first, it)
            }
            MiniToggle(secondary.second, secondary.first in ui.chartChannels, secondaryColor, Modifier.weight(1f)) {
                vm.toggleChartChannel(secondary.first, it)
            }
            trailing()
        }
    }
}

// Shot tab: one full-width behaviour toggle row.
@Composable
private fun ShotToggleRow(label: String, on: Boolean, onChange: (Boolean) -> Unit, gate: RowGate = RowGate.Open) {
    Surface(shape = RoundedCornerShape(12.dp), color = MaterialTheme.colorScheme.surfaceContainer) {
        Row(
            Modifier.fillMaxWidth().gated(gate).clickable { onChange(!on) }.padding(horizontal = 12.dp, vertical = 12.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            // An unknown value (a remote before the hub's snapshot) shows "—".
            if (gate.unknown) Text("—", style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
            else MiniPill(on, MaterialTheme.colorScheme.primary)
            Column(Modifier.weight(1f)) {
                Text(label, style = MaterialTheme.typography.bodyMedium.copy(fontSize = 13.sp, fontWeight = FontWeight.Medium))
                GateNote(gate)
            }
        }
    }
}

// Mini pill toggle (proto .qc-mini) + label.
@Composable
private fun MiniToggle(label: String, on: Boolean, color: Color, modifier: Modifier = Modifier, onChange: (Boolean) -> Unit) {
    Row(
        modifier
            .clip(RoundedCornerShape(8.dp))
            .clickable { onChange(!on) }
            .padding(vertical = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        MiniPill(on, color)
        Text(
            label,
            style = MaterialTheme.typography.bodyMedium.copy(fontSize = 12.5.sp, fontWeight = FontWeight.Medium),
            color = if (on) MaterialTheme.colorScheme.onSurface else MaterialTheme.colorScheme.onSurfaceVariant,
            maxLines = 1,
        )
    }
}

@Composable
private fun MiniPill(on: Boolean, color: Color) {
    Box(
        Modifier
            .size(width = 38.dp, height = 22.dp)
            .clip(RoundedCornerShape(999.dp))
            .background(if (on) color else MaterialTheme.colorScheme.surfaceContainerHighest)
            .border(
                1.dp,
                if (on) Color.Transparent else MaterialTheme.colorScheme.outline,
                RoundedCornerShape(999.dp),
            ),
        contentAlignment = if (on) Alignment.CenterEnd else Alignment.CenterStart,
    ) {
        Box(
            Modifier
                .padding(horizontal = 3.dp)
                .size(if (on) 16.dp else 12.dp)
                .clip(CircleShape)
                .background(if (on) Color.White else MaterialTheme.colorScheme.outline),
        )
    }
}

/* ── Devices sheet (proto DevicesSheet) ─────────────────────────────────── */

/** Close an already open Devices layer on a machine activity transition, in
 * the same composition that reveals Stop. Key only on known activity, not
 * connecting/unknown link state. A deliberate reopen during a shot can still
 * offer the existing reconnect and disconnect controls. */
@Composable
internal fun rememberDevicesSheetOpen(ui: MainUiState): MutableState<Boolean> =
    remember(ui.scaleAssignmentBusy(), ui.machineStateName?.takeIf { it.isAppStartedFlow() }) { mutableStateOf(false) }

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun PhoneDevicesSheet(
    ui: MainUiState,
    connected: Boolean,
    scaleConnected: Boolean,
    onConnect: (String) -> Unit,
    onForgetDe1: () -> Unit,
    onForgetScale: () -> Unit,
    onForgetDoseScale: () -> Unit,
    onMirrorFrom: (host: String, port: Int) -> Unit,
    onStopMirroring: () -> Unit,
    onConnectDirectly: () -> Unit,
    onPairAgain: () -> Unit,
    /** The picker's Allow while local network access is missing (API 37+). */
    onAllowLocalNetwork: () -> Unit,
    onDismiss: () -> Unit,
    /** "Retry now" on a reconnecting device (true = the DE1, false = the scale). */
    onRetry: (de1: Boolean) -> Unit = {},
    /** The grinder row's readings and actions; the row shows only with [MainUiState.showGrinderDevice]. */
    grinder: GrinderDeviceHooks? = null,
) {
    coffee.crema.ui.brewlog.CoversBrew()
    ModalBottomSheet(
        onDismissRequest = onDismiss,
        containerColor = MaterialTheme.colorScheme.surfaceContainerHigh,
    ) {
        DevicesPanel(
            ui = ui,
            connected = connected,
            scaleConnected = scaleConnected,
            onConnect = onConnect,
            onForgetDe1 = onForgetDe1,
            onForgetScale = onForgetScale,
            onForgetDoseScale = onForgetDoseScale,
            onMirrorFrom = onMirrorFrom,
            onStopMirroring = onStopMirroring,
            onConnectDirectly = onConnectDirectly,
            onPairAgain = onPairAgain,
            onAllowLocalNetwork = onAllowLocalNetwork,
            onRetry = onRetry,
            grinder = grinder,
            modifier = Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = CremaEdge).padding(bottom = 20.dp),
        )
    }
}

/** The Devices panel body — DE1 + scale rows, auto-connect toggles, scan, and the
 *  multi-device section — shared by the phone bottom-sheet and the tablet surfaces
 *  (#2), so both form factors show the identical connection controls. */
@Composable
fun DevicesPanel(
    ui: MainUiState,
    connected: Boolean,
    scaleConnected: Boolean,
    onConnect: (String) -> Unit,
    onForgetDe1: () -> Unit,
    onForgetScale: () -> Unit,
    onForgetDoseScale: () -> Unit,
    onMirrorFrom: (host: String, port: Int) -> Unit,
    onStopMirroring: () -> Unit,
    onConnectDirectly: () -> Unit,
    onPairAgain: () -> Unit,
    /** The picker's Allow while local network access is missing (API 37+). */
    onAllowLocalNetwork: () -> Unit,
    modifier: Modifier = Modifier,
    /** "Retry now" on a reconnecting device (true = the DE1, false = the scale). */
    onRetry: (de1: Boolean) -> Unit = {},
    /** The grinder row's readings and actions; the row shows only with [MainUiState.showGrinderDevice]. */
    grinder: GrinderDeviceHooks? = null,
) {
    Column(
        modifier,
        verticalArrangement = Arrangement.spacedBy(2.dp),
    ) {
            Column(Modifier.padding(bottom = 8.dp)) {
                Text("Devices", style = MaterialTheme.typography.headlineSmall.copy(fontSize = 21.sp))
                Text(
                    "Bluetooth connections",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            if (!ui.bluetoothOn) {
                Surface(
                    shape = RoundedCornerShape(12.dp),
                    color = MaterialTheme.colorScheme.errorContainer,
                    modifier = Modifier.fillMaxWidth().padding(bottom = 6.dp),
                ) {
                    Row(
                        Modifier.padding(horizontal = 14.dp, vertical = 11.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(10.dp),
                    ) {
                        PhIcon("bluetooth-slash", sizeDp = 18, tint = MaterialTheme.colorScheme.onErrorContainer)
                        Text(
                            "Bluetooth is off — turn it on to connect a machine or scale.",
                            style = MaterialTheme.typography.bodySmall.copy(fontSize = 12.5.sp),
                            color = MaterialTheme.colorScheme.onErrorContainer,
                        )
                    }
                }
            }
            DeviceRow(
                kind = "Machine",
                name = if (connected) "Decent DE1" else "Decent DE1",
                icon = "sliders-horizontal",
                stat = if (connected) {
                    listOfNotNull("Connected", ui.de1Firmware).joinToString(" · ")
                } else {
                    when {
                        ui.de1Reconnecting -> "Reconnecting…"
                        ui.bleState == De1BleManager.State.SCANNING -> "Scanning…"
                        ui.bleState == De1BleManager.State.CONNECTING || ui.bleState == De1BleManager.State.DISCOVERING || ui.bleState == De1BleManager.State.SUBSCRIBING -> "Connecting…"
                        else -> "Not connected"
                    }
                },
                on = connected,
                reconnecting = !connected && ui.de1Reconnecting,
                onRetry = { onRetry(true) },
                onAction = { onConnect("machine") },
                actionEnabled = ui.bluetoothOn,
                remembered = ui.rememberedDe1Address != null,
                onForget = onForgetDe1,
            )
            if (!connected) HubHoldsMachineNotice(ui, onConnectThrough = onMirrorFrom)
            HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
            ScaleRoleRow(ui, coffee.crema.core.ScaleRole.Cup, onConnect, onForgetScale, { onRetry(false) })
            HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
            ScaleRoleRow(ui, coffee.crema.core.ScaleRole.Dose, onConnect, onForgetDoseScale, { onConnect("retry-dose-scale") })
            if (grinder != null && (ui.showGrinderDevice || ui.hasBluetoothGrinder || ui.rememberedGrinderAddress != null)) {
                HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
                GrinderDeviceRow(ui, grinder)
            }
            if (ui.showProbeDevice) {
                HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
                val link = ui.thermometer
                val up = link.link == coffee.crema.ble.ThermometerBleManager.State.READY || link.comingUp
                DeviceRow(
                    kind = "Milk probe", chip = "Alpha", name = coffee.crema.ui.probeName(ui.probe?.source, link.name), icon = "thermometer",
                    stat = ui.probeDeviceStat(), on = ui.probeRailDot() == GrinderDot.CONNECTED, dotColor = grinderDotColor(ui.probeRailDot() ?: GrinderDot.OFF),
                    actionLabel = if (up) "Disconnect" else "Connect", actionNeutral = up, onAction = { onConnect("probe") }, actionEnabled = ui.bluetoothOn,
                    remembered = ui.rememberedThermometerAddress != null, onForget = { onConnect("forget-probe") },
                    reconnecting = link.reconnecting, onRetry = { onConnect("retry-probe") },
                )
            }
            Spacer(Modifier.height(14.dp))
            MultiDeviceSection(ui, onMirrorFrom, onStopMirroring, onConnectDirectly, onPairAgain, onAllowLocalNetwork)
            Text(
                "Choose a scale for each role. Acaia, Bookoo, Decent, Felicita and more are supported.",
                style = MaterialTheme.typography.bodySmall.copy(fontSize = 11.5.sp),
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.fillMaxWidth().padding(top = 10.dp),
                textAlign = androidx.compose.ui.text.style.TextAlign.Center,
            )
        }
}

/** Tablet Devices bottom-sheet — the shorter, side-by-side [DevicesPanelWide] (#2). */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun TabletDevicesSheet(
    ui: MainUiState,
    connected: Boolean,
    scaleConnected: Boolean,
    onConnect: (String) -> Unit,
    onForgetDe1: () -> Unit,
    onForgetScale: () -> Unit,
    onForgetDoseScale: () -> Unit,
    onMirrorFrom: (host: String, port: Int) -> Unit,
    onStopMirroring: () -> Unit,
    onConnectDirectly: () -> Unit,
    onPairAgain: () -> Unit,
    /** The picker's Allow while local network access is missing (API 37+). */
    onAllowLocalNetwork: () -> Unit,
    onDismiss: () -> Unit,
    /** "Retry now" on a reconnecting device (true = the DE1, false = the scale). */
    onRetry: (de1: Boolean) -> Unit = {},
    /** The grinder tile's readings and actions; the tile shows only with [MainUiState.showGrinderDevice]. */
    grinder: GrinderDeviceHooks? = null,
) {
    coffee.crema.ui.brewlog.CoversBrew()
    ModalBottomSheet(
        onDismissRequest = onDismiss,
        sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true),
        sheetMaxWidth = 820.dp,
    ) {
        DevicesPanelWide(
            ui = ui,
            connected = connected,
            scaleConnected = scaleConnected,
            onConnect = onConnect,
            onForgetDe1 = onForgetDe1,
            onForgetScale = onForgetScale,
            onForgetDoseScale = onForgetDoseScale,
            onMirrorFrom = onMirrorFrom,
            onStopMirroring = onStopMirroring,
            onConnectDirectly = onConnectDirectly,
            onPairAgain = onPairAgain,
            onAllowLocalNetwork = onAllowLocalNetwork,
            onRetry = onRetry,
            grinder = grinder,
            modifier = Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = CremaEdge).padding(top = 2.dp, bottom = 10.dp),
        )
    }
}

/** Wide (tablet) Devices layout — Machine | Scale | Other devices side by side, so
 *  the sheet stays short (about the Quick Controls height) instead of a tall stack.
 *  Reuses the same [DeviceRow] the phone sheet uses, one per card (#2). */
@Composable
fun DevicesPanelWide(
    ui: MainUiState,
    connected: Boolean,
    scaleConnected: Boolean,
    onConnect: (String) -> Unit,
    onForgetDe1: () -> Unit,
    onForgetScale: () -> Unit,
    onForgetDoseScale: () -> Unit,
    onMirrorFrom: (host: String, port: Int) -> Unit,
    onStopMirroring: () -> Unit,
    onConnectDirectly: () -> Unit,
    onPairAgain: () -> Unit,
    /** The picker's Allow while local network access is missing (API 37+). */
    onAllowLocalNetwork: () -> Unit,
    modifier: Modifier = Modifier,
    /** "Retry now" on a reconnecting device (true = the DE1, false = the scale). */
    onRetry: (de1: Boolean) -> Unit = {},
    /** The grinder tile's readings and actions; the tile shows only with [MainUiState.showGrinderDevice]. */
    grinder: GrinderDeviceHooks? = null,
) {
    val machineStat = if (connected) {
        listOfNotNull("Connected", ui.de1Firmware).joinToString(" · ")
    } else if (ui.de1Reconnecting) {
        "Reconnecting…"
    } else when (ui.bleState) {
        De1BleManager.State.SCANNING -> "Scanning…"
        De1BleManager.State.CONNECTING, De1BleManager.State.DISCOVERING, De1BleManager.State.SUBSCRIBING -> "Connecting…"
        else -> "Not connected"
    }
    Column(modifier, verticalArrangement = Arrangement.spacedBy(10.dp)) {
        Row(
            Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Column {
                Text("Devices", style = MaterialTheme.typography.headlineSmall, color = MaterialTheme.colorScheme.onSurface)
                Text(
                    "Bluetooth connections",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
        if (!ui.bluetoothOn) {
            Surface(
                shape = RoundedCornerShape(12.dp),
                color = MaterialTheme.colorScheme.errorContainer,
                modifier = Modifier.fillMaxWidth(),
            ) {
                Row(
                    Modifier.padding(horizontal = 14.dp, vertical = 11.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    PhIcon("bluetooth-slash", sizeDp = 18, tint = MaterialTheme.colorScheme.onErrorContainer)
                    Text(
                        "Bluetooth is off — turn it on to connect a machine or scale.",
                        style = MaterialTheme.typography.bodySmall.copy(fontSize = 12.5.sp),
                        color = MaterialTheme.colorScheme.onErrorContainer,
                    )
                }
            }
        }
        // Machine / Scale / Other-devices as reusable tiles, laid out adaptively.
        val machineTile: @Composable (Modifier) -> Unit = { m ->
            WideDeviceTile(
                name = "Decent DE1", icon = "sliders-horizontal",
                stat = machineStat, on = connected,
                actionLabel = if (connected) "Disconnect" else "Connect",
                actionIcon = if (connected) "sign-out" else "bluetooth",
                onAction = { onConnect("machine") }, actionEnabled = ui.bluetoothOn,
                remembered = ui.rememberedDe1Address != null,
                onForget = onForgetDe1,
                reconnecting = !connected && ui.de1Reconnecting,
                onRetry = { onRetry(true) },
                modifier = m,
            )
        }
        val scaleTile: @Composable (Modifier) -> Unit = { m ->
            WideDeviceCard(m) {
                Column {
                    ScaleRoleRow(ui, coffee.crema.core.ScaleRole.Cup, onConnect, onForgetScale, { onRetry(false) })
                    HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
                    ScaleRoleRow(ui, coffee.crema.core.ScaleRole.Dose, onConnect, onForgetDoseScale, { onConnect("retry-dose-scale") })
                }
            }
        }
        val otherCard: @Composable (Modifier) -> Unit = { m ->
            WideDeviceCard(m) {
                Column(Modifier.padding(vertical = 10.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    Text(
                        "Other devices",
                        style = MaterialTheme.typography.labelMedium.copy(fontWeight = FontWeight.SemiBold),
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    MultiDeviceSection(ui, onMirrorFrom, onStopMirroring, onConnectDirectly, onPairAgain, onAllowLocalNetwork, showHeader = false)
                }
            }
        }
        val grinderTile: (@Composable (Modifier) -> Unit)? = if (grinder != null && (ui.showGrinderDevice || ui.hasBluetoothGrinder || ui.rememberedGrinderAddress != null)) {
            { m -> GrinderDeviceTile(ui, grinder, m) }
        } else {
            null
        }
        if (!connected) HubHoldsMachineNotice(ui, onConnectThrough = onMirrorFrom)
        // Three across when there's room; on a narrow sheet (a 7" tablet in portrait,
        // ~600dp) Machine + Scale share a row and Other devices spans below — otherwise
        // the third column crushes the mirroring text to one character per line.
        // A grinder tile (opt-in) joins Machine and Scale on the first row, and
        // Other devices spans below, so no column gets too narrow.
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.Top) {
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                machineTile(Modifier.fillMaxWidth())
                grinderTile?.invoke(Modifier.fillMaxWidth())
                if (ui.showProbeDevice) {
                    val link = ui.thermometer
                    val up = link.link == coffee.crema.ble.ThermometerBleManager.State.READY || link.comingUp
                    WideDeviceTile(
                        name = coffee.crema.ui.probeName(ui.probe?.source, link.name), chip = "Alpha", icon = "thermometer",
                        stat = ui.probeDeviceStat(), on = ui.probeRailDot() == GrinderDot.CONNECTED, dotColor = grinderDotColor(ui.probeRailDot() ?: GrinderDot.OFF),
                        actionLabel = if (up) "Disconnect" else "Connect", actionIcon = if (up) "sign-out" else "bluetooth", actionNeutral = up,
                        onAction = { onConnect("probe") }, actionEnabled = ui.bluetoothOn,
                        remembered = ui.rememberedThermometerAddress != null, onForget = { onConnect("forget-probe") },
                        reconnecting = link.reconnecting, onRetry = { onConnect("retry-probe") },
                        modifier = Modifier.fillMaxWidth(),
                    )
                }
            }
            scaleTile(Modifier.weight(1.4f))
        }
        otherCard(Modifier.fillMaxWidth())
    }
}

/** Shared scale role summary/actions, including hub ownership on a remote. */
@Composable
internal fun ScaleRoleRow(
    ui: MainUiState,
    role: coffee.crema.core.ScaleRole,
    onConnect: (String) -> Unit,
    onForget: () -> Unit,
    onRetry: () -> Unit = {},
    /** The role's one-line job, under its status (the Scales sheet). */
    job: String? = null,
    /** The chooser, inside the row while this role is pairing (the Scales sheet). */
    chooser: (@Composable () -> Unit)? = null,
) {
    val key = if (role == coffee.crema.core.ScaleRole.Cup) "scale" else "dose-scale"
    val view = ui.scaleRoleView(role)
    Column(Modifier.fillMaxWidth().padding(vertical = 10.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            Surface(shape = RoundedCornerShape(12.dp), color = MaterialTheme.colorScheme.surfaceContainerHighest, modifier = Modifier.size(44.dp)) {
                Box(contentAlignment = Alignment.Center) { PhIcon("scales", sizeDp = 22, tint = if (view.connected) CremaTheme.telemetry.success else MaterialTheme.colorScheme.onSurfaceVariant) }
            }
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Text(view.title, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                Text(view.identity, style = MaterialTheme.typography.bodyLarge)
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    Box(Modifier.size(7.dp).clip(CircleShape).background(if (view.connected) CremaTheme.telemetry.success else MaterialTheme.colorScheme.outline))
                    Text(view.status, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                job?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant) }
            }
            view.linkAction?.let { action ->
                CremaButton(onClick = { onConnect(key) }, enabled = view.linkActionEnabled,
                    label = action, variant = if (view.linkActive) CremaButtonVariant.Outlined else CremaButtonVariant.Filled)
            }
        }
        chooser?.let { Box(Modifier.padding(start = 54.dp)) { it() } }
        if (view.showRetry) CremaButton(onClick = onRetry, label = "Retry now", variant = CremaButtonVariant.Text)
        if (view.showAssignmentActions) {
            Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                CremaButton(onClick = { onConnect("choose-$key") }, enabled = view.canChooseAnother, label = "Choose another", variant = CremaButtonVariant.Outlined)
                CremaButton(onClick = onForget, enabled = view.canForget, label = "Forget", variant = CremaButtonVariant.Text, danger = true)
            }
        }
    }
}

@Composable
private fun WideDeviceCard(modifier: Modifier = Modifier, content: @Composable () -> Unit) {
    Surface(
        modifier = modifier,
        shape = RoundedCornerShape(16.dp),
        color = MaterialTheme.colorScheme.surfaceContainerHighest,
    ) {
        Box(Modifier.padding(horizontal = 14.dp)) { content() }
    }
}

/** One vertical device tile for the tablet's side-by-side Devices layout — icon +
 *  kind, name, status, then Auto-connect + a Connect/Pair/Disconnect pill (#2). */
@Composable
private fun WideDeviceTile(
    name: String,
    icon: String,
    stat: String,
    on: Boolean,
    actionLabel: String,
    actionIcon: String,
    onAction: () -> Unit,
    actionEnabled: Boolean,
    /** The device is remembered (reconnects automatically); [onForget] forgets it. */
    remembered: Boolean,
    onForget: () -> Unit,
    modifier: Modifier = Modifier,
    /** Show a "Retry now" pill (the device is reconnecting). */
    reconnecting: Boolean = false,
    onRetry: () -> Unit = {},
    /** A "Beta" or "Alpha" tag beside the name. */
    chip: String? = null,
    /** The status dot's colour, when it isn't simply green or grey by [on]. */
    dotColor: Color? = null,
    /** The action pill is the quiet (Disconnect) one rather than the copper one. */
    actionNeutral: Boolean = on,
) {
    val tel = CremaTheme.telemetry
    Surface(
        modifier = modifier,
        shape = RoundedCornerShape(16.dp),
        color = MaterialTheme.colorScheme.surfaceContainerHighest,
    ) {
        Column(Modifier.padding(10.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(9.dp)) {
                Surface(
                    shape = RoundedCornerShape(10.dp),
                    color = if (on) tel.success.copy(alpha = 0.18f).compositeOver(MaterialTheme.colorScheme.surfaceContainerHighest) else MaterialTheme.colorScheme.surfaceContainer,
                    modifier = Modifier.size(36.dp),
                ) {
                    Box(contentAlignment = Alignment.Center) {
                        PhIcon(icon, sizeDp = 19, tint = if (on) tel.success else MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                }
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        Text(name, style = MaterialTheme.typography.titleMedium, color = MaterialTheme.colorScheme.onSurface, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f, fill = false))
                        chip?.let { CremaSettingsPill(it) }
                    }
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        Box(Modifier.size(6.dp).clip(CircleShape).background(dotColor ?: if (on) tel.success else MaterialTheme.colorScheme.outline))
                        Text(
                            stat,
                            style = MaterialTheme.typography.labelMedium.copy(fontFamily = JetBrainsMono, fontFeatureSettings = "tnum"),
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            maxLines = 1, overflow = TextOverflow.Ellipsis,
                        )
                    }
                }
            }
            if (reconnecting) RetryNowPill(onRetry)
            Row(
                Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(10.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                if (remembered) {
                    CremaButton(onClick = onForget, variant = CremaButtonVariant.Text, danger = true, label = "Forget")
                }
                Surface(
                    onClick = onAction,
                    enabled = actionEnabled,
                    shape = RoundedCornerShape(999.dp),
                    color = if (actionNeutral) MaterialTheme.colorScheme.surfaceContainer else MaterialTheme.colorScheme.primary,
                    modifier = Modifier.weight(1f),
                ) {
                    Row(
                        Modifier.fillMaxWidth().padding(vertical = 8.dp),
                        horizontalArrangement = Arrangement.Center,
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        PhIcon(actionIcon, sizeDp = 15, tint = if (actionNeutral) MaterialTheme.colorScheme.onSurface else MaterialTheme.colorScheme.onPrimary)
                        Spacer(Modifier.width(6.dp))
                        Text(
                            actionLabel,
                            style = MaterialTheme.typography.labelLarge,
                            color = if (actionNeutral) MaterialTheme.colorScheme.onSurface else MaterialTheme.colorScheme.onPrimary,
                            maxLines = 1,
                        )
                    }
                }
            }
        }
    }
}

/* ── Multi-device picker (Connect through / Stop / Connect directly) now lives in the shared
 * coffee.crema.ui.components.MultiDeviceSection (issue 13 — reused by the tablet). */

@Composable
private fun DeviceRow(
    kind: String,
    name: String,
    icon: String,
    stat: String,
    on: Boolean,
    onAction: () -> Unit,
    /** Whether the Pair/Disconnect action is live. Greyed out (disabled) when the
     *  Bluetooth adapter is off — there's nothing to scan/connect against. */
    actionEnabled: Boolean = true,
    /** The device is remembered (reconnects automatically after a dropout and
     *  on launch); [onForget] forgets it. */
    remembered: Boolean = false,
    onForget: () -> Unit = {},
    /** Show a "Retry now" pill under the status (the device is reconnecting). */
    reconnecting: Boolean = false,
    onRetry: () -> Unit = {},
    /** A Beta tag beside the kind label (the grinder). */
    /** A "Beta" or "Alpha" tag beside the kind. */
    chip: String? = null,
    /** The action pill's words. */
    actionLabel: String = if (on) "Disconnect" else "Pair",
    /** The action pill is the quiet (Disconnect) one rather than the copper one. */
    actionNeutral: Boolean = on,
    /** The status dot's colour, when it isn't simply green or grey by [on]. */
    dotColor: Color? = null,
) {
    val tel = CremaTheme.telemetry
    Row(
        Modifier.fillMaxWidth().padding(vertical = 13.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Surface(
            shape = RoundedCornerShape(12.dp),
            color = if (on) tel.success.copy(alpha = 0.18f).compositeOver(MaterialTheme.colorScheme.surfaceContainerHighest)
            else MaterialTheme.colorScheme.surfaceContainerHighest,
            modifier = Modifier.size(44.dp),
        ) {
            Box(contentAlignment = Alignment.Center) {
                PhIcon(icon, sizeDp = 22, tint = if (on) tel.success else MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(1.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                Text(
                    kind.uppercase(),
                    style = MaterialTheme.typography.labelSmall.copy(fontSize = 9.sp, letterSpacing = 0.6.sp, fontWeight = FontWeight.SemiBold),
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                chip?.let { CremaSettingsPill(it) }
            }
            Text(name, style = MaterialTheme.typography.bodyLarge.copy(fontSize = 15.sp, fontWeight = FontWeight.Medium), maxLines = 1, overflow = TextOverflow.Ellipsis)
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                Box(
                    Modifier.size(7.dp).clip(CircleShape)
                        .background(dotColor ?: if (on) tel.success else MaterialTheme.colorScheme.outline),
                )
                Text(
                    stat,
                    style = TextStyle(fontFamily = JetBrainsMono, fontSize = 12.sp, fontFeatureSettings = "tnum"),
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 1, overflow = TextOverflow.Ellipsis,
                )
            }
            if (reconnecting) RetryNowPill(onRetry, Modifier.padding(top = 4.dp))
        }
        // A remembered device reconnects on its own; Forget sits BESIDE the
        // Pair pill (the old Auto-connect switch, one way to say it).
        if (remembered) {
            CremaButton(onClick = onForget, variant = CremaButtonVariant.Text, danger = true, label = "Forget")
        }
        Surface(
            onClick = onAction,
            enabled = actionEnabled,
            shape = RoundedCornerShape(999.dp),
            color = when {
                !actionEnabled -> MaterialTheme.colorScheme.surfaceContainerHighest.copy(alpha = 0.4f)
                actionNeutral -> MaterialTheme.colorScheme.surfaceContainerHighest
                else -> MaterialTheme.colorScheme.primary
            },
            modifier = Modifier.height(36.dp),
        ) {
            Box(Modifier.padding(horizontal = 15.dp), contentAlignment = Alignment.Center) {
                Text(
                    actionLabel,
                    style = MaterialTheme.typography.labelLarge.copy(fontSize = 12.5.sp, fontWeight = FontWeight.SemiBold),
                    color = when {
                        !actionEnabled -> MaterialTheme.colorScheme.onSurfaceVariant.copy(alpha = 0.5f)
                        actionNeutral -> MaterialTheme.colorScheme.onSurfaceVariant
                        else -> MaterialTheme.colorScheme.onPrimary
                    },
                )
            }
        }
    }
}

/** What the Devices grinder row needs beyond the UI state: the live dial and
 *  the grinder's link actions (the same ones its Devices → Grinder card uses). */
class GrinderDeviceHooks(
    val live: StateFlow<LiveTelemetry>,
    val onConnect: () -> Unit,
    val onReconnect: () -> Unit,
    val onDisconnect: () -> Unit,
    val onRetry: () -> Unit,
    val onForget: () -> Unit,
)

/** [GrinderDeviceHooks] wired to this view model's grinder actions. */
fun MainViewModel.grinderDeviceHooks(): GrinderDeviceHooks = GrinderDeviceHooks(
    live = live,
    onConnect = ::connectGrinder,
    onReconnect = ::reconnectGrinder,
    onDisconnect = ::disconnectGrinder,
    onRetry = ::retryGrinder,
    onForget = ::forgetGrinder,
)

/** What the grinder row and tile show and do, from the state and its live dial. */
private class GrinderDeviceView(ui: MainUiState, liveDial: String?) {
    val status = ui.connectedGrinder.status
    val name = ui.grinderDeviceName()
    val stat = grinderDeviceStatus(status, ui.grinderFollow.grind, liveDial)
    val dot = grinderDot(status)
    val action = grinderLinkAction(status, ui.connectedGrinderAddress)
    val reconnecting = status == coffee.crema.ui.GrinderLinkStatus.RECONNECTING
    val remembered = ui.rememberedGrinderAddress != null
    val actionLabel = when (action) {
        GrinderLinkAction.CONNECT -> "Connect"
        GrinderLinkAction.RECONNECT -> "Reconnect"
        GrinderLinkAction.DISCONNECT -> "Disconnect"
    }

    fun act(hooks: GrinderDeviceHooks) = when (action) {
        GrinderLinkAction.CONNECT -> hooks.onConnect()
        GrinderLinkAction.RECONNECT -> hooks.onReconnect()
        GrinderLinkAction.DISCONNECT -> hooks.onDisconnect()
    }
}

/** The grinder's dial from the live readings, recomposing only when it changes (not at 5 Hz). */
@Composable
private fun liveDial(live: StateFlow<LiveTelemetry>): String? {
    val telemetry = live.collectAsStateWithLifecycle()
    // Read only inside derivedStateOf, so this scope recomposes when the dial moves.
    val dial by remember(telemetry) { derivedStateOf { telemetry.value.grinderReading?.setting?.value } }
    return dial
}

@Composable
private fun grinderDotColor(dot: GrinderDot): Color = when (dot) {
    GrinderDot.CONNECTED -> CremaTheme.telemetry.success
    GrinderDot.CONNECTING -> warningColor()
    GrinderDot.OFF -> MaterialTheme.colorScheme.outline
}

/** The phone sheet's Grinder row (opt-in, Beta): the row Machine and Scale have. */
@Composable
private fun GrinderDeviceRow(ui: MainUiState, hooks: GrinderDeviceHooks) {
    val v = GrinderDeviceView(ui, liveDial(hooks.live))
    DeviceRow(
        kind = "Grinder",
        chip = "Beta",
        name = v.name,
        icon = "funnel",
        stat = v.stat,
        on = v.dot == GrinderDot.CONNECTED,
        dotColor = grinderDotColor(v.dot),
        actionLabel = v.actionLabel,
        actionNeutral = v.action == GrinderLinkAction.DISCONNECT,
        onAction = { v.act(hooks) },
        actionEnabled = ui.bluetoothOn,
        remembered = v.remembered,
        onForget = hooks.onForget,
        reconnecting = v.reconnecting,
        onRetry = hooks.onRetry,
    )
}

/** The tablet sheet's Grinder tile (opt-in, Beta). */
@Composable
private fun GrinderDeviceTile(ui: MainUiState, hooks: GrinderDeviceHooks, modifier: Modifier) {
    val v = GrinderDeviceView(ui, liveDial(hooks.live))
    WideDeviceTile(
        name = v.name, icon = "funnel",
        stat = v.stat, on = v.dot == GrinderDot.CONNECTED,
        actionLabel = v.actionLabel,
        actionIcon = if (v.action == GrinderLinkAction.DISCONNECT) "sign-out" else "bluetooth",
        onAction = { v.act(hooks) }, actionEnabled = ui.bluetoothOn,
        remembered = v.remembered,
        onForget = hooks.onForget,
        reconnecting = v.reconnecting,
        onRetry = hooks.onRetry,
        chip = "Beta",
        dotColor = grinderDotColor(v.dot),
        actionNeutral = v.action == GrinderLinkAction.DISCONNECT,
        modifier = modifier,
    )
}

private fun Color.compositeOver(base: Color): Color = Color(
    red = red * alpha + base.red * (1 - alpha),
    green = green * alpha + base.green * (1 - alpha),
    blue = blue * alpha + base.blue * (1 - alpha),
    alpha = 1f,
)
