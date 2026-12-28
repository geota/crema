package coffee.crema.ui.brewlog

import coffee.crema.brew.formatClock
import coffee.crema.core.ClockCounts
import coffee.crema.core.EndRule
import coffee.crema.core.MachineSession
import coffee.crema.core.MachineState
import coffee.crema.core.RecipeRunView
import coffee.crema.core.RunLead
import coffee.crema.core.RunPhase
import coffee.crema.core.RunScaleNoteKind
import coffee.crema.core.StartPolicy
import coffee.crema.core.StepDetail
import coffee.crema.core.StepDetailSteamInner
import coffee.crema.core.StepGroup
import coffee.crema.core.StepKindName
import coffee.crema.core.StepStatus
import coffee.crema.core.StepView
import coffee.crema.core.SteamNotSet
import coffee.crema.core.SteamRunView
import coffee.crema.core.SteamStepView
import coffee.crema.core.SteamTimeSource
import coffee.crema.core.TargetMode
import coffee.crema.core.WaterMode
import coffee.crema.core.WeightRule
import coffee.crema.ui.ProbePlan
import coffee.crema.ui.ProbeRun
import coffee.crema.ui.SteamStepCard
import coffee.crema.ui.WaterPourText
import coffee.crema.ui.behind
import coffee.crema.ui.byMilk
import coffee.crema.ui.convertWeight
import coffee.crema.ui.fmt
import coffee.crema.ui.formatTempCompact
import coffee.crema.ui.formatWeight
import coffee.crema.ui.milkText
import coffee.crema.ui.steamSeconds
import coffee.crema.ui.stepMilkG
import kotlin.math.floor

/*
 * What the lead card of a recipe says (recipe-brew-page.md section 3): what to
 * do now, how far along it is, and what makes it move on. The core decides
 * which measure leads (`RecipeRunView.lead`), the targets, the zero a weight
 * counts from and whether the step waits for Next; this turns them into words.
 */

/** The bar's measure, which gives it its colour. */
internal enum class LeadMeasure { Weight, Time, Water, Steam }

/** The big number: "about" [number] [unit], then [of] beside it. */
internal data class LeadFigure(val number: String, val unit: String = "", val of: String? = null, val about: Boolean = false)

internal data class LeadBar(val fraction: Float, val measure: LeadMeasure)

/** A line under the bar. [spoken]: read out as it appears; never for a line that ticks. */
internal data class LeadLine(
    val text: String,
    val tone: Tone = Tone.Quiet,
    val spoken: Boolean = false,
    /** "Calibrate" follows it. */
    val calibrate: Boolean = false,
    /** Carries the Alpha tag. */
    val alpha: Boolean = false,
) {
    enum class Tone { Quiet, Plain, Warn }
}

internal data class LeadCard(
    val eyebrow: String,
    val title: String? = null,
    val figure: LeadFigure? = null,
    val bar: LeadBar? = null,
    /** Across from the eyebrow: "12 s · 90 °C". */
    val meta: String? = null,
    val lines: List<LeadLine> = emptyList(),
    /** The title is the cue to stop at the machine now. */
    val stopNow: Boolean = false,
)

private fun moves(text: String) = LeadLine(text, spoken = true)

/** "250 g", "3.1 g": a trailing ".0" dropped, as the core writes them. */
internal fun gramsText(g: Float, unit: String): String = formatWeight(g, unit).replace(".0 g", " g")

/** What leads the card: the core's word, or for an older hub's run what its view tells. */
internal fun leadOf(view: RecipeRunView, state: MachineState?): RunLead? {
    view.lead?.let { return it }
    if (view.phase != RunPhase.Running && view.phase != RunPhase.Paused) return null
    val step = view.steps.firstOrNull { it.id == view.current } ?: return null
    return when {
        state == MachineState.Espresso -> RunLead.Shot
        state == MachineState.HotWater -> RunLead.Water
        state == MachineState.Steam -> RunLead.Steam
        step.status == StepStatus.Unconfirmed -> RunLead.Instruction
        step.kind == StepKindName.Shot -> RunLead.Shot
        step.kind == StepKindName.Water -> RunLead.Water
        step.kind == StepKindName.Steam -> RunLead.Steam
        step.ends.rule is EndRule.Timer || step.ends.expectedS != null -> RunLead.Time
        // No zero from this hub: the weight on the scale isn't what was added.
        else -> RunLead.Instruction
    }
}

