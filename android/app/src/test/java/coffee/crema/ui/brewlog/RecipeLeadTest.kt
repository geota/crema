package coffee.crema.ui.brewlog

import coffee.crema.core.ClockCounts
import coffee.crema.core.DeviceRole
import coffee.crema.core.EndRule
import coffee.crema.core.EndRuleTimerInner
import coffee.crema.core.EndRuleWeightInner
import coffee.crema.core.MachineState
import coffee.crema.core.RecipeRunView
import coffee.crema.core.RunLead
import coffee.crema.core.RunScaleNote
import coffee.crema.core.RunScaleNoteKind
import coffee.crema.core.StartPolicy
import coffee.crema.core.SteamNotSet
import coffee.crema.core.SteamRunView
import coffee.crema.core.SteamStepTime
import coffee.crema.core.SteamStepView
import coffee.crema.core.SteamTimeSource
import coffee.crema.core.StepClock
import coffee.crema.core.StepDetail
import coffee.crema.core.StepDetailSteamInner
import coffee.crema.core.StepDetailWaterInner
import coffee.crema.core.StepEnd
import coffee.crema.core.StepKindName
import coffee.crema.core.StepResult
import coffee.crema.core.StepStatus
import coffee.crema.core.StepView
import coffee.crema.core.TargetMode
import coffee.crema.core.Texture
import coffee.crema.core.WaterMode
import coffee.crema.core.WaterPourSource
import coffee.crema.core.WaterPourStatus
import coffee.crema.core.WaterPourView
import coffee.crema.core.WeightRule
import coffee.crema.ui.ProbePlan
import coffee.crema.ui.SteamStepCard
import coffee.crema.ui.SteamStepFacts
import coffee.crema.ui.coreJson
import coffee.crema.ui.steamStepCard
import coffee.crema.ui.waterPourText
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

/** What a recipe's lead card and step rows say, from the core's view (recipe-brew-page.md, water-pour-display.md). */
class RecipeLeadTest {
    private fun step(id: String, kind: String, status: String = "pending", group: String = "hand", label: String = id) = coreJson.decodeFromString(
        StepView.serializer(),
        """{"id":"$id","number":1,"issues":[],"group":"$group","kind":"$kind","glyph":"x","label":"$label","labelIsDefault":true,
           "ends":{"rule":{"type":"tap"},"holdsForTap":true},"status":"$status",
           "actions":{"next":true,"skip":true,"back":true,"redo":false,"markDone":false}}""",
    )

    private fun run(vararg steps: StepView, phase: String = "running"): RecipeRunView = coreJson.decodeFromString(
        RecipeRunView.serializer(),
        """{"runId":"run:1","recipeId":"recipe:a","recipeName":"Sample","phase":"$phase","page":"manual","steps":[],"current":"${steps.first { it.status == StepStatus.Current }.id}",
           "clock":{"elapsedMs":0,"atMs":0,"running":false},"holds":{"de1Awake":true,"saver":true,"screen":true,"keepAlive":true,"flashBlocked":true,"reloadWaits":false}}""",
    ).copy(steps = steps.toList())

    private fun weight(g: Float, mode: TargetMode = TargetMode.Total) = WeightRule(mode, g, DeviceRole.CupScale)
    private fun byWeight(g: Float) = StepEnd(EndRule.Weight(EndRuleWeightInner(weight(g))), holdsForTap = false)
    private fun byTimer(s: Int, stop: WeightRule? = null, holds: Boolean = false) = StepEnd(EndRule.Timer(EndRuleTimerInner(s.toUInt())), stopPouring = stop, holdsForTap = holds)
    private fun LeadCard.says() = lines.map { it.text }
    private fun LeadFigure.words() = "$number $unit ${of.orEmpty()}".trim()

