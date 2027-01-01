package coffee.crema.ui.brewlog

import android.os.SystemClock
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import coffee.crema.ble.ScaleBleManager
import coffee.crema.core.MachineState
import coffee.crema.core.MachineSession
import coffee.crema.core.RunLead
import coffee.crema.core.RunPhase
import coffee.crema.core.StartPolicy
import coffee.crema.core.SteamStepView
import coffee.crema.core.StepDetail
import coffee.crema.core.StepGroup
import coffee.crema.core.StepKindName
import coffee.crema.core.StepStatus
import coffee.crema.core.StepView
import coffee.crema.core.WaterMode
import coffee.crema.core.steamAtTemperature
import coffee.crema.ui.LiveReadouts
import coffee.crema.ui.LiveTelemetry
import coffee.crema.ui.MainUiState
import coffee.crema.ui.MainViewModel
import coffee.crema.ui.StepCue
import coffee.crema.ui.SteamStepFacts
import coffee.crema.ui.components.AlphaPill
import coffee.crema.ui.components.CalibrateLink
import coffee.crema.ui.components.CremaCard
import coffee.crema.ui.components.Eyebrow
import coffee.crema.ui.components.PhIcon
import coffee.crema.ui.components.changedForCup
import coffee.crema.ui.components.warningColor
import coffee.crema.ui.convertPressure
import coffee.crema.ui.cupShot
import coffee.crema.ui.doseTyped
import coffee.crema.ui.doseReadingG
import coffee.crema.ui.doseScaleUp
import coffee.crema.ui.flowRunning
import coffee.crema.ui.formatTempCompact
import coffee.crema.ui.milkText
import coffee.crema.ui.probePlan
import coffee.crema.ui.probeRun
import coffee.crema.ui.recipes.stepIcon
import coffee.crema.ui.rememberModeTargets
import coffee.crema.ui.runStartPolicy
import coffee.crema.ui.screens.CanvasShotChart
import coffee.crema.ui.screens.EnlargeableChart
import coffee.crema.ui.steamRun
import coffee.crema.ui.steamSeconds
import coffee.crema.ui.steamStepCard
import coffee.crema.ui.theme.CremaTheme
import coffee.crema.ui.theme.JetBrainsMono
import coffee.crema.ui.waterCountingDown
import coffee.crema.ui.waterRunning
import coffee.crema.ui.waterStartsAfterShot
import kotlinx.coroutines.delay

/* The cards of a recipe on Brew: what leads now, the steps, and the shot it pulled. */

// ── The lead card ──

/**
 * The lead card for the run now, or null with nothing to lead. On a remote,
 * [hub] is whose run it is: it has no Resume, and no Start for the group head.
 */
@Composable
internal fun rememberLead(ui: MainUiState, live: LiveTelemetry, now: Long, canTap: Boolean, hub: String? = null): LeadCard? {
    val card = runLead(ui, live, now, canTap, canStart = hub == null) ?: return null
    return if (ui.recipeRun.view?.phase == RunPhase.Paused && !ui.flowRunning()) pausedLead(card, hub) else card
}

/** The steam or hot water running now, on [step] or on none; null while neither does. */
@Composable
internal fun flowLead(ui: MainUiState, live: LiveTelemetry, step: StepView? = null): LeadCard? = when (ui.machineStateName) {
    MachineState.Steam -> {
        val steam = ui.steamRun() ?: coffee.crema.core.SteamRunView(stopsAtS = null, milkG = null, appStop = false, canStopSooner = false, puffing = false)
        val jug = step?.let { s -> ui.steamMilk.view?.step?.takeIf { it.stepId == s.id }?.containerId ?: (s.detail as? StepDetail.Steam)?.content?.vesselId }
        steamRunLead(steam, live.modeElapsedMs, ui.probeRun(), ui.weightUnit, ui.jugName(jug))
    }
    MachineState.HotWater -> {
        val tempC = (step?.detail as? StepDetail.Water)?.content?.tempC ?: rememberModeTargets(ui).hotWaterTempC
        ui.waterRunning(live)?.let { waterRunLead(it, formatTempCompact(tempC, ui.tempUnit)) }
    }
    else -> null
}

