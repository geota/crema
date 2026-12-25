package coffee.crema.ui

import coffee.crema.core.StepDetailSteamInner
import coffee.crema.core.SteamNotSet
import coffee.crema.core.SteamStepTime
import coffee.crema.core.SteamStepView
import coffee.crema.core.SteamTimeSource
import coffee.crema.ui.SteamStepCard.Kind
import org.junit.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue

/** A recipe's Steam step in words (#856): the same lines as web's `copy.vitest.ts`. */
class SteamStepCopyTest {
    private val oat = StepDetailSteamInner(milkG = 130f, milk = "oat", milkFinishC = 55f)
    private val facts = SteamStepFacts(jug = "Small jug", scale = true, fromMilk = true, flowMlS = 1.2f)

    private fun time(source: SteamTimeSource, seconds: Float = 28f, notSet: SteamNotSet? = null, neededS: Float? = null) =
        SteamStepTime(seconds = seconds, source = source, notSet = notSet, neededS = neededS, finishC = 55f)

    private fun step(time: SteamStepTime, milkG: Float? = 128f, onDe1: Boolean = true) = SteamStepView(stepId = "s", milkG = milkG, time = time, onDe1 = onDe1)

    private fun check(kind: Kind, title: String, sub: String, step: SteamStepView, d: StepDetailSteamInner = oat, f: SteamStepFacts = facts) {
        val card = steamStepCard(step, d, f)
        assertEquals(Triple(kind, title, sub), Triple(card.kind, card.title, card.sub))
    }

    @Test
    fun `the runner's card reads as drawn in every state`() {
        val planned = time(SteamTimeSource.Planned)
        val weighed = time(SteamTimeSource.Weighed)
        check(Kind.Weigh, "Add 130 g milk", "Small jug", step(planned, milkG = null))
        check(Kind.Weigh, "Add 130 g milk", "Small jug · steam heater at 136 of 148 °C", step(planned, milkG = null), f = facts.copy(heater = 136f to 148f))
        check(Kind.Set, "Steam set · 28 s", "128 g milk in Small jug", step(weighed))
        check(Kind.Set, "Steam set · 28 s", "128 g milk", step(weighed), f = facts.copy(jug = null))
        check(Kind.Set, "Steam set · 120 s", "520 g milk needs 125 s. 120 s is the most.", step(time(SteamTimeSource.Weighed, 120f, neededS = 125f), milkG = 520f))
        check(Kind.NotSet, "Steam time not set", "30 g milk is too little. It stops at 28 s, the machine’s time.", step(time(SteamTimeSource.Machine, notSet = SteamNotSet.TooLittle), milkG = 30f))
        check(Kind.NotSet, "Steam time not set", "400 g is more than Small jug holds. It stops at 28 s, this recipe’s time.", step(time(SteamTimeSource.Step, notSet = SteamNotSet.OverCapacity), milkG = 400f))
        check(Kind.NotSet, "Steam time not set", "Steam is off.", step(time(SteamTimeSource.Machine, notSet = SteamNotSet.SteamOff), milkG = null))
        check(Kind.Time, "Steam for 12 s", "The recipe’s time.", step(time(SteamTimeSource.Step, 12f), milkG = null), StepDetailSteamInner(steamS = 12f, milkFinishC = 60f))
    }

    @Test
    fun `a time is called set only once the DE1 holds it`() {
        val planned = time(SteamTimeSource.Planned)
        val noScale = facts.copy(scale = false)
        val off = facts.copy(fromMilk = false)
        check(Kind.Set, "Steam set · 28 s", "No scale, so it’s set for the recipe’s 130 g milk.", step(planned, milkG = null), f = noScale)
        check(Kind.Set, "Steam set · 28 s", "Steam from milk weight is off, so it’s set for the recipe’s 130 g milk.", step(planned, milkG = null), f = off)
        check(Kind.Time, "Steam for 28 s", "No scale, so this is for the recipe’s 130 g milk.", step(planned, milkG = null, onDe1 = false), f = noScale)
        check(Kind.Time, "Steam for 28 s", "Steam from milk weight is off, so this is for the recipe’s 130 g milk.", step(planned, milkG = null, onDe1 = false), f = off)
        check(Kind.Time, "Steam for 28 s", "128 g milk in Small jug", step(time(SteamTimeSource.Weighed), onDe1 = false))
    }