    @Test fun `a step by weight counts what was added since it began, and moves on by itself`() {
        val pour = step("Pour", "pour", "current").copy(ends = byWeight(250f), weighsFromG = 512f)
        val card = handLead(run(pour, step("Stir", "stir")).copy(waitsForNext = false), pour, RunLead.Weight, 0, HandFacts(readingG = 692f, flowGPerS = 4.2f))
        assertEquals("180 g of 250 g", card.figure?.words())
        assertEquals(LeadBar(0.72f, LeadMeasure.Weight), card.bar)
        assertEquals("Step 1 of 2", card.eyebrow)
        assertEquals(listOf("4.2 g/s · moves on by itself at 250 g"), card.says())
        // The flow ticks, so its line isn't read out.
        assertEquals(listOf(false), card.lines.map { it.spoken })
        val ice = step("Add ice", "add", "current").copy(ends = byWeight(100f), weighsFromG = 0f)
        val add = handLead(run(ice, step("Shot", "shot", group = "machine")).copy(waitsForNext = false), ice, RunLead.Weight, 0, HandFacts(readingG = 62f, flowGPerS = 4.2f))
        assertEquals(listOf("Moves on by itself at 100 g.", "Then: Shot"), add.says())
        // A light target keeps its decimal; nothing goes below zero.
        val tea = pour.copy(ends = byWeight(3f), weighsFromG = 0f)
        assertEquals("1.4 g of 3 g", handLead(run(tea), tea, RunLead.Weight, 0, HandFacts(readingG = 1.42f)).figure?.words())
        assertEquals("0 g of 250 g", handLead(run(pour), pour, RunLead.Weight, 0, HandFacts(readingG = 500f)).figure?.words())
    }

    @Test fun `with no reading to trust, a step by weight shows its target and asks for Next`() {
        val pour = step("Pour", "pour", "current").copy(ends = byWeight(250f))
        val view = run(pour).copy(waitsForNext = true)
        for ((f, line) in listOf(
            HandFacts() to "No scale connected. Tap Next when it’s in.",
            HandFacts(readingG = 90f, scaleUp = true) to "The scale is gone. Tap Next when it’s in.",
            // A remote that can only look isn't told to tap.
            HandFacts(canTap = false) to "No scale connected.",
        )) {
            val card = handLead(view, pour, RunLead.Instruction, 0, f)
            assertEquals("250 g in total", card.figure?.words())
            assertNull(card.bar)
            assertEquals(listOf(line), card.says())
            assertEquals(f.scaleUp, card.lines.single().tone == LeadLine.Tone.Warn)
        }
        // The core's note on the scale says it already.
        val noted = view.copy(scaleNote = RunScaleNote(RunScaleNoteKind.Lost, "Scale lost at 96 g."))
        assertEquals(listOf("Tap Next when it’s in."), handLead(noted, pour, RunLead.Instruction, 0, HandFacts()).says())
    }

    @Test fun `a timed step counts down in whole seconds, and says whether it moves on`() {
        val bloom = step("Bloom", "bloom", "current").copy(ends = byTimer(45, weight(50f)))
        val at = { ms: Long -> StepClock(remainingMs = ms, atMs = 0, running = true, counts = ClockCounts.Down) }
        val view = run(bloom).copy(waitsForNext = false, stepClock = at(38_400))
        val card = handLead(view, bloom, RunLead.Time, 0, HandFacts())
        assertEquals("0:39 left of 0:45", card.figure?.let { "${it.number} ${it.of}" })
        assertEquals(LeadMeasure.Time, card.bar?.measure)
        assertEquals("Bloom" to "Pour", card.eyebrow to card.title)
        assertEquals(listOf("Pour to 50 g.", "Moves on by itself."), card.says())
        assertEquals("0:00", handLead(view, bloom, RunLead.Time, 99_000, HandFacts()).figure?.number)
        val met = handLead(view, bloom.copy(targetMet = true), RunLead.Time, 0, HandFacts())
        assertEquals("Wait" to listOf("50 g is in. Stop pouring."), met.title to met.says())
        // One that waits for a tap says so once its time is up.
        val steep = step("Steep", "steep", "current").copy(ends = byTimer(45, holds = true))
        val leaves = step("Remove the leaves", "instruction")
        val held = run(steep, leaves).copy(waitsForNext = false, stepClock = at(38_400))
        assertEquals(listOf("Crema tells you when it’s done.", "Then: Remove the leaves"), handLead(held, steep, RunLead.Time, 0, HandFacts()).says())
        assertEquals(listOf("Tap Next when you’re ready.", "Then: Remove the leaves"), handLead(held.copy(waitsForNext = true), steep, RunLead.Time, 0, HandFacts()).says())
    }