/** The lead's facts from [ui] and [live], as [LeadCard]. */
@Composable
private fun runLead(ui: MainUiState, live: LiveTelemetry, now: Long, canTap: Boolean, canStart: Boolean): LeadCard? {
    val run = ui.recipeRun
    val view = run.view ?: return null
    val step = run.current ?: return null
    val policy = ui.runStartPolicy()
    val targets = rememberModeTargets(ui)
    val state = ui.machineStateName
    val lead = leadOf(view, state)
    // What the DE1 does leads, on its step or not.
    if (lead == RunLead.Steam && state == MachineState.Steam || lead == RunLead.Water && state == MachineState.HotWater) {
        flowLead(ui, live, step)?.let { return it }
    }
    if (lead == RunLead.Shot && (state == MachineState.Espresso || step.kind != StepKindName.Shot)) return shotRunLead(live.shotElapsedMs)
    val groupHead = policy == StartPolicy.GroupHeadOnly
    // A group head's start waits for the press, so its card still says which.
    view.starting?.takeIf { !groupHead || step.group != StepGroup.Machine }?.let { return startingLead(it) }
    if (step.group == StepGroup.Machine && step.status == StepStatus.Unconfirmed) return lostLead(step)
    return when (step.kind) {
        StepKindName.Shot -> shotWaitLead(step, policy, asked = view.starting == MachineSession.Shot, canStart = canStart)
        StepKindName.Water -> waterWaitLead(step, policy, ui.weightUnit, ui.tempUnit, asked = view.starting == MachineSession.Water, canStart = canStart, startsAfterShot = remember(ui.de1MachineInfo) { ui.waterStartsAfterShot() })
        StepKindName.Steam -> {
            val detail = (step.detail as? StepDetail.Steam)?.content
            val milk = ui.steamMilk.view?.step?.takeIf { it.stepId == step.id }
            val asked = view.starting == MachineSession.Steam
            if (detail == null || milk == null) return steamStartLead(step, groupHead, asked, canStart)
            val card = steamStepCard(
                milk, detail,
                SteamStepFacts(
                    jug = ui.jugName(milk.containerId ?: detail.vesselId),
                    scale = ui.scaleState == ScaleBleManager.State.READY || ui.doseScaleUp,
                    fromMilk = ui.steamFromMilk,
                    heater = live.steamTemp?.takeIf { !steamAtTemperature(it, targets.steamTempC) }?.let { it to targets.steamTempC },
                    flowMlS = ui.steamMilk.view?.flowMlS,
                    unit = ui.weightUnit,
                    tempUnit = ui.tempUnit,
                ),
            )
            steamWaitLead(card, milk, detail, ui.steamMilk.view?.milkG, ui.probePlan(), groupHead, ui.weightUnit, asked, canStart)
        }
        else -> {
            val onDose = view.weighsOn == coffee.crema.core.DeviceRole.DoseScale
            // A dropped or quiet scale's last reading isn't the weight now, nor is its flow.
            val g = if (onDose) ui.doseReadingG(live).takeIf { ui.doseScaleUp } else live.scaleWeightG.takeIf { ui.scaleState == ScaleBleManager.State.READY }
            val flow = (if (onDose) live.doseScaleFlowGPerS else live.scaleFlowGPerS).takeIf { g != null }
            handLead(view, step, lead ?: RunLead.Instruction, now, HandFacts(g, flow, onDose, ui.weightUnit, scaleUp = if (onDose) ui.doseScaleUp else ui.scaleState == ScaleBleManager.State.READY, canTap = canTap))
        }
    }
}

/**
 * What to do now, how far along it is and what makes it move on. [words] are
 * the step's own, [under] the notes that go with it; [total], the drink's clock, stays small.
 * Only the instruction and the lines that say a state are read out as they
 * change: never a number that ticks.
 */
@Composable
internal fun LeadCardBox(
    card: LeadCard?,
    flash: Boolean,
    total: String?,
    dimmed: Boolean,
    onCalibrate: (() -> Unit)?,
    modifier: Modifier = Modifier,
    words: @Composable ColumnScope.(LeadCard?) -> Unit = {},
    under: @Composable ColumnScope.() -> Unit = {},
) {
    val copper = MaterialTheme.colorScheme.primary
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant
    val polite = Modifier.semantics { liveRegion = LiveRegionMode.Polite }
    CremaCard(modifier.testTag("recipe-lead"), border = BorderStroke(1.dp, copper).takeIf { flash }) {
        Column(
            Modifier.fillMaxWidth()
                .then(if (flash) Modifier.testTag("recipe-step-flash").background(copper.copy(alpha = 0.10f)) else Modifier)
                .padding(horizontal = 16.dp, vertical = 12.dp),
            verticalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            if (card != null) {
                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Eyebrow(card.eyebrow, Modifier.weight(1f).testTag("recipe-lead-eyebrow"), color = if (card.bar?.measure == LeadMeasure.Water) CremaTheme.telemetry.modeWater else copper)
                    card.meta?.let { Text(it, style = MONO_SMALL, color = quiet, maxLines = 1) }
                }
                card.title?.let {
                    Text(
                        it,
                        (if (card.stopNow) Modifier.semantics { liveRegion = LiveRegionMode.Assertive } else polite).testTag("recipe-lead-title"),
                        style = MaterialTheme.typography.titleMedium.copy(fontWeight = if (card.stopNow) FontWeight.SemiBold else FontWeight.Medium),
                        color = if (card.stopNow) warningColor() else MaterialTheme.colorScheme.onSurface,
                    )
                }
                card.figure?.let { Figure(it, dimmed) }
                card.bar?.let { ProgressTrack(it.fraction, it.measure.color, Modifier.padding(vertical = 3.dp)) }
            }
            words(card)
            card?.lines?.forEach { LeadLineText(it, onCalibrate) }
            under()
            total?.let { Text("This drink so far: $it", style = MaterialTheme.typography.bodySmall, color = quiet, modifier = Modifier.testTag("recipe-lead-total")) }
        }
    }
}