/** What a hand step's card needs beside the run. */
internal data class HandFacts(
    /** The run's scale now, grams; null when it says nothing. */
    val readingG: Float? = null,
    val flowGPerS: Float? = null,
    /** The run weighs on the dose scale. */
    val onDose: Boolean = false,
    val unit: String = "g",
    /** That scale is connected. */
    val scaleUp: Boolean = false,
    /** Next can be tapped here. */
    val canTap: Boolean = true,
)

/** What ends a step that waits for Next. */
private fun nextWords(step: StepView): String = when (step.kind) {
    StepKindName.Add, StepKindName.Pour, StepKindName.Bloom -> "Tap Next when it’s in."
    StepKindName.Stir -> if (step.target != null) "Tap Next when it’s mixed in." else "Tap Next when you’ve done it."
    StepKindName.Press -> "Tap Next when you’ve finished."
    StepKindName.Drawdown -> "Tap Next when it has drained."
    StepKindName.Wait, StepKindName.Steep -> "Tap Next when you’re ready."
    else -> "Tap Next when you’ve done it."
}

/** "Pour 2 of 3", "Bloom", "Step 2 of 4". */
private fun place(view: RecipeRunView, step: StepView): String {
    val pours = view.steps.filter { it.kind == StepKindName.Pour }
    return when {
        step.kind == StepKindName.Bloom -> "Bloom"
        step.kind == StepKindName.Drawdown -> "Drawdown"
        step.kind == StepKindName.Pour && pours.size > 1 -> "Pour ${pours.indexOfFirst { it.id == step.id } + 1} of ${pours.size}"
        else -> "Step ${view.steps.indexOfFirst { it.id == step.id } + 1} of ${view.steps.size}"
    }
}

/** What [step] says to do: one with no name of its own says it with its words. [pouring]: its water is still to go in. */
internal fun stepTitle(step: StepView, pouring: Boolean = true): String = when {
    !step.labelIsDefault -> step.label
    step.kind == StepKindName.Bloom -> if (pouring) "Pour" else "Wait"
    step.kind == StepKindName.Drawdown -> "Let it drain"
    step.kind == StepKindName.Instruction -> step.body?.takeIf { it.isNotBlank() } ?: step.label
    else -> step.label
}

/** The step after [step], while it is still to come. */
private fun thenLine(view: RecipeRunView, step: StepView): LeadLine? =
    view.steps.getOrNull(view.steps.indexOfFirst { it.id == step.id } + 1)?.takeIf { it.status == StepStatus.Pending }?.let { LeadLine("Then: ${stepTitle(it)}") }

/** Up to this many grams a weight shows a decimal: 3.1 g of tea, 180 g of water. */
private const val FINE_G = 50f