    @Test fun `a timed pour short of its weight at 0 00 waits for Next, whatever its clock says`() {
        val pour = step("Pour", "pour", "current").copy(ends = byTimer(30, weight(250f)), weighsFromG = 0f)
        val zero = StepClock(remainingMs = 0, atMs = 0, running = false, counts = ClockCounts.Down)
        val card = handLead(run(pour).copy(waitsForNext = true, stepClock = zero), pour, RunLead.Weight, 0, HandFacts(readingG = 180f, flowGPerS = 0f))
        assertEquals(listOf("0.0 g/s", "Tap Next when it’s in."), card.says())
        assertTrue(card.lines.last().spoken)
        val before = handLead(run(pour).copy(waitsForNext = false, stepClock = zero.copy(remainingMs = 20_000)), pour, RunLead.Weight, 0, HandFacts(readingG = 180f, flowGPerS = 9f))
        assertEquals(listOf("9.0 g/s · 0:20 left"), before.says())
    }

    @Test fun `each kind of step says its own words`() {
        fun card(s: StepView, clock: StepClock? = null, lead: RunLead = RunLead.Instruction) = handLead(run(s).copy(waitsForNext = true, stepClock = clock), s, lead, 0, HandFacts())
        val up = StepClock(remainingMs = 52_000, atMs = 0, running = true, counts = ClockCounts.Up)
        val drains = card(step("Drawdown", "drawdown", "current").copy(ends = StepEnd(EndRule.Tap, holdsForTap = true, expectedS = 60u)), up, RunLead.Time)
        assertEquals(listOf("Drawdown", "Let it drain", "0:52 usually about 1:00", "Tap Next when it has drained."), listOf(drains.eyebrow, drains.title, "${drains.figure?.number} ${drains.figure?.of}", drains.says().single()))
        assertEquals("Last step. Tap Next when you’ve finished.", card(step("Press", "press", "current")).says().single())
        assertEquals("Last step. Tap Next when you’ve done it.", card(step("Stir", "stir", "current")).says().single())
        val second = step("Second", "pour", "current").copy(ends = byWeight(250f), weighsFromG = 0f)
        val view = run(step("First", "pour", "done"), second, step("Third", "pour"))
        assertEquals("Pour 2 of 3", handLead(view, second, RunLead.Weight, 0, HandFacts(readingG = 1f)).eyebrow)
    }

    @Test fun `an instruction has no number, and a pause says so`() {
        val ice = step("Fill the glass with ice", "instruction", "current")
        val card = handLead(run(ice).copy(waitsForNext = true), ice, RunLead.Instruction, 0, HandFacts())
        assertEquals("Waiting for you" to "Fill the glass with ice", card.eyebrow to card.title)
        assertNull(card.figure)
        assertEquals(listOf("Last step. Tap Next when you’ve done it."), card.says())
        val paused = pausedLead(card, hub = null)
        assertEquals("Paused" to "Fill the glass with ice", paused.eyebrow to paused.title)
        assertEquals(listOf(LeadLine("Tap Resume to go on.", spoken = true)), paused.lines)
        // A remote has no Resume.
        val there = pausedLead(card, hub = "Kitchen tablet")
        assertEquals("Paused on Kitchen tablet" to "Fill the glass with ice", there.eyebrow to there.title)
        assertTrue(there.lines.isEmpty())
    }

