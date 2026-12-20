package coffee.crema.ui

import coffee.crema.core.Container
import coffee.crema.core.StepDetailSteamInner
import coffee.crema.core.SteamNotSet
import coffee.crema.core.SteamStepOptions
import coffee.crema.core.SteamStepTime
import coffee.crema.core.SteamStepView
import coffee.crema.core.SteamTimeSource
import coffee.crema.core.recipeCall

/**
 * The words of a recipe's Steam step (#856), as drawn in
 * `planning/designs/steam-step/steam-step.html` and shared with web's
 * `steam/copy.ts`.
 */

/** What a Steam step offers, from the core: its milks, the milk it starts with and its shortest time. */
val steamStepOptions: SteamStepOptions by lazy { coreJson.decodeFromString(SteamStepOptions.serializer(), recipeCall("steam_step_options", "{}")) }

/** A milk's name: one this Crema doesn't know reads as it is stored. */
fun milkName(milk: String?): String = with(steamStepOptions) {
    if (milk == null) milks.first().name else milks.firstOrNull { it.id == milk }?.name ?: milk
}

/** Whether the calibration gives a step its time, for its milk. */
val SteamStepTime.byMilk: Boolean get() = source == SteamTimeSource.Weighed || source == SteamTimeSource.Planned

/** "Oat · Small jug": the second line of a Steam step by milk. */
fun stepMilkLine(d: StepDetailSteamInner, jug: String?): String? =
    if (d.milkG == null) null else listOfNotNull(milkName(d.milk), jug).joinToString(" · ")

/** The editor's line under a Steam step: its milk, finish and jug, and where its time comes from. */
fun stepEditLine(d: StepDetailSteamInner, time: SteamStepTime?, jug: String?, tempUnit: String): String? {
    val seconds = time?.seconds?.let(::steamSeconds)
    val from = when {
        time == null || seconds == null -> null
        time.byMilk -> "≈ $seconds from your calibration"
        time.source == SteamTimeSource.Machine -> "$seconds, the machine’s"
        // A step for a time has its seconds as its number already.
        else -> seconds.takeIf { d.milkG != null }
    }
    return listOfNotNull(
        milkName(d.milk).takeIf { d.milkG != null },
        d.finishC?.takeIf { d.milkG != null }?.let { "finish ${finishText(it, tempUnit)}" },
        jug.takeIf { d.milkG != null },
        from,
        d.steamTempC?.let { "heater ${formatTempCompact(it, tempUnit)}" },
    ).joinToString(" · ").ifEmpty { null }
}

/** Why a step's milk sets no time, for the editor; null when it does or that isn't known. */
fun stepReason(d: StepDetailSteamInner, time: SteamStepTime, jug: String?, flowMlS: Float?, unit: String): SteamLine? {
    val milk = milkText(d.milkG, unit)
    val instead = "It steams for this time instead."
    return when (time.notSet) {
        null, SteamNotSet.SteamOff -> time.neededS?.let { SteamLine(neededText(d.milkG, it, unit), SteamLine.Tone.Warn) }
        SteamNotSet.TooLittle -> SteamLine("$milk milk is too little to set a time. $instead")
        SteamNotSet.OverCapacity -> SteamLine("$milk is more than ${jug ?: "the jug"} holds, so the milk won’t set a time. $instead", SteamLine.Tone.Warn)
        SteamNotSet.NotCalibrated -> SteamLine("Not calibrated, so the milk can’t set the time yet. $instead", calibrate = true)
        SteamNotSet.FlowNotCalibrated -> SteamLine("${flowText(flowMlS)} isn’t calibrated. $instead", calibrate = true)
    }
}

/** "226 g empty · holds 350 g" under a jug's name in a recipe, or what naming none means. */
fun jugSub(jug: Container?, unit: String): String =
    if (jug == null) "Whichever one is on the scale"
    else listOfNotNull("${milkText(jug.emptyG, unit)} empty", jug.capacityG?.let { "holds ${milkText(it, unit)}" }).joinToString(" · ")

/** The runner's card for the Steam step that is current, before it steams. */
data class SteamStepCard(
    val kind: Kind,
    val title: String,
    val sub: String? = null,
    /** "Calibrate" follows the line. */
    val calibrate: Boolean = false,
    /** The milk is in: the wand next. */
    val ready: Boolean = false,
) {
    /** Pouring the milk, its time set, none set from the milk, or a step for a time. */
    enum class Kind { Weigh, Set, NotSet, Time }
}

/** What [steamStepCard] needs beside the step. */
data class SteamStepFacts(
    /** The jug the milk was weighed in, else the step's. */
    val jug: String?,
    /** A scale is connected: milk is weighed on either. */
    val scale: Boolean,
    /** "Steam from milk weight": off, no milk is weighed. */
    val fromMilk: Boolean,
    /** The steam heater while it is still warming, °C: what it reads, and its target. */
    val heater: Pair<Float, Float>? = null,
    val flowMlS: Float? = null,
    val unit: String = "g",
    val tempUnit: String = "C",
)

fun steamStepCard(step: SteamStepView, d: StepDetailSteamInner, f: SteamStepFacts): SteamStepCard {
    val time = step.time
    val planned = milkText(d.milkG, f.unit)
    val seconds = time.seconds?.let(::steamSeconds)
    val whose = if (time.source == SteamTimeSource.Machine) "the machine’s time" else "this recipe’s time"
    if (time.notSet != SteamNotSet.SteamOff && d.milkG != null && step.milkG == null && f.scale && f.fromMilk) {
        val heater = f.heater?.let { (c, target) -> "steam heater at ${formatTempCompact(c, f.tempUnit).substringBefore(' ')} of ${formatTempCompact(target, f.tempUnit)}" }
        return SteamStepCard(SteamStepCard.Kind.Weigh, "Add $planned milk", listOfNotNull(f.jug, heater).joinToString(" · ").ifEmpty { null })
    }
    if (time.notSet != null) {
        val note = SteamNote(step.milkG ?: d.milkG ?: 0f, f.jug, notSet = time.notSet, flowMlS = f.flowMlS)
        val stops = seconds?.takeIf { time.notSet != SteamNotSet.SteamOff }?.let { "It stops at $it, $whose." }
        return SteamStepCard(SteamStepCard.Kind.NotSet, note.title, listOfNotNull(note.reason(f.unit), stops).joinToString(" "), note.calibrate, ready = note.calibrate)
    }
    if (!time.byMilk) {
        val sub = if (d.milkG == null && time.source == SteamTimeSource.Step) "The recipe’s time." else "${whose.replaceFirstChar(Char::uppercase)}."
        return SteamStepCard(SteamStepCard.Kind.Time, seconds?.let { "Steam for $it" } ?: "Steam", sub, ready = true)
    }
    val milkG = step.milkG ?: d.milkG
    val needed = time.neededS
    val sub = when {
        needed != null -> neededText(milkG, needed, f.unit)
        step.milkG != null -> listOfNotNull("${milkText(milkG, f.unit)} milk", f.jug).joinToString(" in ")
        else -> "${if (f.scale) "Steam from milk weight is off" else "No scale"}, so ${if (step.onDe1) "it’s set" else "this is"} for the recipe’s $planned milk."
    }
    // "Set" only once the DE1 holds it.
    return if (step.onDe1) SteamStepCard(SteamStepCard.Kind.Set, "Steam set · $seconds", sub, ready = true)
    else SteamStepCard(SteamStepCard.Kind.Time, "Steam for $seconds", sub, ready = true)
}