    @Test
    fun `the wand comes once the milk is in, and Calibrate where that is missing`() {
        assertTrue(steamStepCard(step(time(SteamTimeSource.Weighed)), oat, facts).ready)
        assertFalse(steamStepCard(step(time(SteamTimeSource.Machine, notSet = SteamNotSet.TooLittle)), oat, facts).ready)
        val uncalibrated = steamStepCard(step(time(SteamTimeSource.Machine, notSet = SteamNotSet.NotCalibrated)), oat, facts)
        assertTrue(uncalibrated.ready && uncalibrated.calibrate)
    }

    @Test
    fun `the card says what was set for this cup`() {
        val planned = step(time(SteamTimeSource.Planned), milkG = null).copy(setMilkG = 150f)
        check(Kind.Weigh, "Add 150 g milk", "Small jug", planned)
        check(Kind.Set, "Steam set · 28 s", "No scale, so it’s set for this cup’s 150 g milk.", planned, f = facts.copy(scale = false))
        check(Kind.Time, "Steam for 25 s", "Set for this cup.", step(time(SteamTimeSource.Typed, 25f), milkG = null).copy(setS = 25f))
    }

    @Test
    fun `the Steam card's line for this cup`() {
        fun line(text: String, backTo: String?, step: SteamStepView, d: StepDetailSteamInner = oat) =
            assertEquals(CupSteamLine(text, backTo), cupSteamLine(step, d, "Flat white", "g"))
        val none = step(time(SteamTimeSource.Planned), milkG = null)
        val forTime = StepDetailSteamInner(steamS = 12f, milkFinishC = 60f)
        line("Flat white’s 130 g milk · 28 s", null, none)
        line("128 g milk · 28 s", null, step(time(SteamTimeSource.Weighed)))
        line("150 g milk for this cup · Flat white’s 130 g milk", "Flat white’s 130 g milk", none.copy(setMilkG = 150f))
        line("25 s for this cup · Flat white’s 130 g milk", "Flat white’s 130 g milk", none.copy(setS = 25f))
        line("Flat white’s 12 s", null, step(time(SteamTimeSource.Step, 12f), milkG = null), forTime)
        line("25 s for this cup · Flat white’s 12 s", "Flat white’s 12 s", none.copy(setS = 25f), forTime)
        line("The machine’s time · 28 s", null, step(time(SteamTimeSource.Machine), milkG = null), StepDetailSteamInner(milkFinishC = 60f))
    }

    @Test
    fun `the editor says where a step's time comes from`() {
        val machine12 = time(SteamTimeSource.Machine, 12f)
        assertEquals("Oat · Small jug · ≈ 28 s from your calibration", stepEditLine(oat, time(SteamTimeSource.Planned), "Small jug", "C"))
        assertEquals("Oat · 12 s, the machine’s", stepEditLine(oat, machine12, null, "C"))
        assertEquals("Oat · finish ≈ 58 °C · heater 150 °C", stepEditLine(oat.copy(finishC = 58f, steamTempC = 150f), null, null, "C"))
        assertNull(stepEditLine(StepDetailSteamInner(steamS = 12f, milkFinishC = 60f), time(SteamTimeSource.Step, 12f), null, "C"))
    }

    @Test
    fun `the editor says why the milk sets no time`() {
        fun why(notSet: SteamNotSet? = null, neededS: Float? = null) =
            stepReason(oat, time(SteamTimeSource.Machine, notSet = notSet, neededS = neededS), null, 1.2f, "g")?.text
        assertNull(why())
        assertEquals("Not calibrated, so the milk can’t set the time yet. It steams for this time instead.", why(SteamNotSet.NotCalibrated))
        assertEquals("1.2 ml/s isn’t calibrated. It steams for this time instead.", why(SteamNotSet.FlowNotCalibrated))
        assertEquals("130 g milk needs 125 s. 120 s is the most.", why(neededS = 125f))
    }
}