/** A hand step's card: [lead] is Weight, Time or Instruction. */
internal fun handLead(view: RecipeRunView, step: StepView, lead: RunLead, now: Long, f: HandFacts): LeadCard {
    val rule: WeightRule? = step.target?.let { WeightRule(it.mode, it.g, it.on) } ?: (step.ends.rule as? EndRule.Weight)?.content?.weight ?: step.ends.stopPouring
    val asked = rule?.let { gramsText(it.g, f.unit) }
    // The core's word that it waits comes before the clock's: at 0:00 only Next moves it on.
    val waits = view.waitsForNext ?: (step.ends.rule is EndRule.Tap)
    val byItself = !step.ends.holdsForTap && step.ends.rule !is EndRule.Tap
    val clock = view.stepClock
    val measured = f.readingG?.let { g -> step.weighsFromG?.let { g - it } }?.takeIf { it.isFinite() }?.coerceAtLeast(0f)
    val leftText = clock?.takeIf { it.counts == ClockCounts.Down }?.let { formatClock((stepClockAt(it, now) + 999) / 1000 * 1000) }
    val then = thenLine(view, step)
    // One that can't tap Next here isn't told to.
    fun todo(before: String = "", warn: Boolean = false): LeadLine? = listOfNotNull(before.ifEmpty { null }, nextWords(step).takeIf { f.canTap })
        .joinToString(" ").ifEmpty { null }?.let { LeadLine(it, if (warn) LeadLine.Tone.Warn else LeadLine.Tone.Quiet, spoken = true) }

    if (lead == RunLead.Weight && rule != null && measured != null) {
        val m = if (f.unit == "oz" || rule.g <= FINE_G) convertWeight(measured, f.unit) else coffee.crema.ui.Measurement(fmt("%.0f", measured), "g")
        val pouring = step.kind == StepKindName.Pour || step.kind == StepKindName.Bloom
        val timed = leftText?.takeIf { !waits }?.let { "$it left" }
        val moves = "moves on by itself at $asked".takeIf { !waits && timed == null && byItself }
        // Its flow or its clock ticks, so it isn't read out.
        val ticks = listOfNotNull(
            f.flowGPerS?.takeIf { pouring && it.isFinite() }?.let { fmt("%.1f g/s", it.coerceAtLeast(0f)) },
            "on the dose scale".takeIf { f.onDose },
            timed,
            moves.takeIf { pouring },
        ).joinToString(" · ").ifEmpty { null }
        return LeadCard(
            eyebrow = place(view, step),
            title = stepTitle(step),
            figure = LeadFigure(m.value, m.unit, "of $asked"),
            bar = LeadBar(if (rule.g > 0f) (measured / rule.g).coerceIn(0f, 1f) else 0f, LeadMeasure.Weight),
            lines = listOfNotNull(
                ticks?.let { LeadLine(it.replaceFirstChar(Char::uppercase)) },
                if (waits) todo() else moves?.takeIf { !pouring }?.let { moves("${it.replaceFirstChar(Char::uppercase)}.") },
                then.takeIf { step.kind == StepKindName.Add },
            ),
        )
    }
    if (lead == RunLead.Time && clock != null) {
        val ms = stepClockAt(clock, now)
        val length = ((step.ends.rule as? EndRule.Timer)?.content?.s ?: step.ends.expectedS)?.toLong()?.times(1000)?.takeIf { it > 0 }
        // A Press is as long as it takes: its time is a guide, and counts up to it.
        val guide = if (step.ends.expectedS != null) "usually about" else "of about".takeIf { step.kind == StepKindName.Press && step.ends.holdsForTap }
        val done = if (clock.counts == ClockCounts.Down) (length ?: ms) - ms else ms
        val steeps = step.kind == StepKindName.Wait || step.kind == StepKindName.Steep
        val met = step.targetMet == true && asked != null
        // No scale says when its water is in: what to pour still shows.
        val pour = asked?.takeIf { step.targetMet != true && !waits }?.let { "Pour ${if (rule?.mode == TargetMode.Total) "to " else ""}$it." }
        return LeadCard(
            eyebrow = place(view, step),
            title = stepTitle(step, pouring = pour != null),
            figure = if (guide == null && leftText != null) LeadFigure(leftText, of = length?.let { "left of ${formatClock(it)}" } ?: "left")
            else LeadFigure(formatClock(done), of = length?.let { "${guide ?: "of"} ${formatClock(it)}" }),
            bar = length?.let { LeadBar((done.toFloat() / it).coerceIn(0f, 1f), LeadMeasure.Time) },
            lines = listOfNotNull(
                if (met) moves("$asked is in. Stop pouring.") else pour?.let { moves(it) },
                // Held for a tap with time left, it isn't waiting for Next yet.
                if (waits) todo() else if (met) null else moves(if (byItself && !steeps) "Moves on by itself." else "Crema tells you when it’s done."),
                then.takeIf { steeps },
            ),
        )
    }
    // Nothing to trust on the scale: the amount asked for, never a reading.
    if (rule != null && asked != null && step.targetMet != true) {
        val noted = view.scaleNote?.let { it.kind != RunScaleNoteKind.Back } == true
        return LeadCard(
            eyebrow = place(view, step),
            title = stepTitle(step),
            figure = LeadFigure(asked.substringBefore(' '), asked.substringAfter(' '), if (rule.mode == TargetMode.Add) "to add" else "in total"),
            lines = listOfNotNull(
                when {
                    // The core's own note says what became of the scale.
                    noted -> todo()
                    f.scaleUp || step.target?.weighedOn != null -> todo("The scale is gone.", warn = true)
                    else -> todo("No scale connected.")
                },
            ),
        )
    }
    val last = view.steps.lastOrNull()?.id == step.id
    return LeadCard(eyebrow = "Waiting for you", title = stepTitle(step), lines = listOfNotNull(todo(if (last) "Last step." else ""), then))
}

/** [card] while the run is paused and nothing runs: only Resume goes on, which on a remote is [hub]'s. */
internal fun pausedLead(card: LeadCard, hub: String?): LeadCard =
    if (hub == null) card.copy(eyebrow = "Paused", lines = listOf(moves("Tap Resume to go on.")))
    else card.copy(eyebrow = "Paused on $hub", lines = emptyList())