    @Test fun `an older hub's run leads with what its view tells, never a weight with no zero`() {
        val pour = step("Pour", "pour", "current").copy(ends = byWeight(250f))
        assertEquals(RunLead.Instruction, leadOf(run(pour), MachineState.Idle))
        assertEquals(RunLead.Water, leadOf(run(pour), MachineState.HotWater))
        assertEquals(RunLead.Time, leadOf(run(pour.copy(ends = byTimer(30))), MachineState.Idle))
        assertEquals(RunLead.Shot, leadOf(run(step("Shot", "shot", "current", "machine")), MachineState.Idle))
        assertNull(leadOf(run(pour, phase = "armed"), MachineState.Idle))
        // The core's own word wins.
        assertEquals(RunLead.Weight, leadOf(run(pour).copy(lead = RunLead.Weight), MachineState.HotWater))
    }

    @Test fun `hot water is measured, estimated or only timed, and says which`() {
        fun lead(p: WaterPourView?, asked: coffee.crema.core.HotWaterTarget? = null) = waterRunLead(waterPourText(p, asked, 12_300, "g", "ml"), "90 °C")
        val scale = lead(WaterPourView(targetG = 165f, addedG = 61.7f, source = WaterPourSource.Scale))
        assertEquals("62 g of 165 g", scale.figure?.words())
        assertEquals(false, scale.figure?.about)
        assertEquals("12 s · 90 °C", scale.meta)
        assertTrue(scale.lines.isEmpty())
        val estimate = lead(WaterPourView(targetG = 165f, addedG = 61.7f, source = WaterPourSource.Estimate))
        assertEquals(true, estimate.figure?.about)
        assertTrue(estimate.lines.isEmpty(), "with no scale an estimate is what to expect")
        val lost = lead(WaterPourView(targetG = 165f, addedG = 61.7f, source = WaterPourSource.Estimate, status = WaterPourStatus.EstimatedStop))
        assertEquals(LeadLine.Tone.Warn, lost.lines.single().tone)
        val timed = lead(WaterPourView(targetS = 30f, addedG = 61.7f, source = WaterPourSource.Estimate))
        assertEquals("12  / 30 s", timed.figure?.words())
        assertEquals("about 62 g · 90 °C", timed.meta)
        assertTrue(timed.lines.isEmpty())
        // No amount known yet: what was asked for, and no bar to fill.
        val none = lead(WaterPourView(targetG = 165f))
        assertEquals("165 g", none.figure?.words())
        assertNull(none.bar)
    }

    @Test fun `past its target a pour's bar is full and its number honest`() {
        val t = waterPourText(WaterPourView(targetG = 165f, addedG = 171f, source = WaterPourSource.Scale), null, 30_000, "g", "ml")
        assertEquals("171 / 165 g", t.short)
        assertEquals(1f, t.fraction)
        assertEquals("165 g", waterPourText(WaterPourView(targetG = 165f, addedG = Float.NaN), null, 0, "g", "ml").short, "no number from a broken one")
    }

    private val steam = step("Steam", "steam", "current", "machine")
    private fun milk(milkG: Float? = null, seconds: Float? = 28f, source: SteamTimeSource = SteamTimeSource.Weighed, notSet: SteamNotSet? = null) =
        SteamStepView(stepId = "Steam", milkG = milkG, time = SteamStepTime(seconds = seconds, source = source, notSet = notSet, finishC = 60f), onDe1 = true)
    private val asks = StepDetailSteamInner(milkG = 130f, milkFinishC = 60f)

