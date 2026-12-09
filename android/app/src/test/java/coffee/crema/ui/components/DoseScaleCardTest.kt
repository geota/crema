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
        assertEquals("the next steady weigh replaces it", line(view(DoseFollowStatus.Typed, doseG = 18.5f)))
        assertEquals("used · weigh again", line(view(DoseFollowStatus.Used, doseG = 18.1f)))
        val usedAt = java.util.Calendar.getInstance().apply { set(2026, 11, 5, 7, 41, 0) }.timeInMillis
        assertEquals("used by the 7:41 shot · weigh again", line(view(DoseFollowStatus.Used, doseG = 18.1f).copy(usedAtMs = usedAt)))
        assertEquals("Not connected", line(view(DoseFollowStatus.Off)))
        assertEquals("Skale II disconnected", line(view(DoseFollowStatus.Stale, doseG = 18.1f)))
        // Ounces follow the weight unit.
        assertEquals("Steady · Brew's dose is 0.64 oz", doseStatusLine(view(DoseFollowStatus.Captured, doseG = 18.1f), "Skale II", "oz"))
    }

    @Test
    fun `a remote shows no dose card and no Swap roles`() {
        val both = coffee.crema.ui.MainUiState(rememberedScaleAddress = "AA:AA")
            .let { it.copy(doseScale = it.doseScale.copy(rememberedAddress = "BB:BB")) }
        kotlin.test.assertTrue(both.showsDoseScale() && both.showsSwapRoles())
        val remote = both.copy(proxyRole = "secondary")
        kotlin.test.assertFalse(remote.showsDoseScale())
        kotlin.test.assertFalse(remote.showsSwapRoles())
        kotlin.test.assertFalse(both.copy(doseScale = both.doseScale.copy(rememberedAddress = null)).showsSwapRoles())
    }

    @Test
    fun `a single scale can move roles and two can swap only while connections and shot are quiet`() {
        val empty = coffee.crema.ui.MainUiState()
        val cup = empty.copy(rememberedScaleAddress = "AA:AA")
        val dose = empty.copy(doseScale = empty.doseScale.copy(rememberedAddress = "BB:BB"))
        val both = cup.copy(doseScale = dose.doseScale)
        assertEquals(null, empty.scaleRoleChangeLabel())
        assertEquals("Use as dose scale", cup.scaleRoleChangeLabel())
        assertEquals("Use as brew scale", dose.scaleRoleChangeLabel())
        assertEquals("Swap roles", both.scaleRoleChangeLabel())
        assertEquals(null, both.copy(proxyRole = "secondary").scaleRoleChangeLabel())
        assertEquals("Finish the shot first", both.copy(shotStarting = true).scaleRoleChangeBlocked())
        assertEquals("Finish the shot first", both.copy(shotInProgress = true).scaleRoleChangeBlocked())
        assertEquals("Finish or cancel the scale connections first", both.copy(doseScale = dose.doseScale.copy(reconnecting = true)).scaleRoleChangeBlocked())
        assertEquals(null, both.scaleRoleChangeBlocked())
    }

    @Test
    fun `the Buttons row names the first button as the scale does`() {
        assertEquals("Circle tares this scale. Start / stop shot isn't offered here.", doseButtonsSub(coffee.crema.core.ButtonKind.CircleSquare))
        assertEquals("O button tares this scale. Start / stop shot isn't offered here.", doseButtonsSub(coffee.crema.core.ButtonKind.OSquare))
    }
}
