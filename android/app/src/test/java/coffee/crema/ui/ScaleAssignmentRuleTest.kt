package coffee.crema.ui

import coffee.crema.core.MachineState
import kotlin.test.assertFalse
import kotlin.test.assertTrue
import org.junit.Test

/** Scale Pair, Choose another and Forget follow web's rule (owner, 2026-12-09). */
class ScaleAssignmentRuleTest {
    private val idle = MainUiState(machineStateName = MachineState.Idle)

    @Test fun `a recipe between steps does not lock scale changes`() {
        val between = idle.copy(guidedBrew = idle.guidedBrew.copy(phase = "running"))
        assertFalse(between.scaleAssignmentBusy())
    }

    @Test fun `descale does not lock scale changes`() {
        assertFalse(idle.copy(machineStateName = MachineState.Descale).scaleAssignmentBusy())
    }

    @Test fun `flows the app starts lock scale changes`() {
        listOf(MachineState.Espresso, MachineState.Steam, MachineState.HotWater, MachineState.HotWaterRinse).forEach {
            assertTrue(idle.copy(machineStateName = it).scaleAssignmentBusy(), it.name)
        }
    }

    @Test fun `a shot starting locks scale changes`() {
        assertTrue(idle.copy(shotStarting = true).scaleAssignmentBusy())
    }
}