    @Test fun `a Steam step shows the milk to add, then its time, or why none is set`() {
        val weigh = steamWaitLead(SteamStepCard(SteamStepCard.Kind.Weigh, "Add 130 g milk", "Small jug"), milk(), asks, 91f, null, false, "g")
        assertEquals("91 g of 130 g milk", weigh.figure?.words())
        assertEquals(0.7f, assertNotNull(weigh.bar).fraction, 0.001f)
        val set = steamWaitLead(SteamStepCard(SteamStepCard.Kind.Set, "Steam set · 28 s", "128 g milk in Small jug", ready = true), milk(milkG = 128f), asks, null, null, false, "g")
        assertEquals("28 s for 128 g milk", set.figure?.words())
        assertEquals("Wand in the milk, then start steam", set.title)
        val head = steamWaitLead(SteamStepCard(SteamStepCard.Kind.Set, "", ready = true), milk(milkG = 128f), asks, null, null, true, "g")
        assertEquals("Tap Start, then press Steam on the group head", head.title)
        val asked = steamWaitLead(SteamStepCard(SteamStepCard.Kind.Set, "", ready = true), milk(milkG = 128f), asks, null, null, true, "g", asked = true)
        assertEquals("Press Steam on the group head", asked.title)
        val notSet = steamWaitLead(SteamStepCard(SteamStepCard.Kind.NotSet, "Steam time not set", "1.2 ml/s isn’t calibrated.", calibrate = true, ready = true, reason = "1.2 ml/s isn’t calibrated."), milk(seconds = null, notSet = SteamNotSet.FlowNotCalibrated), asks, null, null, false, "g")
        assertNull(notSet.figure)
        assertEquals("Steam time not set. 1.2 ml/s isn’t calibrated.", notSet.says().single())
        assertTrue(notSet.lines.single().calibrate)
        assertEquals("Wand in the milk, then start steam", notSet.title, "it can still steam")
    }

    @Test fun `why steam isn't ready leads, not the press`() {
        fun lead(notSet: SteamNotSet, asked: Boolean = false): LeadCard {
            val s = milk(milkG = 20f, notSet = notSet, source = SteamTimeSource.Machine)
            return steamWaitLead(steamStepCard(s, asks, SteamStepFacts("Small jug", scale = true, fromMilk = true)), s, asks, null, null, false, "g", asked)
        }
        assertEquals("20 g milk is too little", lead(SteamNotSet.TooLittle).title)
        assertEquals(listOf(LeadLine("Steam time not set.", LeadLine.Tone.Warn, spoken = true)), lead(SteamNotSet.TooLittle).lines)
        assertEquals("20 g is more than Small jug holds", lead(SteamNotSet.OverCapacity).title)
        val off = lead(SteamNotSet.SteamOff)
        assertEquals("Steam is off" to null, off.title to off.figure)
        val asked = lead(SteamNotSet.TooLittle, asked = true)
        assertEquals("Wand in the milk, then start steam" to listOf("Steam time not set. 20 g milk is too little."), asked.title to asked.says())
    }

    @Test fun `with a milk probe, the step names the probe's stop once the milk is in`() {
        val plan = ProbePlan("60 °C", "5 °C", "timer backstop at 44 s")
        val weigh = steamWaitLead(SteamStepCard(SteamStepCard.Kind.Weigh, "Add 130 g milk"), milk(), asks, 10f, plan, false, "g")
        assertTrue(weigh.says().none { "backstop" in it })
        val set = steamWaitLead(SteamStepCard(SteamStepCard.Kind.Set, "", ready = true), milk(milkG = 128f), asks, null, plan, false, "g")
        assertEquals("60 °C stops the steam", set.figure?.words())
        assertEquals(LeadLine("Milk 5 °C · timer backstop at 44 s", alpha = true), set.lines.last())
        val notSet = steamWaitLead(SteamStepCard(SteamStepCard.Kind.NotSet, "Steam time not set", "Not calibrated.", ready = true), milk(seconds = null), asks, null, plan, false, "g")
        assertEquals("Milk 5 °C · the probe stops it at 60 °C", notSet.says().last())
    }

