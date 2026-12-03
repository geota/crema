package coffee.crema.ui

import coffee.crema.core.ScreenHoldInput
import kotlinx.serialization.builtins.serializer

/*
 * "Keep screen on" (#615): whether Crema holds FLAG_KEEP_SCREEN_ON is the
 * core's `holds_screen`, the same rule web maps to its Screen Wake Lock. The
 * setting holds the screen while a shot, steam, hot water or a flush runs; a
 * live guided step, a firmware flash and the saver hold it whatever the
 * setting.
 */

/** The core's answer for [input]; a failed core call (never expected: the input is this app's own type) holds nothing. */
fun holdsScreen(input: ScreenHoldInput): Boolean = runCatching {
    coreJson.decodeFromString(
        Boolean.serializer(),
        coffee.crema.core.holdsScreenJson(coreJson.encodeToString(ScreenHoldInput.serializer(), input)),
    )
}.getOrDefault(false)

/**
 * The input for the state on screen. [firmwareFlashing] comes from the
 * firmware controller. Until recipes-unified's `run_holds().screen` lands, the
 * run's part is the guided brew's answer (#636).
 */
fun MainUiState.screenHoldInput(firmwareFlashing: Boolean): ScreenHoldInput = ScreenHoldInput(
    settingOn = keepScreenOnBrew,
    shotRunning = shotInProgress,
    machineState = machineStateName,
    runHoldsScreen = guidedBrew.live &&
        coffee.crema.ui.brewlog.GuidedSetupRules.holdsScreenOn(guidedBrew.recipe, guidedBrew.stepIndex),
    firmwareFlashing = firmwareFlashing,
    saverVisible = saverVisible,
)
