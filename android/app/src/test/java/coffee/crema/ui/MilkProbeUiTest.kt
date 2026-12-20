package coffee.crema.ui

import coffee.crema.core.MilkProbeRecord
import coffee.crema.core.MilkProbeStatus
import coffee.crema.core.MilkProbeView
import coffee.crema.core.MilkStopCause
import coffee.crema.core.MilkStopPath
import coffee.crema.core.ProbeSource
import coffee.crema.core.StartPolicy
import coffee.crema.core.SteamMilkStatus
import coffee.crema.core.SteamMilkView
import coffee.crema.settings.MilkStopAnswer
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertNull

/** The milk probe's words, and what it is in charge of (#857). */
class MilkProbeUiTest {
    private val view = MilkProbeView(
        status = MilkProbeStatus.Armed, source = ProbeSource.DecentTemp, milkC = 42f, targetC = 60f,
        path = MilkStopPath.App, firmwarePending = false, timerS = 44f, timerFromMilk = true,
    )
    private val ready = view.copy(status = MilkProbeStatus.Ready, milkC = 5f)
    private fun run(v: MilkProbeView?, at: Float? = 44f) = probeRun(v, at, "C")

    @Test
    fun `steaming, the temperature leads and the bar fills towards the target`() {
        val r = assertNotNull(run(view))
        assertEquals(listOf<Any?>(true, false, "42 °C", "60 °C", null, null), listOf(r.leads, r.stopNow, r.reading, r.to, r.note, r.sooner))
        assertEquals(0.673f, r.fraction, 0.001f)
        assertEquals("142 g milk · 23 s so far · timer backstop at 44 s", r.behind("142 g milk", 23.9f, 44f, appStop = true))
        assertEquals("23 s so far · the timer stops it at 34 s", r.behind(null, 23f, 34f, appStop = false))
        assertEquals("108 °F" to "140 °F", probeRun(view, 44f, "F")?.run { reading to to })
        assertNull(run(null))
        assertNull(run(view.copy(status = MilkProbeStatus.NoProbe)))
        assertNull(run(view.copy(status = MilkProbeStatus.Off, path = MilkStopPath.Off)))
        assertNull(run(view.copy(targetC = null)))
    }

    @Test
    fun `a problem names what stops the steam instead`() {
        for ((status, leads, known, unknown) in listOf<List<Any>>(
            listOf<Any>(MilkProbeStatus.ProbeLost, false, "Probe lost. The timer stops it at 44 s.", "Probe lost. The timer stops it."),
            listOf<Any>(MilkProbeStatus.ReadingDropped, false, "Is the probe out of the milk? Stops at 44 s.", "Is the probe out of the milk? Stops on the timer."),
            listOf<Any>(MilkProbeStatus.ProbeHot, false, "Probe already at 42 °C. Stops at 44 s.", "Probe already at 42 °C. Stops on the timer."),
            listOf<Any>(MilkProbeStatus.Stale, true, "No new reading · timer backstop at 44 s", "No new reading · timer backstop"),
            listOf<Any>(MilkProbeStatus.NoReading, true, "No new reading · timer backstop at 44 s", "No new reading · timer backstop"),
        )) {
            val v = view.copy(status = status as MilkProbeStatus)
            assertEquals(listOf<Any?>(leads, known, true), run(v)?.let { listOf<Any?>(it.leads, it.note, it.warn) })
            assertEquals<Any?>(unknown, run(v, null)?.note)
        }
        assertEquals("5 s sooner than 60 °C, this steam only", run(view.copy(targetC = 52f, soonerS = 5f, soonerThanC = 60f))?.sooner)
        assertEquals("The Bengle takes over from the next steam." to false, run(view.copy(firmwarePending = true))?.run { note to warn })
        assertEquals(true, run(view.copy(status = MilkProbeStatus.StopNow, path = MilkStopPath.ObserveOnly))?.stopNow)
    }

