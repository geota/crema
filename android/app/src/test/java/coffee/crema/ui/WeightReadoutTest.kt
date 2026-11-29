package coffee.crema.ui

import coffee.crema.history.ShotRow
import coffee.crema.core.ShotSummary
import coffee.crema.history.estimateLabel
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull

/** The core's flow estimate (no scale) is shown marked as one, never as a scale weight. */
class WeightReadoutTest {
    @Test
    fun `the scale's weight wins and the estimate is marked`() {
        assertEquals(Measurement("36.0", "g"), LiveTelemetry(scaleWeightG = 36f, estimatedWeightG = 30f).weightReadout("g"))
        assertEquals(Measurement("0.0", "g"), LiveTelemetry(scaleWeightG = -4f).weightReadout("g"))
        assertEquals(Measurement("≈ 30.0", "g est."), LiveTelemetry(estimatedWeightG = 30f).weightReadout("g"))
        assertEquals("g", LiveTelemetry().weightReadout("g").unit)
    }

    @Test
    fun `a stored estimate shows only without a yield`() {
        val row = ShotRow(id = "shot:1", completedAtMs = 1, durationMs = 30_000, summary = ShotSummary(v = 1u, brewSampleCount = 0u, peakPressure = 0f, peakTemp = 0f))
        assertNull(row.estimateLabel("g"))
        assertEquals("≈36.2g est.", row.copy(estimatedYieldG = 36.2f).estimateLabel("g"))
        assertNull(row.copy(estimatedYieldG = 36.2f, yieldG = 35f).estimateLabel("g"))
    }
}
