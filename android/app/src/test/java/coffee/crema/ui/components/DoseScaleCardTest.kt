package coffee.crema.ui.components

import coffee.crema.core.DoseFollowStatus
import coffee.crema.core.DoseFollowView
import kotlin.test.Test
import kotlin.test.assertEquals

/** The Dose card's words (#665, the dual-scale design's DoseStates and Main). */
class DoseScaleCardTest {

    private fun view(status: DoseFollowStatus, doseG: Float? = null, liveG: Float? = null, above: Boolean = false, at: Long? = null) =
        DoseFollowView(status = status, doseG = doseG, liveG = liveG, scaleName = "Skale II", capturedAtMs = at, aboveRange = above)

    @Test
    fun `a scale's short id is the last four of its address`() {
        assertEquals("…4F21", shortScaleId("C8:47:8C:0A:4f:21"))
        assertEquals("Skale II · …4F21", scaleLabel("Skale II", "C8:47:8C:0A:4F:21"))
        assertEquals("Scale", scaleLabel(null, null))
    }

    @Test
    fun `the status line follows the design's states`() {
        val line = { v: DoseFollowView -> doseStatusLine(v, "Skale II", "g") }
        assertEquals("Skale II · tare, then weigh", line(view(DoseFollowStatus.Waiting)))
        assertEquals("142.6 g on the scale · tare with the cup on", line(view(DoseFollowStatus.Waiting, liveG = 142.6f, above = true)))
        assertEquals("weighing… holds when steady", line(view(DoseFollowStatus.Weighing, liveG = 14.2f)))
        assertEquals("Steady · Brew's dose is 18.1 g", line(view(DoseFollowStatus.Captured, doseG = 18.1f)))
        assertEquals("next shot: 18.4 g weighed", line(view(DoseFollowStatus.Held, doseG = 18.4f)))
        assertEquals("following paused for today", line(view(DoseFollowStatus.Paused)))
        assertEquals("Not connected", line(view(DoseFollowStatus.Off)))
        assertEquals("Skale II disconnected", line(view(DoseFollowStatus.Stale, doseG = 18.1f)))
        // Ounces follow the weight unit.
        assertEquals("Steady · Brew's dose is 0.64 oz", doseStatusLine(view(DoseFollowStatus.Captured, doseG = 18.1f), "Skale II", "oz"))
    }
}
