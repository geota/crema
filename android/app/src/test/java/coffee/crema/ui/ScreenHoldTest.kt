package coffee.crema.ui

import coffee.crema.core.BrewRecipe
import coffee.crema.core.BrewStep
import coffee.crema.core.BrewStepKind
import coffee.crema.core.MachineState
import coffee.crema.core.StepAdvance
import org.junit.Test
import kotlin.test.assertFalse
import kotlin.test.assertTrue

/**
 * "Keep screen on" (#615): MainActivity's FLAG_KEEP_SCREEN_ON is the core's
 * holds_screen over the state on screen. The rule's vectors run in
 * ConformanceTest; this checks the inputs Android collects.
 */
class ScreenHoldTest {
    private fun holds(ui: MainUiState, firmwareFlashing: Boolean = false) = holdsScreen(ui.screenHoldInput(firmwareFlashing))

    private fun recipe(stepS: Long) = BrewRecipe(
        id = "r", name = "Cold brew", method = "coldbrew", doseG = 60f, waterG = 600f,
        steps = listOf(BrewStep(kind = BrewStepKind.Steep, durationS = stepS, advance = StepAdvance.Manual)),
        createdAt = 1, updatedAt = 1,
    )

    @Test
    fun `the setting no longer holds an idle screen`() {
        assertFalse(holds(MainUiState(keepScreenOnBrew = true, machineStateName = MachineState.Idle)))
    }

    @Test
    fun `the setting holds the screen while the machine runs water`() {
        assertTrue(holds(MainUiState(keepScreenOnBrew = true, shotInProgress = true)))
        assertFalse(holds(MainUiState(keepScreenOnBrew = false, shotInProgress = true)))
        for (state in listOf(MachineState.Steam, MachineState.HotWater, MachineState.HotWaterRinse)) {
            assertTrue(holds(MainUiState(keepScreenOnBrew = true, machineStateName = state)), "$state")
            assertFalse(holds(MainUiState(keepScreenOnBrew = false, machineStateName = state)), "$state off")
        }
    }

    @Test
    fun `a live guided step, a flash and the saver hold it whatever the setting`() {
        val running = GuidedBrewUi(phase = "running", recipe = recipe(60))
        assertTrue(holds(MainUiState(guidedBrew = running)))
        assertFalse(holds(MainUiState(guidedBrew = running.copy(recipe = recipe(12 * 3600)))), "a long steep releases it")
        assertFalse(holds(MainUiState(guidedBrew = running.copy(phase = "done"))), "a finished brew releases it")
        assertTrue(holds(MainUiState(), firmwareFlashing = true))
        assertTrue(holds(MainUiState(saverVisible = true)))
        assertFalse(holds(MainUiState()))
    }
}
