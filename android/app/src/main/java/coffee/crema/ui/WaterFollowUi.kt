package coffee.crema.ui

import coffee.crema.core.RecipeRunView
import coffee.crema.core.WaterFollowKind
import coffee.crema.core.WaterFollowSetting

/** The hot water after a shot (#864), read again at each `WaterFollowChanged`. */
data class WaterFollowUi(
    /** Its row in Settings, or null while the core hasn't said. */
    val setting: WaterFollowSetting? = null,
    /** Bumped at each change: the ready card reads its promise again. */
    val rev: Int = 0,
    /** A nightly's trial delay in seconds; null is the usual one. In memory
     *  only, so the app always starts with the usual one. */
    val trialDelayS: Int? = null,
) {
    /** The line under the setting's name. */
    val note: String? get() = setting?.let { if (it.untested) "${it.note} $UNTESTED" else it.note }

    companion object {
        const val UNTESTED = "Not tested on a real DE1 yet."
    }
}

/** The water is about to start by itself, or was asked for: the big button is Stop. */
internal fun waterCountingDown(view: RecipeRunView?): Boolean =
    runLive(view) && view?.waterFollow?.kind == WaterFollowKind.Countdown

/** Water is to come by itself: it follows the shot that runs, or counts down. */
internal fun waterPromised(view: RecipeRunView?): Boolean =
    runLive(view) && (view?.waterFollow?.kind == WaterFollowKind.Follows || view?.waterFollow?.kind == WaterFollowKind.Countdown)

/** The run's water is asked for, or pours. */
internal fun MainUiState.waterRuns(): Boolean =
    runLive(brewRun()) && (brewRun()?.starting == coffee.crema.core.MachineSession.Water || machineStateName == coffee.crema.core.MachineState.HotWater)

/** What covers Brew's Stop goes, with [close], as the run's water begins to count down or is asked for. */
@androidx.compose.runtime.Composable
internal fun ClosesForWater(ui: MainUiState, close: () -> Unit) {
    val comes = waterCountingDown(ui.brewRun()) || ui.waterRuns()
    androidx.compose.runtime.LaunchedEffect(comes) { if (comes) close() }
}