/** A flow the DE1 lost track of: it may have run, so the person says. */
internal fun lostLead(step: StepView): LeadCard =
    LeadCard(eyebrow = "Waiting for you", title = stepTitle(step), lines = listOfNotNull(step.note?.let { moves(it) }))

/**
 * What to do at a machine step whose DE1 starts only at its group head. It has
 * to be asked first: Start lights its button, and the press starts it.
 */
private fun pressTitle(name: String, asked: Boolean, canStart: Boolean): String =
    if (asked || !canStart) "Press $name on the group head" else "Tap Start, then press $name on the group head"

/** A start asked for that the DE1 hasn't begun. */
internal fun startingLead(what: MachineSession): LeadCard = LeadCard(
    eyebrow = "Starting",
    title = when (what) {
        MachineSession.Shot -> "Starting the shot"
        MachineSession.Steam -> "Starting the steam"
        MachineSession.Water -> "Starting the hot water"
    },
)

/** A Shot step that waits for its start. */
internal fun shotWaitLead(step: StepView, policy: StartPolicy, asked: Boolean = false, canStart: Boolean = true): LeadCard = LeadCard(
    eyebrow = "Waiting for you",
    title = if (policy == StartPolicy.GroupHeadOnly) pressTitle("Espresso", asked, canStart) else "Start the shot",
    lines = listOfNotNull(listOfNotNull(step.amount("g"), step.secondary).joinToString(" · ").takeIf { it.isNotEmpty() }?.let { LeadLine(it) }),
)

/** A shot that runs with no Shot step to show it on. */
internal fun shotRunLead(elapsedMs: Long): LeadCard =
    LeadCard(eyebrow = "Shot", figure = LeadFigure(fmt("%.0f", floor(elapsedMs / 1000f)), "s"))

/**
 * A Water step that waits for its start. [startsAfterShot]: this DE1 takes the
 * app's water right after a shot without the press at the group head, so the
 * cup has to be there before Start.
 */
internal fun waterWaitLead(step: StepView, policy: StartPolicy, unit: String, tempUnit: String, asked: Boolean = false, canStart: Boolean = true, startsAfterShot: Boolean = false): LeadCard {
    val temp = step.waterTemp(tempUnit)
    val amount = step.waterG?.let { gramsText(kotlin.math.round(it), unit) }
    val atOnce = startsAfterShot && canStart && policy == StartPolicy.GroupHeadOnly
    val how = if (!atOnce) null else if (asked) "If it doesn’t start, press Water on the group head." else "Right after a shot the water starts at once. Later, press Water on the group head too."
    return LeadCard(
        eyebrow = "Waiting for you",
        title = when {
            atOnce && asked -> "Starting the hot water"
            atOnce -> "Put the cup under the spout, then tap Start"
            policy == StartPolicy.GroupHeadOnly -> pressTitle("Water", asked, canStart)
            else -> "Start the hot water"
        },
        figure = amount?.let { LeadFigure(it.substringBefore(' '), it.substringAfter(' '), temp?.let { t -> "at $t" }) },
        lines = (if (amount != null) emptyList() else listOfNotNull(listOfNotNull(step.primary, temp).joinToString(" · ").takeIf { it.isNotEmpty() }?.let { LeadLine(it) })) + listOfNotNull(how?.let { LeadLine(it) }),
    )
}

/** Hot water running, [temp] what it was asked at. */
internal fun waterRunLead(text: WaterPourText, temp: String?): LeadCard = LeadCard(
    eyebrow = "Hot water",
    // Water for a time: "12 / 30 s", and what is in beside it.
    figure = if (text.time == null && text.target != null) LeadFigure(text.number, of = "/ ${text.target}") else LeadFigure(text.number, text.unit, text.of, text.about),
    bar = text.fraction?.let { LeadBar(it, LeadMeasure.Water) },
    meta = listOfNotNull(text.time ?: text.beside, temp).joinToString(" · ").takeIf { it.isNotEmpty() },
    lines = listOfNotNull(text.status?.let { LeadLine(it, LeadLine.Tone.Warn, spoken = true) }),
)

/** A Steam step before it steams, with nothing known of this cup's milk. */
internal fun steamStartLead(step: StepView, groupHead: Boolean, asked: Boolean, canStart: Boolean): LeadCard =
    LeadCard("Waiting for you", steamTitle(groupHead, asked, canStart), lines = listOfNotNull(step.primary?.let { LeadLine(it) }))

