package coffee.crema.ui

import coffee.crema.core.SteamMilkStatus
import coffee.crema.core.SteamNotSet
import coffee.crema.core.SteamRunView
import coffee.crema.core.SteamTopUp
import kotlin.math.roundToInt

/**
 * The words of steam from milk weight (#848), as drawn in
 * `planning/designs/steam/steam.html`. "Not set" always means the user's own
 * time stays on the DE1.
 */

/** Milk as its text: whole grams, or ounces. */
fun milkText(grams: Float?, unit: String): String =
    if (unit == "oz") formatWeight(grams, unit) else "${grams?.roundToInt() ?: "—"} g"

/** A steam time as its text: whole seconds. */
fun steamSeconds(seconds: Float): String = "${seconds.roundToInt()} s"

internal fun flowText(mlS: Float?): String = fmt("%.1f ml/s", mlS ?: 0f)

/** The line under the Steam card's stepper. */
data class SteamLine(
    val text: String,
    val tone: Tone = Tone.Quiet,
    /** "Calibrate" follows the text and opens the sheet. */
    val calibrate: Boolean = false,
) {
    enum class Tone { Quiet, Set, Warn }
}

/**
 * The Steam card's line for [steam], or null when there is nothing to say.
 * [jug] is the container on the scale; [steaming] tells a weigh that waits for
 * this steam to end from one whose write is on its way.
 */
fun steamLine(steam: SteamMilkUi, jug: String?, unit: String, steaming: Boolean, nowWallMs: Long): SteamLine? {
    val view = steam.view ?: return null
    val milk = milkText(view.milkG, unit)
    val needed = view.neededS
    if (needed != null && (view.status == SteamMilkStatus.Set || view.status == SteamMilkStatus.Waiting)) {
        return SteamLine(neededText(view.milkG, needed, unit), SteamLine.Tone.Warn)
    }
    return when (view.status) {
        SteamMilkStatus.Off, SteamMilkStatus.Recipe -> null
        SteamMilkStatus.SteamOff -> SteamLine("Steam is off, so nothing is set.")
        SteamMilkStatus.NoMilk -> view.appliedMilkG?.let { SteamLine("Set for ${milkText(it, unit)} milk${agoText(steam.appliedAtWallMs, nowWallMs)}") }
        SteamMilkStatus.Weighing -> SteamLine(if (view.milkG == null) "Weighing…" else "$milk milk · weighing…")
        SteamMilkStatus.TooLittle -> SteamLine("$milk milk is too little. Not set.")
        SteamMilkStatus.OverCapacity -> SteamLine("$milk is more than ${jug ?: "the jug"} holds. Not set.", SteamLine.Tone.Warn)
        SteamMilkStatus.NotCalibrated -> SteamLine("$milk milk", calibrate = true)
        SteamMilkStatus.FlowNotCalibrated -> SteamLine("${flowText(view.flowMlS)} isn’t calibrated", SteamLine.Tone.Warn, calibrate = true)
        SteamMilkStatus.Waiting -> SteamLine(if (steaming) "$milk milk · set after this steam" else "$milk milk")
        SteamMilkStatus.Set -> SteamLine("Set for ${milkText(view.appliedMilkG ?: view.milkG, unit)} milk", SteamLine.Tone.Set)
        SteamMilkStatus.Manual -> SteamLine("Typed. The next milk weigh sets it again.")
    }
}

/** ", 12 min ago" for a time set a minute or more before [now]; else nothing. */
internal fun agoText(at: Long?, now: Long): String {
    val minutes = ((now - (at ?: return "")) / 60_000).takeIf { it >= 1 } ?: return ""
    return if (minutes < 60) ", $minutes min ago" else ", ${minutes / 60} h ago"
}

/** Milk that needs longer than the DE1's longest steam time. */
internal fun neededText(milkG: Float?, neededS: Float, unit: String): String =
    "${milkText(milkG, unit)} milk needs ${steamSeconds(neededS)}. ${steamSeconds(QcSteam.MAX_TIME_S.toFloat())} is the most."

/** Brew's steam note: the time set for the milk, or why none was. */
data class SteamNote(
    val milkG: Float?,
    val jug: String? = null,
    val seconds: Float? = null,
    /** What the milk needs, when that is over the most the DE1 can do. */
    val neededS: Float? = null,
    /** Null: [seconds] is set. */
    val notSet: SteamNotSet? = null,
    val flowMlS: Float? = null,
) {
    val title get() = if (notSet == null) "Steam set · ${steamSeconds(seconds ?: 0f)}" else CoreCopy.steamNotCalibrated.title

    /** "Calibrate" follows the reason and opens the sheet. */
    val calibrate get() = notSet == SteamNotSet.NotCalibrated || notSet == SteamNotSet.FlowNotCalibrated

    fun reason(unit: String): String? = when (notSet) {
        null -> neededS?.let { neededText(milkG, it, unit) }
        SteamNotSet.SteamOff -> "Steam is off."
        SteamNotSet.TooLittle -> "${milkText(milkG, unit)} milk is too little."
        SteamNotSet.OverCapacity -> "${milkText(milkG, unit)} is more than ${jug ?: "the jug"} holds."
        SteamNotSet.NotCalibrated -> CoreCopy.steamNotCalibrated.sub
        SteamNotSet.FlowNotCalibrated -> "${flowText(flowMlS)} isn’t calibrated."
    }
}

/** "142 g milk · stops at 34 s", without the part that isn't known. */
fun SteamRunView.line(unit: String): String =
    listOfNotNull(milkG?.let { "${milkText(it, unit)} milk" }, stopsAtS?.let { "stops at ${steamSeconds(it)}" }).joinToString(" · ")
        .replaceFirstChar(Char::uppercase)

/** After a steam, for a minute: what it was, and Top up. */
data class SteamDone(
    val steamedS: Float,
    val milkG: Float? = null,
    val topUp: SteamTopUp = SteamTopUp.Offered,
    /** What a milk probe made of it (#857). */
    val probe: ProbeDone? = null,
) {
    val title: String get() = probe?.title ?: "Steamed ${steamSeconds(steamedS)}"
}
