package coffee.crema.ui.brewlog

import coffee.crema.brew.formatClock
import coffee.crema.core.ClockCounts
import coffee.crema.core.EndRule
import coffee.crema.core.MachineSession
import coffee.crema.core.MachineState
import coffee.crema.core.RecipeRunView
import coffee.crema.core.RunLead
import coffee.crema.core.RunPhase
import coffee.crema.core.StartPolicy
import coffee.crema.core.StepDetail
import coffee.crema.core.StepDetailSteamInner
import coffee.crema.core.StepGroup
import coffee.crema.core.StepKindName
import coffee.crema.core.StepStatus
import coffee.crema.core.StepView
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
    /** Next can be tapped here. */
    val canTap: Boolean = true,
)

private const val TAP_NEXT = "Tap Next when you’ve done it."

/** Under this many grams a weight shows a decimal: 3.1 g of tea, 180 g of water. */
private const val FINE_G = 50f

/** A hand step's card: [lead] is Weight, Time or Instruction. */
internal fun handLead(view: RecipeRunView, step: StepView, lead: RunLead, now: Long, f: HandFacts): LeadCard {
    val paused = view.phase == RunPhase.Paused
    val at = view.steps.indexOfFirst { it.id == step.id }
    val rule: WeightRule? = (step.ends.rule as? EndRule.Weight)?.content?.weight ?: step.ends.stopPouring
    val byWeight = step.ends.rule is EndRule.Weight
    val waits = view.waitsForNext ?: (step.ends.rule is EndRule.Tap)
    val clock = view.stepClock
    val measured = f.readingG?.let { g -> step.weighsFromG?.let { g - it } }?.takeIf { it.isFinite() }?.coerceAtLeast(0f)
    val leftText = clock?.takeIf { it.counts == ClockCounts.Down }?.let { formatClock((stepClockAt(it, now) + 999) / 1000 * 1000) }
    val met = step.targetMet == true
    val lines = mutableListOf<LeadLine>()
    fun tapNext() { if (f.canTap && !paused) lines += moves(TAP_NEXT) }

    var figure: LeadFigure? = null
    var bar: LeadBar? = null
    if (lead == RunLead.Weight && rule != null && measured != null) {
        val fine = rule.g < FINE_G
        val m = if (f.unit == "oz" || fine) convertWeight(measured, f.unit) else coffee.crema.ui.Measurement(fmt("%.0f", measured), "g")
        figure = LeadFigure(m.value, m.unit, "of ${gramsText(rule.g, f.unit)}")
        bar = LeadBar(if (rule.g > 0f) (measured / rule.g).coerceIn(0f, 1f) else 0f, LeadMeasure.Weight)
        val flow = f.flowGPerS?.takeIf { it >= 0.1f }?.let { fmt("%.1f g/s", it) }
        val scale = "on the dose scale".takeIf { f.onDose }
        listOfNotNull(flow, scale, leftText?.let { "$it left" }).joinToString(" · ").takeIf { it.isNotEmpty() }?.let { lines += LeadLine(it.replaceFirstChar(Char::uppercase)) }
        when {
            waits -> tapNext()
            byWeight -> lines += moves("Moves on by itself at ${gramsText(rule.g, f.unit)}.")
            else -> lines += moves("Stop pouring at ${gramsText(rule.g, f.unit)}.")
        }
    } else if (lead == RunLead.Time && clock != null) {
        val ms = stepClockAt(clock, now)
        if (clock.counts == ClockCounts.Down) {
            val total = (step.ends.rule as? EndRule.Timer)?.content?.s?.toLong()?.times(1000)
            figure = LeadFigure(leftText!!, of = total?.let { "left of ${formatClock(it)}" } ?: "left")
            bar = total?.takeIf { it > 0 }?.let { LeadBar(((it - ms).toFloat() / it).coerceIn(0f, 1f), LeadMeasure.Time) }
        } else {
            val about = step.ends.expectedS?.toLong()?.times(1000)
            figure = LeadFigure(formatClock(ms), of = about?.let { "usually about ${formatClock(it)}" })
            bar = about?.takeIf { it > 0 }?.let { LeadBar((ms.toFloat() / it).coerceIn(0f, 1f), LeadMeasure.Time) }
        }
        if (met && rule != null) lines += moves("${gramsText(rule.g, f.unit)} is in. Stop pouring.")
        else if (rule != null) lines += moves("Pour ${toOrAdd(rule, f.unit)}.")
        when {
            waits -> tapNext()
            step.ends.holdsForTap -> lines += moves("Crema tells you when it’s done.")
            step.ends.rule is EndRule.Timer -> lines += moves("Moves on by itself.")
        }
    } else {
        // Nothing to trust on the scale: the amount asked for, never a reading.
        (step.target?.let { WeightRule(it.mode, it.g, it.on) } ?: rule)?.let {
            figure = LeadFigure(gramsText(it.g, f.unit).substringBefore(' '), gramsText(it.g, f.unit).substringAfter(' '), if (it.mode == TargetMode.Add) "to add" else "in total")
        }
        if (waits) tapNext()
    }
    val next = view.steps.drop(at + 1).firstOrNull { it.status == StepStatus.Pending }
    lines += LeadLine(if (next != null) "Then: ${next.label}" else "Last step.")
    return LeadCard(
        eyebrow = when {
            paused -> "Paused"
            figure == null -> "Waiting for you"
            else -> "Step ${at + 1} of ${view.steps.size}"
        },
        title = step.label,
        figure = figure,
        bar = bar,
        lines = lines,
    )
}

