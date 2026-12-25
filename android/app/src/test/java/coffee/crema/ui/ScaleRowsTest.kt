package coffee.crema.ui

import coffee.crema.ble.ScaleBleManager
import coffee.crema.core.DoseFollowStatus
import coffee.crema.core.DoseFollowView
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull

/** Devices › Scale's rows (#988, direction C): the same copy as web's scale-rows.ts. */
class ScaleRowsTest {

    @Test
    fun `rows are one per assigned role, Dose before Brew`() {
        assertEquals(emptyList(), assignedRoles(brew = false, dose = false))
        assertEquals(listOf(ScaleRowRole.BREW), assignedRoles(brew = true, dose = false))
        assertEquals(listOf(ScaleRowRole.DOSE), assignedRoles(brew = false, dose = true))
        assertEquals(listOf(ScaleRowRole.DOSE, ScaleRowRole.BREW), assignedRoles(brew = true, dose = true))
    }

    @Test
    fun `a role is assigned when remembered or its link is up or coming up`() {
        val none = MainUiState()
        assertEquals(emptyList(), none.assignedScaleRoles())
        val remembered = MainUiState(scales = ScalesUi(rememberedScaleAddress = "AA:BB:CC:DD:EE:01"))
        assertEquals(listOf(ScaleRowRole.BREW), remembered.assignedScaleRoles())
        val connecting = MainUiState(scales = ScalesUi(doseScale = DoseScaleUi(link = ScaleBleManager.State.CONNECTING)))
        assertEquals(listOf(ScaleRowRole.DOSE), connecting.assignedScaleRoles())
    }

    @Test
    fun `the link reads reconnecting before connecting`() {
        assertEquals(ScaleLink.CONNECTED, scaleLink(ScaleBleManager.State.READY, reconnecting = false))
        assertEquals(ScaleLink.RECONNECTING, scaleLink(ScaleBleManager.State.SCANNING, reconnecting = true))
        assertEquals(ScaleLink.CONNECTING, scaleLink(ScaleBleManager.State.DISCOVERING, reconnecting = false))
        assertEquals(ScaleLink.DISCONNECTED, scaleLink(ScaleBleManager.State.IDLE, reconnecting = false))
    }

    @Test
    fun `the head offers the next step, none while connected`() {
        assertNull(rowLinkAction(ScaleLink.CONNECTED))
        assertEquals(RowLinkAction.CONNECTING, rowLinkAction(ScaleLink.CONNECTING))
        assertEquals(RowLinkAction.RETRY, rowLinkAction(ScaleLink.RECONNECTING))
        assertEquals(RowLinkAction.RECONNECT, rowLinkAction(ScaleLink.DISCONNECTED))
    }

    @Test
    fun `the brew line is live with its timer and flow`() {
        assertEquals("Live", brewRowStatus(ScaleLink.CONNECTED, null, null).text)
        assertEquals("Live · timer 0:12 · 1.8 g/s", brewRowStatus(ScaleLink.CONNECTED, "0:12", 1.8f).text)
        val away = brewRowStatus(ScaleLink.RECONNECTING, null, null)
        assertEquals(RowStatus("Reconnecting…", RowStatus.Tone.WARN, "Reconnecting…"), away)
        assertEquals("Disconnected for this session.", brewRowStatus(ScaleLink.DISCONNECTED, null, null).text)
    }

    @Test
    fun `the dose line follows the dose follow, shortened`() {
        val captured = DoseFollowView(status = DoseFollowStatus.Captured, doseG = 18.1f)
        assertEquals(RowStatus("Steady · fills Brew's dose", RowStatus.Tone.OK, "Steady"), doseRowStatus(captured, ScaleLink.CONNECTED, true, "g"))
        assertEquals("Weighing… holds when steady", doseRowStatus(DoseFollowView(status = DoseFollowStatus.Weighing), ScaleLink.CONNECTED, true, "g").text)
        assertEquals("Tare, then weigh", doseRowStatus(null, ScaleLink.CONNECTED, true, "g").text)
        assertEquals("Shows a weight · doesn't fill Brew's dose", doseRowStatus(DoseFollowView(status = DoseFollowStatus.Off), ScaleLink.CONNECTED, false, "g").text)
        assertEquals("Reconnecting… · last weigh holds", doseRowStatus(captured, ScaleLink.RECONNECTING, true, "g").text)
        assertEquals("Held · next shot 18.0 g", doseRowStatus(DoseFollowView(status = DoseFollowStatus.Held, doseG = 18f), ScaleLink.CONNECTED, true, "g").text)
    }

    @Test
    fun `a dropped dose scale keeps its last weigh, greyed, a dropped brew scale has none`() {
        assertEquals(12.6f to false, rowGrams(ScaleRowRole.BREW, ScaleLink.CONNECTED, 12.6f, null))
        assertEquals(null to true, rowGrams(ScaleRowRole.BREW, ScaleLink.RECONNECTING, 12.6f, 18f))
        assertEquals(18.1f to true, rowGrams(ScaleRowRole.DOSE, ScaleLink.RECONNECTING, null, 18.1f))
        assertEquals(null to true, rowGrams(ScaleRowRole.DOSE, ScaleLink.CONNECTING, null, 18.1f))
    }

    @Test
    fun `the timer reads M SS and the meta model id battery`() {
        assertNull(timerClock(null))
        assertEquals("0:12", timerClock(12_400))
        assertEquals("2:05", timerClock(125_000))
        assertEquals("Acaia Lunar · …4F21 · 82%", rowMeta("Acaia Lunar", "AA:BB:CC:DD:4F:21", 82, connected = true))
        assertEquals("Acaia Lunar · …4F21", rowMeta("Acaia Lunar", "AA:BB:CC:DD:4F:21", 82, connected = false))
    }
}