    @Test fun `steam only the group head stops says so, and a puffing wand asks for the jug away`() {
        val run = SteamRunView(stopsAtS = 34f, milkG = 142f, appStop = false, canStopSooner = false, puffing = false)
        val card = steamRunLead(run, 12_900, null, "g")
        assertEquals("12 s of 34 s", card.figure?.words())
        assertEquals(listOf("142 g milk", "Stop at the group head."), card.says())
        assertEquals("142 g milk in Small jug", steamRunLead(run, 12_900, null, "g", "Small jug").says().first())
        assertEquals("Lift the jug away", steamRunLead(run.copy(puffing = true), 30_000, null, "g").title)
    }

    @Test fun `a row shows what a step asks for, then only what was recorded`() {
        val water = step("Water", "water", group = "machine").copy(
            primary = "× 3 the shot · 108 g", waterG = 108f, detail = StepDetail.Water(StepDetailWaterInner(WaterMode.TimesShot, 3f, tempC = 90f)),
        )
        assertEquals("108 g", water.amount("g"))
        assertEquals("3 × the shot · 90 °C", water.under(null, "C"))
        val foamy = steam.copy(primary = "200 g milk", detail = StepDetail.Steam(StepDetailSteamInner(milkG = 200f, milkFinishC = 60f, texture = Texture.Foamy)))
        assertEquals("200 g" to "Oat · Small jug · foamy", foamy.amount("g") to foamy.under("Oat · Small jug", "C"))
        assertEquals("foamy", foamy.under(null, "C"))
        val shot = step("Shot", "shot", "done", "machine").copy(primary = "18 → 36 g")
        assertEquals("18 → 36 g", shot.amount("g"))
        assertEquals(StepRecord("36.2 g", "28 s"), shot.copy(result = StepResult(36.2f, 28.4f)).record("g"))
        // Nothing recorded: nothing, never the target again.
        assertEquals(StepRecord(null, null), shot.record("g"))
        assertEquals(StepRecord("0:45", null), step("Bloom", "bloom", "done").copy(result = StepResult(seconds = 45f)).record("g"))
        assertEquals(StepKindName.Bloom, step("Bloom", "bloom").kind)
    }

    @Test fun `a machine step that waits names the button that starts it`() {
        val shot = step("Shot", "shot", "current", "machine").copy(primary = "18 → 36 g", secondary = "Sample profile")
        assertEquals("Start the shot", shotWaitLead(shot, StartPolicy.AppStart).title)
        assertEquals("Tap Start, then press Espresso on the group head", shotWaitLead(shot, StartPolicy.GroupHeadOnly).title)
        assertEquals("Press Espresso on the group head", shotWaitLead(shot, StartPolicy.GroupHeadOnly, asked = true).title)
        assertEquals(listOf("18 → 36 g · Sample profile"), shotWaitLead(shot, StartPolicy.AppStart).says())
    }

    @Test fun `a DE1 that starts water right after a shot asks for the cup first`() {
        val water = step("Water", "water", "current", "machine").copy(primary = "108 g", waterG = 108f)
        fun lead(asked: Boolean = false, canStart: Boolean = true, policy: StartPolicy = StartPolicy.GroupHeadOnly, after: Boolean = true) =
            waterWaitLead(water, policy, "g", "C", asked = asked, canStart = canStart, startsAfterShot = after)
        assertEquals("Put the cup under the spout, then tap Start", lead().title)
        assertEquals(listOf("Right after a shot the water starts at once. Later, press Water on the group head too."), lead().says())
        assertEquals("Starting the hot water", lead(asked = true).title)
        assertEquals(listOf("If it doesn’t start, press Water on the group head."), lead(asked = true).says())
        // As before on older firmware, and where this device can't start it.
        assertEquals("Tap Start, then press Water on the group head", lead(after = false).title)
        assertEquals("Press Water on the group head", lead(canStart = false).title)
        assertEquals("Start the hot water", lead(policy = StartPolicy.AppStart).title)
    }
}