internal val MONO_SMALL = TextStyle(fontFamily = JetBrainsMono, fontSize = 13.sp, fontWeight = FontWeight.Medium, fontFeatureSettings = "tnum")

private val LeadMeasure.color: Color
    @Composable get() = when (this) {
        LeadMeasure.Weight -> CremaTheme.telemetry.weight
        LeadMeasure.Water -> CremaTheme.telemetry.modeWater
        LeadMeasure.Steam -> CremaTheme.telemetry.modeSteam
        LeadMeasure.Time -> MaterialTheme.colorScheme.primary
    }

/** "62 g of 109 g": one text, so its parts share a line's baseline and the target wraps under the number when it must. */
@Composable
internal fun Figure(f: LeadFigure, dimmed: Boolean = false, tag: String = "recipe-lead-figure") {
    val quiet = SpanStyle(color = MaterialTheme.colorScheme.onSurfaceVariant)
    val body = MaterialTheme.typography.bodyMedium
    val small = quiet.merge(SpanStyle(fontFamily = body.fontFamily, fontSize = 14.sp, fontWeight = FontWeight.Normal))
    val unit = quiet.merge(SpanStyle(fontFamily = body.fontFamily, fontSize = 16.sp, fontWeight = FontWeight.Normal))
    Text(
        buildAnnotatedString {
            if (f.about) withStyle(small) { append("about ") }
            append(f.number)
            if (f.unit.isNotEmpty()) withStyle(unit) { append("\u00a0${f.unit}") }
            f.of?.let { withStyle(small) { append("  $it") } }
        },
        Modifier.testTag(tag),
        style = TextStyle(fontFamily = JetBrainsMono, fontWeight = FontWeight.Medium, fontSize = 40.sp, lineHeight = 44.sp, fontFeatureSettings = "tnum"),
        color = MaterialTheme.colorScheme.onSurface.copy(alpha = if (dimmed) 0.45f else 1f),
    )
}

@Composable
private fun LeadLineText(line: LeadLine, onCalibrate: (() -> Unit)?) {
    val color = when (line.tone) {
        LeadLine.Tone.Quiet -> MaterialTheme.colorScheme.onSurfaceVariant
        LeadLine.Tone.Plain -> MaterialTheme.colorScheme.onSurface
        LeadLine.Tone.Warn -> warningColor()
    }
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        Text(
            line.text,
            Modifier.weight(1f, fill = false).then(if (line.spoken) Modifier.semantics { liveRegion = LiveRegionMode.Polite } else Modifier),
            style = MaterialTheme.typography.bodySmall, color = color,
        )
        if (line.calibrate && onCalibrate != null) CalibrateLink(color, onCalibrate)
        if (line.alpha) AlphaPill()
    }
}

/** How long the lead card flashes after a cue, as v0.13.0's guided brew. */
internal const val CUE_FLASH_MS = 900L

/** Whether [cue] shows now: from the cue, for [CUE_FLASH_MS]. Not on a page opened later. */
@Composable
internal fun cueFlashes(cue: StepCue?): Boolean {
    fun left() = cue?.let { it.atMs + CUE_FLASH_MS - SystemClock.elapsedRealtime() } ?: 0L
    var on by remember(cue) { mutableStateOf(left() > 0) }
    LaunchedEffect(cue) {
        delay(left().coerceAtLeast(0L))
        on = false
    }
    return on
}

// ── The steps ──

private fun statusLabel(s: StepStatus): String? = when (s) {
    StepStatus.Skipped -> "Skipped"
    StepStatus.Redone -> "Redone"
    StepStatus.Unconfirmed -> "Not confirmed"
    StepStatus.NotRun -> "Not run"
    else -> null
}

