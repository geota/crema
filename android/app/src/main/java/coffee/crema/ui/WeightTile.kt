package coffee.crema.ui

import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.onLongClick
import androidx.compose.ui.semantics.semantics
import coffee.crema.core.DeviceRole
import coffee.crema.core.MachineState
import coffee.crema.core.RecipeRunView
import coffee.crema.core.ScaleRole
import coffee.crema.core.StepDetail
import coffee.crema.core.StepDetailSteamInner
import coffee.crema.core.StepGroup
import coffee.crema.core.VesselReadout
import coffee.crema.core.WeightTileAct
import coffee.crema.core.WeightTileInput
import coffee.crema.core.WeightTileRecipe
import coffee.crema.core.WeightTileTap
import coffee.crema.core.weightTileTapJson
import coffee.crema.ui.components.VesselSheet
import coffee.crema.ui.components.VesselSheetState
import coffee.crema.ui.components.onVesselChip
import coffee.crema.ui.components.scaleUp

/*
 * Brew's weight tile, for a profile and a recipe alike (web's
 * `brew/weight-tile.ts`): one place for its scale, label, value, note and tap.
 * The phone's tiles and the tablet's cards only draw it.
 */

/** The run Brew follows: this device's, or on a remote the hub's. Null with none running or paused. */
private fun MainUiState.liveRun(): RecipeRunView? = recipeRun.view?.takeIf(::runLive) ?: hubLiveRun()

/** A recipe run is running or paused, here or on this remote's hub. */
internal val MainUiState.runIsLive: Boolean get() = liveRun() != null

/** The run weighs on the dose scale (#877). */
internal val RecipeRunView?.onDose: Boolean get() = this?.weighsOn == DeviceRole.DoseScale

/** The current step, when it is a live run's Steam step. */
internal val RecipeRunUi.steamStep: StepDetailSteamInner? get() = (current?.detail as? StepDetail.Steam)?.content?.takeIf { live }

/** What the core's tap rule reads for [role]'s scale. */
internal fun MainUiState.weightTileInput(role: ScaleRole): WeightTileInput {
    val run = liveRun()
    // Armed too: a shot asked for begins the run.
    val asked = run ?: recipeRun.view ?: hubRunShown()
    return WeightTileInput(
        scale = role,
        connected = scaleUp(role),
        shot = machineStateName == MachineState.Espresso,
        hotWater = machineStateName == MachineState.HotWater,
        recipe = when {
            run != null -> WeightTileRecipe.Live
            runnerRecipe() != null || hubRunShown() != null -> WeightTileRecipe.Before
            else -> WeightTileRecipe.Profile
        },
        weighsOn = run?.weighsOn ?: DeviceRole.CupScale,
        starting = asked?.starting,
        waterCounting = waterCountingDown(run),
        handStep = run?.steps?.firstOrNull { it.id == run.current }?.group == StepGroup.Hand,
    )
}

/** What a tap on [role]'s weight does now: the core's rule (`weight_tile_tap`). */
internal fun weightTileTap(input: WeightTileInput): WeightTileTap = coreJson.decodeFromString(
    WeightTileTap.serializer(),
    weightTileTapJson(coreJson.encodeToString(WeightTileInput.serializer(), input)),
)

/** What Brew's weight tile shows. */
internal data class WeightTile(
    /** The scale it shows. */
    val role: ScaleRole,
    /** "Weight", "Dose" or "Cup"; the phone calls a plain scale "Scale". */
    val label: String,
    val phoneLabel: String,
    val value: String,
    val unit: String,
    /** The phone's value with its unit, or "—". */
    val phoneValue: String,
    /** The phone tile's glyph is green. */
    val ok: Boolean,
    /** The scale's flow beside it, or null for none. */
    val flow: String?,
    /** What it says under the number, before the vessel's line. */
    val note: String?,
    val phoneNote: String?,
    /** What's on the scale: the chip. */
    val vessel: VesselReadout?,
    /** [vessel] for the line in [note]'s place, without a tap it doesn't take; null for [note] alone. */
    val line: VesselReadout?,
    /** What [line] says first. */
    val lead: String?,
    /** The dose held steady: "weighed". */
    val weighed: Boolean,
    /** Not a live value: greyed. */
    val dimmed: Boolean,
    val tap: WeightTileTap,
    /** Its container can be picked and its contents opened: not in a live recipe. */
    val picks: Boolean,
) {
    val tappable: Boolean get() = tap.act != WeightTileAct.Nothing
}

