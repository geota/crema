package coffee.crema.ui

import coffee.crema.core.CalibrationPoint
import coffee.crema.core.CalibrationSource
import coffee.crema.core.SteamCalibrationFlow
import coffee.crema.core.SteamMilkStatus
import coffee.crema.core.SteamMilkView
import coffee.crema.core.SteamNotSet
import coffee.crema.core.SteamRunView
import coffee.crema.core.SteamStopBy
import coffee.crema.core.SteamStopRecord
import org.junit.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull

/** The steam screens' words and the calibration draft (#848), against the approved drawing. */
class SteamMilkCopyTest {
    private val now = 1_800_000_000_000L

    private fun line(
        status: SteamMilkStatus, milkG: Float? = 142f, flow: Float? = 1.2f, appliedMilkG: Float? = null,
        setMinAgo: Int? = null, steaming: Boolean = false, unit: String = "g", jug: String? = "Small jug",
    ) = steamLine(
        SteamMilkUi(SteamMilkView(status = status, milkG = milkG, flowMlS = flow, appliedMilkG = appliedMilkG), setMinAgo?.let { now - it * 60_000L }),
        jug, unit, steaming, now,
    )

    @Test
    fun `every state of the Steam card's line reads as drawn`() {
        val quiet = SteamLine.Tone.Quiet
        val warn = SteamLine.Tone.Warn
        assertEquals(SteamLine("Set for 142 g milk", SteamLine.Tone.Set), line(SteamMilkStatus.Set, appliedMilkG = 142f, setMinAgo = 0))
        assertEquals(SteamLine("131 g milk · weighing…", quiet), line(SteamMilkStatus.Weighing, milkG = 131.2f))
        assertNull(line(SteamMilkStatus.NoMilk, milkG = null))
        assertEquals(SteamLine("Set for 142 g milk, 12 min ago", quiet), line(SteamMilkStatus.NoMilk, milkG = null, appliedMilkG = 142f, setMinAgo = 12))
        assertEquals(SteamLine("Set for 142 g milk", quiet), line(SteamMilkStatus.NoMilk, milkG = null, appliedMilkG = 142f, setMinAgo = 0))
        assertEquals(SteamLine("Typed. The next milk weigh sets it again.", quiet), line(SteamMilkStatus.Manual))
        assertEquals(SteamLine("142 g milk", quiet, calibrate = true), line(SteamMilkStatus.NotCalibrated))
        assertEquals(SteamLine("1.6 ml/s isn’t calibrated", warn, calibrate = true), line(SteamMilkStatus.FlowNotCalibrated, flow = 1.6f))
        assertEquals(SteamLine("Steam is off, so nothing is set.", quiet), line(SteamMilkStatus.SteamOff, milkG = null))
        assertEquals(SteamLine("412 g is more than Small jug holds. Not set.", warn), line(SteamMilkStatus.OverCapacity, milkG = 412f))
        assertEquals(SteamLine("32 g milk is too little. Not set.", quiet), line(SteamMilkStatus.TooLittle, milkG = 32f))
        assertEquals(SteamLine("142 g milk · set after this steam", quiet), line(SteamMilkStatus.Waiting, steaming = true))
        assertNull(line(SteamMilkStatus.Off))
        assertNull(line(SteamMilkStatus.Recipe))
    }

    @Test
    fun `the line follows the weight unit and an old time reads in hours`() {
        assertEquals("5.01 oz milk · weighing…", line(SteamMilkStatus.Weighing, unit = "oz")?.text)
        assertEquals(", 2 h ago", agoText(now - 125 * 60_000L, now))
        assertEquals("", agoText(now + 60_000L, now), "a clock set back")
    }

    @Test
    fun `a time that wasn't set says why`() {
        fun why(reason: SteamNotSet, milk: Float = 142f) =
            SteamNote(milkG = milk, jug = "Small jug", notSet = reason, flowMlS = 1.6f).also { assertEquals("Steam time not set", it.title) }.reason("g")
        assertEquals("Steam is off.", why(SteamNotSet.SteamOff))
        assertEquals("32 g milk is too little.", why(SteamNotSet.TooLittle, 32f))
        assertEquals("412 g is more than Small jug holds.", why(SteamNotSet.OverCapacity, 412f))
        assertEquals("This DE1 isn't calibrated.", why(SteamNotSet.NotCalibrated))
        assertEquals("1.6 ml/s isn’t calibrated.", why(SteamNotSet.FlowNotCalibrated))
        assertEquals("Steam set · 34 s", SteamNote(milkG = 142f, seconds = 34f).title)
        assertNull(SteamNote(milkG = 142f, seconds = 34f).reason("g"))
        val most = "520 g milk needs 125 s. 120 s is the most."
        assertEquals(most, SteamNote(milkG = 520f, seconds = 120f, neededS = 125f).reason("g"))
        val view = SteamMilkView(status = SteamMilkStatus.Set, milkG = 520f, seconds = 120f, neededS = 125f, appliedS = 120f, appliedMilkG = 520f)
        assertEquals(SteamLine(most, SteamLine.Tone.Warn), steamLine(SteamMilkUi(view), null, "g", steaming = false, now))
    }