/** What a step's row needs beside the step. */
internal data class StepRowFacts(val unit: String, val tempUnit: String, /** "Oat · Small jug". */ val milk: String? = null, /** "Now", "Next" or "Follows". */ val tag: String? = null, val current: Boolean = false, /** A Steam step's milk or time for this cup: "201 g". */ val steam: String? = null, /** The amount isn't the recipe's, for this cup (#1494). */ val changed: Boolean = false)

/** The row's facts for [s]: [current] is the run's, [follows] the water that comes by itself after the shot. */
internal fun MainUiState.stepRow(s: StepView, current: String?, follows: String?): StepRowFacts {
    val isNow = s.id == current
    // A machine step that waits for its start hasn't begun: it is next.
    val waits = isNow && s.group == StepGroup.Machine && !flowRunning() && !shotStarting && recipeRun.view?.starting == null && !waterCountingDown(recipeRun.view)
    val tag = statusLabel(s.status) ?: if (isNow) (if (waits) "Next" else "Now") else "Follows".takeIf { s.id == follows }
    return StepRowFacts(weightUnit, tempUnit, stepMilk(s), tag, isNow, steamAmount(s), changedForCup(s))
}

/** Whether this cup has another amount for [s] than the recipe: the core's word for its shot, the water that follows that, or a Steam step set. */
private fun MainUiState.changedForCup(s: StepView): Boolean = when (val d = s.detail) {
    is StepDetail.Shot -> cupShot()?.view?.let { it.stepId == s.id && (it.doseTyped || it.yieldChanged) } == true
    is StepDetail.Water -> d.content.mode == WaterMode.TimesShot && cupShot()?.view?.yieldChanged == true
    is StepDetail.Steam -> steamFor(s)?.let { (it.setMilkG != null || it.setS != null) } == true
    else -> false
}

/** Steam step [s] in this cup: the run's next, or the picked recipe's before Start. */
private fun MainUiState.steamFor(s: StepView): SteamStepView? =
    (steamMilk.view?.step ?: recipeRun.steam?.step)?.takeIf { it.stepId == s.id }

/** This cup's own milk or time for a Steam step [s]: what was weighed for it, else what was set; null for the recipe's. */
private fun MainUiState.steamAmount(s: StepView): String? {
    val cup = steamFor(s) ?: return null
    cup.setS?.let { return steamSeconds(it) }
    return (cup.milkG ?: cup.setMilkG)?.takeIf { cup.setMilkG != null || (s.detail as? StepDetail.Steam)?.content?.milkG != null }?.let { milkText(it, weightUnit) }
}

/**
 * One step: its icon, or a check once it is done; its name over its profile,
 * milk or temperature; its amount, or once it ran only what was recorded.
 * [compact] is a phone's line beside the shot: one line, no second. With
 * [edit] the whole row opens the step's sheet, and says so by its mark.
 */
