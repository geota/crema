package coffee.crema.ui.components

import coffee.crema.core.MachineSchedule
import coffee.crema.core.WakeTime
import org.junit.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull

/** #678: the editor's dropped count is the core's `firmware_wake_window_plan`. */
class WakeWindowPlanTest {
    private fun daily(n: Int) = MachineSchedule(
        enabled = true,
        wakes = (0 until n).map { WakeTime(hour = (6 + 2 * it).toUByte(), minute = 0u, days = emptyList(), enabled = true, keepAwakeMin = 60u) },
        sleeps = emptyList(),
    )

    @Test fun `five daily wakes are three past what a Bengle holds`() {
        val plan = firmwareWakeWindowPlan(daily(5))!!
        assertEquals(3u, plan.dropped)
        assertEquals(32u, plan.cap)
        assertEquals(32, plan.windows.size)
    }

    @Test fun `a failed core call shows no notice`() {
        assertNull(firmwareWakeWindowPlan(daily(5)) { error("no core") })
    }
}