private fun steamTitle(groupHead: Boolean, asked: Boolean, canStart: Boolean) =
    if (groupHead) pressTitle("Steam", asked, canStart) else "Wand in the milk, then start steam"

/**
 * A Steam step before it steams (#856): the milk to pour, then the time set
 * for it. When it isn't ready (too little milk, say) the reason leads, not the
 * press; once steam is [asked] for, the press leads again with the reason
 * under it. [card] has the words Brew's steam cards share.
 */
internal fun steamWaitLead(
    card: SteamStepCard, s: SteamStepView, d: StepDetailSteamInner, milkG: Float?, plan: ProbePlan?, groupHead: Boolean, unit: String,
    asked: Boolean = false, canStart: Boolean = true,
): LeadCard {
    if (card.kind == SteamStepCard.Kind.Weigh) {
        val target = stepMilkG(s, d) ?: 0f
        // No jug on a scale yet: what to pour, not a zero nobody weighed.
        val now = milkG?.coerceAtLeast(0f)
        val number = milkText(now ?: target, unit)
        return LeadCard(
            eyebrow = "Steam milk",
            title = "Add milk to the jug",
            figure = LeadFigure(number.substringBefore(' '), number.substringAfter(' '), if (now != null) "of ${milkText(target, unit)} milk" else "milk"),
            bar = now?.takeIf { target > 0f }?.let { LeadBar((it / target).coerceIn(0f, 1f), LeadMeasure.Weight) },
            lines = listOfNotNull(card.sub?.let { LeadLine(it) }),
        )
    }
    val time = s.time
    val notSet = card.kind == SteamStepCard.Kind.NotSet
    val probe = plan?.takeIf { !notSet }
    val seconds = time.seconds?.let(::steamSeconds)
    val milk = (s.milkG ?: stepMilkG(s, d))?.let { milkText(it, unit) }
    val whose = when {
        time.source == SteamTimeSource.Typed -> "the time set for this cup"
        time.source == SteamTimeSource.Machine -> "the machine’s time"
        time.byMilk && milk != null -> "for $milk milk"
        else -> "this recipe’s time"
    }
    val figure = when {
        probe != null -> LeadFigure(probe.stopsAt.substringBefore(' '), probe.stopsAt.substringAfter(' ', ""), "stops the steam")
        seconds != null && time.notSet != SteamNotSet.SteamOff -> LeadFigure(seconds.substringBefore(' '), "s", whose)
        else -> null
    }
    // The figure says whose time it is; the line says where it was set, or why not.
    val set = card.kind == SteamStepCard.Kind.Set && s.milkG != null && time.neededS == null
    val why = card.reason?.removeSuffix(".")?.takeIf { notSet && !card.ready && !asked }
    val sub = when {
        why != null -> LeadLine("${card.title}.", LeadLine.Tone.Warn, spoken = true)
        notSet -> LeadLine(
            if (time.notSet == SteamNotSet.NotCalibrated) "Not set from the milk: steam isn’t calibrated yet." else listOfNotNull("${card.title}.", card.reason).joinToString(" "),
            LeadLine.Tone.Warn, spoken = true, calibrate = card.calibrate,
        )
        set -> LeadLine("Set on the DE1 from the milk weight.", spoken = true)
        time.byMilk -> card.sub?.let { LeadLine(it, spoken = true) }
        else -> null
    }
    val behind = plan?.let { LeadLine("Milk ${it.milk} · ${if (notSet) "the probe stops it at ${it.stopsAt}" else it.backstop}", alpha = true) }
    return LeadCard(
        eyebrow = "Waiting for you",
        title = why ?: steamTitle(groupHead, asked, canStart),
        figure = figure,
        lines = listOfNotNull(sub, behind),
    )
}