private fun VesselReadout.held(): Boolean = muted && unit.endsWith("held")

/**
 * The weight tile now. [yieldG] is the shot's yield for the weighed dose's
 * ratio, [targetG] what the cup fills to, where the page shows one.
 */
@Composable
internal fun rememberWeightTile(ui: MainUiState, live: LiveTelemetry, yieldG: Float?, targetG: Float? = null): WeightTile {
    val cup = rememberVessel(ui, live, ScaleRole.Cup)
    val dose = rememberVessel(ui, live, ScaleRole.Dose)
    val chip = weightChip(ui.weightChipInput(live, yieldG, noTare = dose?.doseLine != null))
    val run = ui.recipeRun.takeIf { it.live }
    // A live run's own scale; its shot has the cup's tile, as a profile's.
    val runs = run != null && !ui.shotInProgress && ui.machineStateName != MachineState.Espresso
    val steam = run?.steamStep
    val onDose = when {
        !runs -> chip.scale == ChipScale.DOSE
        steam == null -> run?.view.onDose
        else -> ui.milkOnDose(live, cup)
    }
    val role = if (onDose) ScaleRole.Dose else ScaleRole.Cup
    val input = ui.weightTileInput(role)
    val tap = remember(input) { weightTileTap(input) }
    // Words without "tap to tare" or "long-press to pick", where the tile takes neither.
    val quiet = rememberVessel(ui, live, role, readOnly = true)
    val vessel = if (onDose) dose else cup
    val words = if (tap.act == WeightTileAct.Tare && !ui.runIsLive) vessel else quiet ?: vessel?.takeIf { it.held() }
    val base = WeightTile(
        role = role, label = chip.label, phoneLabel = if (chip.label == "Weight") "Scale" else chip.label,
        value = "", unit = "", phoneValue = "", ok = false, flow = null,
        note = chip.sub, phoneNote = chip.phoneSub, vessel = if (ui.runIsLive) quiet else vessel, line = null, lead = chip.sub,
        weighed = chip.weighed, dimmed = false, tap = tap, picks = !ui.runIsLive,
    )
    val up = input.connected
    if (runs) {
        // The jug on it: the milk alone. Else what the run itself weighs, container and all.
        val jug = if (steam == null) null else if (onDose) dose else ui.tileVessel(cup)
        val weight = when {
            jug != null -> Measurement(jug.number, jug.unit)
            onDose -> convertWeight(ui.doseReadingG(live)?.takeIf { up }?.coerceAtLeast(0f), ui.weightUnit)
            else -> (if (up) live else live.copy(scaleWeightG = null)).weightReadout(ui.weightUnit)
        }
        val step = ui.steamMilk.view?.step?.takeIf { it.stepId == run?.view?.current }
        val target = (run?.current?.target?.g ?: steam?.let { stepMilkG(step, it) } ?: targetG)?.let { "target ${formatWeight(it, ui.weightUnit)}" }
        // A quiet scale's last flow isn't its flow now.
        val reads = if (onDose) ui.doseReadingG(live) != null else live.scaleWeightG != null
        val held = jug?.held() == true
        return base.copy(
            label = if (onDose) "Dose" else "Weight", phoneLabel = if (onDose) "Dose" else "Scale",
            value = weight.value, unit = weight.unit,
            phoneValue = if (up) weight.value + convertWeight(0f, ui.weightUnit).unit else "—", ok = up,
            flow = (if (onDose) live.doseScaleFlowGPerS else live.scaleFlowGPerS)?.takeIf { up && reads }?.let { fmt("%.1f", it) } ?: "—",
            note = if (held) jug?.line else target, phoneNote = null,
            line = words?.takeIf { jug != null && !held }, lead = target,
            weighed = false, dimmed = held,
        )
    }
    if (onDose) {
        // A step's own measure, else the dose as ever; its note already says "no tare needed".
        val step = dose?.takeIf { it.progress != null }
        val m = convertWeight(chip.valueG?.coerceAtLeast(0f), ui.weightUnit)
        val phone = convertWeight(chip.valueG?.coerceAtLeast(0f) ?: 0f, ui.weightUnit)
        return base.copy(
            value = step?.number ?: m.value, unit = step?.unit ?: m.unit,
            phoneValue = (step?.number ?: phone.value) + phone.unit, ok = chip.weighed,
            line = words?.takeIf { it.progress != null || it.warns || it.muted },
        )
    }
    val tile = ui.tileVessel(cup)
    val weight = live.weightReadout(ui.weightUnit)
    // A cup lifted after its shot reads far under zero: the phone shows the shot's yield then.
    val rest = (live.scaleWeightG ?: 0f).let { if (it < 0f) ui.lastShot?.yieldG ?: 0f else it }
    val phone = convertWeight(rest, ui.weightUnit)
    val target = targetG?.let { "target ${formatWeight(it, ui.weightUnit)}" }
    return base.copy(
        value = tile?.number ?: weight.value, unit = tile?.unit ?: weight.unit,
        phoneValue = if (up) (tile?.number ?: phone.value) + phone.unit else "—", ok = up,
        flow = live.scaleFlowGPerS?.let { fmt("%.1f", it) } ?: "—",
        note = chip.sub ?: target, line = words,
        lead = chip.sub ?: target?.takeIf { ui.machineStateName == MachineState.Espresso },
        dimmed = tile?.held() == true,
    )
}