    @Test
    fun `after a steam it says where it stopped, or that the timer came first`() {
        val r = MilkProbeRecord(ProbeSource.DecentTemp, path = MilkStopPath.App, target_c = 60f, lead_s = 1f, stop = MilkStopCause.Probe, reading_at_stop_c = 60.2f)
        assertEquals(ProbeDone("Stopped at 60 °C"), probeDone(r, 34f, "C"))
        assertEquals(ProbeDone("Stopped at 60 °C · peaked 63 °C"), probeDone(r.copy(peak_after_stop_c = 63f), 34f, "C"))
        val timer = r.copy(stop = MilkStopCause.Timer, reading_at_stop_c = 52f)
        assertEquals(ProbeDone("The timer stopped it at 44 s", "The milk was at 52 °C, not 60 °C."), probeDone(timer, 44f, "C"))
        assertEquals("Stopped at 60 °C", probeDone(timer.copy(reading_at_stop_c = 59.8f), 44f, "C")?.title)
        assertNull(probeDone(null, 34f, "C"))
        assertNull(probeDone(r.copy(target_c = null), 34f, "C"))
        assertNull(probeDone(r.copy(reading_at_stop_c = null), 34f, "C"))
    }

    private val yes = MainUiState(
        milkProbe = ready, milkStop = MilkStopUi(MilkStopAnswer(stop = true), loaded = true),
        steamMilk = SteamMilkUi(SteamMilkView(status = SteamMilkStatus.Set, appliedMilkG = 142f)),
    )
    private fun line(ui: MainUiState) = ui.probeLine()?.run { text to change }

    @Test
    fun `the Steam card says what stops the next steam`() {
        assertEquals("Backstop: the timer, at 44 s for 142 g milk." to true, line(yes))
        val own = yes.copy(milkProbe = ready.copy(timerS = 12f, timerFromMilk = false))
        assertEquals("Backstop: the timer, at 12 s. That’s your own time, so it may stop first." to true, line(own))
        assertEquals("Put the probe in cold milk first. Until then steam stops on the timer, at 44 s." to false, line(yes.copy(milkProbe = ready.copy(status = MilkProbeStatus.ProbeHot))))
        assertEquals("The probe only shows the temperature. The timer stops steam." to false, line(yes.copy(milkStop = MilkStopUi(MilkStopAnswer(false), true))))
        val groupHead = yes.copy(startPolicy = StartPolicy.GroupHeadOnly, milkProbe = ready.copy(path = MilkStopPath.ObserveOnly))
        assertEquals("Timer set for 142 g milk. Crema says “Stop now” at 60 °C." to true, line(groupHead))
        assertNull(MainUiState().probeLine())
    }

    @Test
    fun `the next steam's lines need a probe that will stop it`() {
        assertEquals(ProbePlan("60 °C", "5 °C", "timer backstop at 44 s"), yes.probePlan())
        assertEquals("milk to 60 °C" to "60 °C", yes.probeButtonLine(phone = false) to yes.probeButtonLine(phone = true))
        for (v in listOf(null, ready.copy(path = MilkStopPath.Off), ready.copy(path = MilkStopPath.ObserveOnly), ready.copy(status = MilkProbeStatus.ProbeHot))) {
            assertNull(yes.copy(milkProbe = v).probePlan(), "$v")
            assertNull(yes.copy(milkProbe = v).probeButtonLine(phone = false), "$v")
        }
    }

    @Test
    fun `it asks once a probe reads, never over a running steam, and not on a remote`() {
        val fresh = yes.copy(milkStop = MilkStopUi(loaded = true))
        assertEquals(true to false, fresh.probeAsks to fresh.probeAllowed)
        assertEquals(false, yes.probeAsks)
        assertEquals(false, fresh.copy(milkStop = MilkStopUi()).probeAsks, "the stored answer isn't in yet")
        assertEquals(false, fresh.copy(milkProbe = ready.copy(status = MilkProbeStatus.NoProbe)).probeAsks)
        assertEquals(false, fresh.copy(machineStateName = coffee.crema.core.MachineState.Steam).probeAsks)
        // The hub's yes is the target it sends.
        val remote = fresh.copy(mirror = coffee.crema.settings.MirroredSettings())
        assertEquals(false to true, remote.probeAsks to remote.probeAllowed)
        assertEquals(false, yes.copy(mirror = coffee.crema.settings.MirroredSettings(), milkProbe = ready.copy(targetC = null)).probeAllowed)
    }

    @Test
    fun `a Bengle's own probe stops it at a group head too`() {
        val ghc = yes.copy(startPolicy = StartPolicy.GroupHeadOnly)
        assertEquals(true, ghc.probeCueOnly)
        assertEquals(false, ghc.copy(milkProbe = ready.copy(source = ProbeSource.BengleWired, path = MilkStopPath.Firmware)).probeCueOnly)
        assertEquals(listOf("MEATER", "Decent Temp", "Milk probe"), listOf(probeName(ProbeSource.Meater), probeName(null, "Decent Temp"), probeName(null)))
    }
}