    @Test
    fun `a steam without a weighed milk says only when it stops`() {
        val run = SteamRunView(stopsAtS = 34f, milkG = 142f, appStop = true, canStopSooner = true, puffing = false)
        assertEquals("142 g milk · stops at 34 s", run.line("g"))
        assertEquals("Stops at 12 s", run.copy(stopsAtS = 12f, milkG = null).line("g"))
        assertEquals("142 g milk", run.copy(stopsAtS = null).line("g"), "the timer not known")
    }

    // ── The calibration draft ─────────────────────────────────────────────

    private val open = SteamCalibrationDraft(openedAtMs = now)
    private fun stop(atMs: Long, s: Float = 36.2f) = SteamStopRecord(atMs = atMs, steamingS = s, fromMilk = false, by = SteamStopBy.Machine)

    @Test
    fun `milk and time fill in from the scale and the steam`() {
        val draft = open.weighed(SteamMilkView(status = SteamMilkStatus.Weighing, milkG = 148f)).also { assertNull(it.milkG("g"), "still moving") }
            .weighed(SteamMilkView(status = SteamMilkStatus.NotCalibrated, milkG = 150f))
            .weighed(SteamMilkView(status = SteamMilkStatus.NoMilk, milkG = null)) // Lifted to steam it.
            .also { assertNull(it.point(1.2f, "g", now), "no time yet") }
            .steamed(stop(now + 60_000))
        assertEquals(CalibrationPoint(1.2f, 150f, 36.2f, 60f, now + 61_000, CalibrationSource.Guided), draft.point(1.2f, "g", now + 61_000))
        assertNull(draft.point(null, "g", now), "no flow")
    }

    @Test
    fun `a steam from before the sheet opened isn't this one`() {
        assertNull(open.steamed(stop(now - 1)).seconds)
        assertNull(open.steamed(null).seconds)
    }

    @Test
    fun `a typed value wins and marks the point typed, and a new steam replaces a typed time`() {
        val typed = open.weighed(SteamMilkView(status = SteamMilkStatus.NotCalibrated, milkG = 150f)).steamed(stop(now + 1)).copy(timeTyped = "48")
        assertEquals(48f to CalibrationSource.Typed, typed.point(1.2f, "g", now)!!.let { it.seconds to it.source })
        assertEquals(36.2f, typed.steamed(stop(now + 2)).seconds)
        assertNull(typed.copy(milkTyped = "").point(1.2f, "g", now), "cleared: not the weighed milk")
        assertEquals(150f, open.copy(milkTyped = "5,29").milkG("oz")!!, 0.1f)
        assertNull(open.copy(milkTyped = "0", timeTyped = "30").point(1.2f, "g", now))
    }

    // ── Settings ──────────────────────────────────────────────────────────

    @Test
    fun `a flow's row and its points read as drawn`() {
        val point = CalibrationPoint(1.2f, 150f, 36f, 60f, now, CalibrationSource.Guided)
        assertEquals("2 points · 142 g steams for 34 s", steamFlowSub(SteamCalibrationFlow(1.2f, 34f, listOf(point, point)), 142f, "g"))
        assertEquals("1 point", steamFlowSub(SteamCalibrationFlow(0.8f, null, listOf(point)), 142f, "g"))
        assertEquals("Calibrated at 1.2 ml/s only. At other flows, Crema keeps the time you set.", addFlowSub(listOf(1.2f)))
        assertEquals("Crema works out flows between 0.8 and 1.2 ml/s. Outside them it leaves your own time alone.", addFlowSub(listOf(1.2f, 0.8f)))
        val date = { _: Long -> "19 Dec" }
        assertEquals("Steamed 19 Dec · ≈ 60 °C", pointSub(point, "C", date))
        assertEquals("Typed 19 Dec · ≈ 140 °F", pointSub(point.copy(source = CalibrationSource.Typed), "F", date))
        assertEquals("Learned · ≈ 60 °C", pointSub(point.copy(source = CalibrationSource.Learned, atMs = 0), "C", date))
    }
}