/** What the weight tile's gestures do; which of them it has is the tile's. */
internal class WeightTileActions(
    private val onTap: (ScaleRole) -> Unit,
    private val onChip: (ScaleRole, VesselReadout) -> Unit,
    private val onPick: (ScaleRole) -> Unit,
    private val onLedger: (ScaleRole) -> Unit,
) {
    fun tap(t: WeightTile): (() -> Unit)? = { onTap(t.role) }.takeIf { t.tappable }

    /** The container picker, by a long press. */
    fun hold(ui: MainUiState, t: WeightTile): (() -> Unit)? = { onPick(t.role) }.takeIf { t.picks && ui.picksVessels && ui.scaleUp(t.role) }

    fun chip(ui: MainUiState, t: WeightTile, on: VesselReadout): (() -> Unit)? = { onChip(t.role, on) }.takeIf { t.picks && ui.picksVessels }

    /** What's in the vessel. Not over a shot. */
    fun ledger(ui: MainUiState, t: WeightTile): (() -> Unit)? =
        { onLedger(t.role) }.takeIf { t.picks && ui.machineStateName != MachineState.Espresso }
}

/** The weight tile's gestures on Brew, and [sheet], what they open. */
internal fun weightTileActions(vm: MainViewModel, ui: MainUiState, sheet: VesselSheetState) = WeightTileActions(
    onTap = vm::tapWeight,
    onChip = { role, vessel -> onVesselChip(vm, ui, role, vessel) { sheet.open(VesselSheet.Kind.PICKER, role) } },
    onPick = { role -> sheet.open(VesselSheet.Kind.PICKER, role) },
    onLedger = { role -> sheet.open(VesselSheet.Kind.LEDGER, role) },
)

/** A tile's tap and long press. A long press alone doesn't make it a button. */
@Composable
internal fun Modifier.weightGestures(onTap: (() -> Unit)?, onHold: (() -> Unit)?): Modifier = when {
    onTap != null -> combinedClickable(
        onLongClickLabel = if (onHold != null) PICK_LABEL else null,
        onLongClick = onHold,
        onClick = onTap,
    )
    onHold != null -> {
        // A reading recomposes the tile: the press under way goes on.
        val hold by rememberUpdatedState(onHold)
        pointerInput(Unit) { detectTapGestures(onLongPress = { hold() }) }
            .semantics { onLongClick(PICK_LABEL) { hold(); true } }
    }
    else -> this
}

private const val PICK_LABEL = "Which container?"