/** Steam running, on its step or not. */
internal fun steamRunLead(run: SteamRunView, elapsedMs: Long, probe: ProbeRun?, unit: String, jug: String? = null): LeadCard {
    if (run.puffing) return LeadCard(
        eyebrow = "Steaming",
        title = "Lift the jug away",
        lines = listOf(moves(if (run.appStop) "The wand puffs until you purge it." else "The wand puffs until you purge it at the group head.")),
    )
    val elapsedS = (elapsedMs / 1000f).coerceAtLeast(0f)
    val stopsAt = run.stopsAtS?.let(::steamSeconds)
    val lead = probe?.takeIf { it.leads }
    if (lead != null) {
        val figure = LeadFigure(lead.reading.substringBefore(' '), lead.reading.substringAfter(' ', ""), "of ${lead.to}")
        val bar = LeadBar(lead.fraction.coerceIn(0f, 1f), LeadMeasure.Steam)
        if (lead.stopNow) return LeadCard(
            eyebrow = "Steaming", title = "Stop now", figure = figure, bar = bar, stopNow = true,
            lines = listOf(LeadLine("${if (run.appStop) "Tap Stop." else "Stop at the group head."} If you don’t, the timer stops it${stopsAt?.let { " at $it" }.orEmpty()}.", LeadLine.Tone.Plain)),
        )
        return LeadCard(
            eyebrow = "Steaming", figure = figure, bar = bar,
            lines = listOfNotNull(
                lead.takeIf { !it.warn }?.let { LeadLine(it.behind(null, elapsedS, run.stopsAtS, run.appStop), alpha = true) },
                lead.sooner?.let { LeadLine(it) },
                lead.note?.let { LeadLine(it, if (lead.warn) LeadLine.Tone.Warn else LeadLine.Tone.Quiet, spoken = true) },
                (if (lead.firmware) "The Bengle stops itself. To stop sooner, use the group head." else "Crema says when. You stop it at the group head.")
                    .takeIf { !run.appStop }?.let { LeadLine(it, LeadLine.Tone.Plain, spoken = true) },
            ),
        )
    }
    return LeadCard(
        eyebrow = "Steaming",
        figure = LeadFigure(floor(elapsedS).toInt().toString(), "s", stopsAt?.let { "of $it" }),
        bar = run.stopsAtS?.takeIf { it > 0f }?.let { LeadBar((elapsedS / it).coerceIn(0f, 1f), LeadMeasure.Steam) },
        lines = listOfNotNull(
            probe?.note?.let { LeadLine(it, LeadLine.Tone.Warn, spoken = true) } ?: run.milkG?.let { LeadLine("${milkText(it, unit)} milk${jug?.let { j -> " in $j" }.orEmpty()}") },
            LeadLine("Stop at the group head.", LeadLine.Tone.Plain, spoken = true).takeIf { !run.appStop },
        ),
    )
}

// ── A step's row ──

private fun StepView.waterTemp(tempUnit: String): String? = (detail as? StepDetail.Water)?.content?.tempC?.let { formatTempCompact(it, tempUnit) }

/** What a step asks for, at the right of its row: "18 → 36 g", "108 g", "3:00". */
internal fun StepView.amount(unit: String): String? = when {
    kind == StepKindName.Shot -> primary?.removePrefix("→ ")
    kind == StepKindName.Water -> waterG?.let { gramsText(kotlin.math.round(it), unit) } ?: primary
    kind == StepKindName.Steam -> primary?.removeSuffix(" milk")
    group == StepGroup.Hand && target != null -> gramsText(target.g, unit)
    else -> primary
}

/** The line under a step's name before it has run; [milk]: "Oat · Small jug". */
internal fun StepView.under(milk: String?, tempUnit: String): String? = when (val d = detail) {
    is StepDetail.Water -> listOfNotNull(
        "${fmt("%.1f", d.content.value).removeSuffix(".0")} × the shot".takeIf { d.content.mode == WaterMode.TimesShot && waterG != null },
        waterTemp(tempUnit),
    ).joinToString(" · ").ifEmpty { null }
    is StepDetail.Steam -> listOfNotNull(milk, d.content.texture?.string).joinToString(" · ").ifEmpty { null }
    is StepDetail.Hand -> primary?.substringAfter(" · ", "")?.ifEmpty { null }.takeIf { target != null }
    else -> secondary
}

/** What a finished step's row shows: only what was recorded, never its target. */
internal data class StepRecord(val amount: String?, val under: String?)

internal fun StepView.record(unit: String): StepRecord {
    val milk = kind == StepKindName.Steam
    val g = result?.weightG?.takeIf { it.isFinite() }?.let { if (milk) milkText(it, unit) else gramsText(it, unit) }
    val t = result?.seconds?.takeIf { it.isFinite() && it >= 0f }?.let { if (group == StepGroup.Machine) steamSeconds(it) else formatClock((it * 1000).toLong()) }
    return if (g != null) StepRecord(g, t) else StepRecord(t, null)
}