private fun toOrAdd(rule: WeightRule, unit: String) = (if (rule.mode == TargetMode.Total) "to " else "") + gramsText(rule.g, unit)

/** A flow the DE1 lost track of: it may have run, so the person says. */
internal fun lostLead(step: StepView): LeadCard =
    LeadCard(eyebrow = "Not confirmed", title = step.label, lines = listOfNotNull(step.note?.let { moves(it) }))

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
internal fun shotWaitLead(step: StepView, policy: StartPolicy): LeadCard = LeadCard(
    eyebrow = "Waiting for you",
    title = if (policy == StartPolicy.GroupHeadOnly) "Press Espresso on the group head" else "Start the shot",
    lines = listOfNotNull(listOfNotNull(step.amount("g"), step.secondary).joinToString(" · ").takeIf { it.isNotEmpty() }?.let { LeadLine(it) }),
)

/** A shot that runs with no Shot step to show it on. */
internal fun shotRunLead(elapsedMs: Long): LeadCard =
    LeadCard(eyebrow = "Shot", figure = LeadFigure(fmt("%.0f", floor(elapsedMs / 1000f)), "s"))

/** A Water step that waits for its start. */
internal fun waterWaitLead(step: StepView, policy: StartPolicy, unit: String, tempUnit: String): LeadCard {
    val temp = step.waterTemp(tempUnit)
    val amount = step.waterG?.let { gramsText(kotlin.math.round(it), unit) }
    return LeadCard(
        eyebrow = "Waiting for you",
        title = if (policy == StartPolicy.GroupHeadOnly) "Press Water on the group head" else "Start the hot water",
        figure = amount?.let { LeadFigure(it.substringBefore(' '), it.substringAfter(' '), temp?.let { t -> "at $t" }) },
        lines = if (amount != null) emptyList() else listOfNotNull(listOfNotNull(step.primary, temp).joinToString(" · ").takeIf { it.isNotEmpty() }?.let { LeadLine(it) }),
    )
}

/** Hot water running, [temp] what it was asked at. */
internal fun waterRunLead(text: WaterPourText, temp: String?): LeadCard = LeadCard(
    eyebrow = "Hot water",
    figure = LeadFigure(text.number, text.unit, text.of, text.about),
    bar = text.fraction?.let { LeadBar(it, LeadMeasure.Water) },
    meta = listOfNotNull(text.time, temp).joinToString(" · ").takeIf { it.isNotEmpty() },
    lines = listOfNotNull(
        text.beside?.let { LeadLine(it.replaceFirstChar(Char::uppercase)) },
        text.status?.let { LeadLine(it, LeadLine.Tone.Warn, spoken = true) },
    ),
)

/**
 * A Steam step before it steams (#856): the milk to pour, then the time set
 * for it, or why none is. [card] has the words Brew's steam cards share.
 */
internal fun steamWaitLead(step: StepView, card: SteamStepCard, s: SteamStepView, d: StepDetailSteamInner, milkG: Float?, plan: ProbePlan?, groupHead: Boolean, unit: String): LeadCard {
    if (card.kind == SteamStepCard.Kind.Weigh) {
        val target = stepMilkG(s, d) ?: 0f
        // No jug on a scale yet: what to pour, not a zero nobody weighed.
        val now = milkG?.coerceAtLeast(0f)
        val number = milkText(now ?: target, unit)
        return LeadCard(
            eyebrow = step.label,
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
        time.source == SteamTimeSource.Typed -> "set for this cup"
        time.source == SteamTimeSource.Machine -> "the machine’s time"
        time.byMilk && milk != null -> "for $milk milk"
        else -> "the recipe’s time"
    }
    val figure = when {
        probe != null -> LeadFigure(probe.stopsAt.substringBefore(' '), probe.stopsAt.substringAfter(' ', ""), "stops the steam")
        seconds != null && time.notSet != coffee.crema.core.SteamNotSet.SteamOff -> LeadFigure(seconds.substringBefore(' '), "s", whose)
        else -> null
    }
    // The figure says whose time it is; the line says where it was set, or why not.
    val set = card.kind == SteamStepCard.Kind.Set && s.milkG != null && time.neededS == null
    val sub = when {
        notSet -> LeadLine("${card.title}. ${card.sub.orEmpty()}".trim(), LeadLine.Tone.Warn, spoken = true, calibrate = card.calibrate)
        set -> LeadLine("Set on the DE1 from the milk weight.", spoken = true)
        time.byMilk -> card.sub?.let { LeadLine(it, spoken = true) }
        else -> null
    }
    val behind = plan?.let { LeadLine("Milk ${it.milk} · ${if (notSet) "the probe stops it at ${it.stopsAt}" else it.backstop}", alpha = true) }
    return LeadCard(
        eyebrow = "Waiting for you",
        title = if (groupHead) "Press Steam on the group head" else "Wand in the milk, then start steam",
        figure = figure,
        lines = listOfNotNull(sub, behind),
    )
}

/** Steam running, on its step or not. */
internal fun steamRunLead(run: SteamRunView, elapsedMs: Long, probe: ProbeRun?, unit: String): LeadCard {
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
            probe?.note?.let { LeadLine(it, LeadLine.Tone.Warn, spoken = true) } ?: run.milkG?.let { LeadLine("${milkText(it, unit)} milk") },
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
