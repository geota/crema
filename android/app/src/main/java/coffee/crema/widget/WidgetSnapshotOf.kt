package coffee.crema.widget

import coffee.crema.ble.De1BleManager
import coffee.crema.ble.ScaleBleManager
import coffee.crema.core.MachineState
import coffee.crema.core.MmrRegister
import coffee.crema.core.RecipeRunView
import coffee.crema.core.RunPhase
import coffee.crema.core.SubState
import coffee.crema.core.WidgetPower
import coffee.crema.core.WidgetPowerStatus
import coffee.crema.core.WidgetRecipe
import coffee.crema.core.WidgetRun
import coffee.crema.core.WidgetShot
import coffee.crema.core.WidgetSnapshot
import coffee.crema.core.WidgetStep
import coffee.crema.core.WidgetUnits
import coffee.crema.core.typicalWarmupS
import coffee.crema.headless.Asking
import coffee.crema.history.ShotRow
import coffee.crema.ui.LiveTelemetry
import coffee.crema.ui.MainUiState
import coffee.crema.ui.activeProfile
import coffee.crema.ui.activeStep
import coffee.crema.ui.brewGrindView
import coffee.crema.ui.effectiveBrew
import coffee.crema.ui.grindBag
import coffee.crema.ui.hubLinkDown
import coffee.crema.ui.hubRunShown
import coffee.crema.ui.modeTargets
import coffee.crema.ui.timeToReadyAtWallMs

/** What the state on screen doesn't hold. */
class WidgetFacts(
    val nowMs: Long,
    /** `elapsedRealtime`, the clock of [MainUiState.modeStartedAtMs]. */
    val elapsedMs: Long,
    val firmwareUpdate: Boolean,
    /** A DE1 is paired, and this device drives it. */
    val canPower: Boolean,
    /** The headless window's Wake or Sleep on its way. */
    val asking: Asking?,
    /** The core's learned warm-ups; read only while the DE1 sleeps. */
    val warmupModel: () -> String,
    val shot: (String) -> ShotRow?,
)

/** The widget's snapshot of [ui], the state the screens show, so on a remote the hub's. */
fun widgetSnapshotOf(ui: MainUiState, live: LiveTelemetry, f: WidgetFacts): WidgetSnapshot {
    val connected = ui.bleState == De1BleManager.State.READY
    val state = ui.machineStateName.takeIf { connected }
    val bag = ui.grindBag()
    val brew = ui.effectiveBrew()
    return WidgetSnapshot(
        capturedAtMs = f.nowMs,
        connected = connected,
        state = state,
        substate = ui.machineSubstate?.takeIf { connected }?.let { name -> SubState.entries.firstOrNull { it.string == name } },
        machineError = ui.machineError.takeIf { connected },
        firmwareUpdate = f.firmwareUpdate,
        canPower = f.canPower,
        power = f.asking?.let {
            WidgetPower(if (it.sleep) WidgetPowerStatus.Sleeping else WidgetPowerStatus.Waking, it.atWallMs, "")
        },
        groupC = live.headTemp.takeIf { connected },
        steamC = live.steamTemp.takeIf { connected },
        tankMl = live.waterLevelMm?.takeIf { connected }?.let { coffee.crema.core.waterTankMl(it).toFloat() },
        timeToReady = ui.timeToReady.takeIf { connected },
        readyAtMs = ui.timeToReadyAtWallMs.takeIf { connected },
        warmupS = if (state == MachineState.Sleep) warmupOf(ui, live, f) else null,
        profile = ui.activeProfile()?.name,
        bean = bag?.name,
        beanDays = bag?.let { coffee.crema.core.daysOffRoast(it.roastedOn, it.frozenOn, it.defrostedOn, f.nowMs) }?.toInt(),
        grind = ui.brewGrindView().value,
        doseG = brew.dose.toFloat(),
        yieldG = brew.yieldOut.toFloat(),
        run = state?.let { runOf(it, ui, live, f) },
        recipe = (if (ui.mirror != null) ui.hubRunShown()?.takeUnless { ui.hubLinkDown() } else ui.recipeRun.view)?.takeIf { connected }?.let(::recipeOf),
        lastShot = ui.lastShot?.let { shot ->
            val id = shot.id ?: return@let null
            val row = f.shot(id)
            WidgetShot(
                id = id, endedAtMs = shot.completedAtMs, durationS = shot.durationMs / 1000f,
                doseG = row?.doseG, yieldG = shot.yieldG, peakBar = shot.peakPressure,
                profile = row?.profileName, bean = row?.bean?.name, grind = row?.grindSetting,
                rating = row?.rating?.takeIf { it in 1..5 }?.toUByte(),
            )
        },
        units = WidgetUnits(temp = ui.tempUnit, weight = ui.weightUnit, pressure = ui.pressureUnit, volume = ui.volumeUnit),
        theme = ui.themeMode,
    )
}

/** The recipe on Brew as the widget tells it (#865); null for a preview or one that ended. */
private fun recipeOf(run: RecipeRunView): WidgetRecipe? {
    if (run.runId == null || run.phase !in setOf(RunPhase.Armed, RunPhase.Running, RunPhase.Paused, RunPhase.Parked)) return null
    return WidgetRecipe(
        name = run.recipeName,
        phase = run.phase,
        step = run.activeStep()?.let { WidgetStep(kind = it.kind, label = it.label, key = it.primary, number = it.number, of = run.steps.size.toUInt()) },
        startedAtMs = run.clock.takeIf { it.running }?.let { it.atMs - it.elapsedMs },
    )
}

private fun warmupOf(ui: MainUiState, live: LiveTelemetry, f: WidgetFacts): UInt? {
    val serial = ui.de1MachineInfo[MmrRegister.SerialNumber]?.takeIf { it != 0u } ?: return null
    val target = ui.de1ShotSettings?.group_temp ?: return null
    val model = ui.de1MachineInfo[MmrRegister.MachineModel]
    return live.headTemp?.let { typicalWarmupS(f.warmupModel(), serial, model, it, target) }
}

private fun runOf(state: MachineState, ui: MainUiState, live: LiveTelemetry, f: WidgetFacts): WidgetRun? {
    val startedAtMs = when {
        state == MachineState.Espresso -> if (ui.shotInProgress) f.nowMs - live.shotElapsedMs else 0L
        else -> ui.modeStartedAtMs?.let { f.nowMs - (f.elapsedMs - it) } ?: 0L
    }
    return when (state) {
        MachineState.Espresso -> WidgetRun(
            startedAtMs = startedAtMs,
            weightG = live.scaleWeightG?.takeIf { ui.scaleState == ScaleBleManager.State.READY },
            volumeMl = live.shotVolume,
            targetG = ui.stopTargets?.weightG ?: ui.effectiveBrew().yieldOut.toFloat(),
            targetMl = ui.stopTargets?.volumeMl,
            bar = live.pressure,
            flow = live.flow,
        )
        MachineState.Steam -> WidgetRun(startedAtMs = startedAtMs, targetS = modeTargets(ui).steamTimeoutS)
        MachineState.HotWater -> WidgetRun(startedAtMs = startedAtMs, targetS = modeTargets(ui).hotWaterTimeoutS)
        MachineState.HotWaterRinse -> WidgetRun(startedAtMs = startedAtMs, targetS = modeTargets(ui).flushTimeS)
        else -> null
    }
}