@Composable
internal fun StepRow(s: StepView, f: StepRowFacts, modifier: Modifier = Modifier, compact: Boolean = false, edit: RowEdit? = null) {
    val primary = MaterialTheme.colorScheme.primary
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant
    val done = s.status == StepStatus.Done || s.status == StepStatus.Redone
    val over = done || s.status == StepStatus.Skipped || s.status == StepStatus.NotRun
    val record = if (over) s.record(f.unit) else null
    val amount = if (over) record?.amount else f.steam ?: s.amount(f.unit)
    val under = if (over) record?.under else s.under(f.milk, f.tempUnit)?.replace(" °", "\u00a0°")
    BoxWithConstraints(Modifier.fillMaxWidth()) {
    // "0.69 oz → 1.27 oz" is two lines in a tablet's column, which leaves the step its name.
    val narrow = !compact && maxWidth < 300.dp
    Row(
        Modifier
            .fillMaxWidth()
            .background(if (f.current) primary.copy(alpha = 0.14f) else Color.Transparent)
            .then(if (edit == null) Modifier else Modifier.heightIn(min = 48.dp).clickable(onClickLabel = edit.label, role = Role.Button, onClick = edit.onOpen))
            .then(if (f.current) Modifier.testTag("recipe-run-step-current") else Modifier)
            .then(modifier)
            .padding(horizontal = 16.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        if (done) PhIcon("check", sizeDp = 16, tint = CremaTheme.telemetry.success, contentDescription = "Done")
        else PhIcon(stepIcon(s.kind), sizeDp = 16, tint = if (f.current) primary else quiet, contentDescription = null)
        Column(Modifier.weight(1f)) {
            Text(
                stepTitle(s),
                style = if (compact) MaterialTheme.typography.bodyMedium.copy(fontSize = 13.sp, lineHeight = 18.sp, fontWeight = FontWeight.SemiBold)
                else MaterialTheme.typography.bodyMedium.copy(fontWeight = FontWeight.SemiBold),
                maxLines = if (compact) 1 else 2, overflow = TextOverflow.Ellipsis,
            )
            if (!compact) listOfNotNull(under, s.note).forEach {
                Text(it, style = MaterialTheme.typography.bodySmall, color = quiet, maxLines = 2, overflow = TextOverflow.Ellipsis)
            }
        }
        f.tag?.let { StepTag(it, if (f.current) primary else quiet) }
        amount?.let {
            Text(
                it, Modifier.widthIn(max = if (narrow) 112.dp else 160.dp),
                style = MONO_SMALL.copy(fontSize = if (compact) 13.sp else 14.sp).changedForCup(f.changed && !over),
                color = if (over) quiet else if (f.changed) primary else MaterialTheme.colorScheme.onSurface,
                textAlign = TextAlign.End, maxLines = if (narrow) 2 else 1, overflow = TextOverflow.Ellipsis,
            )
        }
        if (edit != null) PhIcon("caret-right", sizeDp = 14, tint = quiet, contentDescription = null)
    }
    }
}

@Composable
private fun StepTag(text: String, color: Color) =
    Text(text.uppercase(), style = MaterialTheme.typography.labelSmall.copy(fontSize = 9.5.sp, letterSpacing = 0.6.sp), color = color, maxLines = 1)

// ── This shot ──

/** The shot this run pulled: what was recorded of it, over its curve. */
@Composable
internal fun ThisShotCard(vm: MainViewModel, ui: MainUiState, steps: List<StepView>, modifier: Modifier = Modifier, /** Fills the height it is given, not the phone's 96 dp. */ fill: Boolean = false) {
    // The curve is one shot's: another step's figures aren't its.
    val shot = steps.lastOrNull { it.kind == StepKindName.Shot && it.result != null && ui.recipeRun.shotStepId.let { id -> id == null || id == it.id } }
    CremaCard(modifier.fillMaxWidth().testTag("recipe-curve")) {
        Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 12.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            LiveReadouts(vm.live) { live ->
                val peak = remember(live.shotTelemetry) { live.shotTelemetry.maxOfOrNull { it.pressure } }
                // Once the run is over, the session's last shot is its own.
                val last = ui.lastShot.takeIf { !ui.recipeRun.live }
                val stats = listOfNotNull(
                    (shot?.result?.weightG ?: last?.yieldG)?.let { gramsText(it, ui.weightUnit) },
                    (shot?.result?.seconds ?: last?.let { it.durationMs / 1000f })?.let { coffee.crema.ui.steamSeconds(it) },
                    peak?.let { convertPressure(it, ui.pressureUnit) }?.let { "${it.value} ${it.unit}" },
                )
                @OptIn(ExperimentalLayoutApi::class)
                FlowRow(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, itemVerticalAlignment = Alignment.CenterVertically) {
                    Eyebrow("This shot")
                    Text(stats.joinToString(" · "), style = MONO_SMALL, color = MaterialTheme.colorScheme.onSurface)
                }
            }
            // The shot it was drawn over stays behind it, as it does on the espresso page.
            val label: @Composable () -> Unit = { coffee.crema.ui.components.BehindLabel(vm, ui, wide = fill) }
            label()
            Box(
                Modifier.fillMaxWidth().then(if (fill) Modifier.weight(1f) else Modifier.height(96.dp)).clip(MaterialTheme.shapes.medium)
                    .background(MaterialTheme.colorScheme.surfaceContainerLowest),
            ) {
                EnlargeableChart(Modifier.fillMaxSize().testTag("recipe-curve-plot"), enlargedHead = label) { m ->
                    val behind by vm.behindShot.collectAsStateWithLifecycle()
                    LiveReadouts(vm.live) { live ->
                        CanvasShotChart(
                            samples = live.shotTelemetry,
                            enabledChannels = ui.chartChannels,
                            live = false,
                            behind = behind,
                            modifier = m.padding(start = 2.dp, end = 8.dp, top = 8.dp, bottom = 2.dp),
                            buttonStopAtMs = live.buttonStopAtMs,
                            smoothPressure = ui.smoothPressure != false,
                        )
                    }
                }
            }
        }
    }
}

/** Something the lead card says beside its figure. */
@Composable
internal fun Note(text: String, modifier: Modifier = Modifier) {
    Text(text, modifier, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
}
