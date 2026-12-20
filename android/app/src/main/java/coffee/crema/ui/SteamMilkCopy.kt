package coffee.crema.ui

import coffee.crema.core.SteamMilkStatus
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

private fun flowText(mlS: Float?): String = fmt("%.1f ml/s", mlS ?: 0f)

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
    return when (view.status) {
        SteamMilkStatus.Off, SteamMilkStatus.Recipe -> null
        SteamMilkStatus.SteamOff -> SteamLine("Steam is off, so nothing is set.")
        SteamMilkStatus.NoMilk -> view.appliedMilkG?.let { SteamLine("Set for ${milkText(it, unit)} milk${agoText(steam.appliedAtWallMs, nowWallMs)}") }
        SteamMilkStatus.Weighing -> SteamLine("$milk milk · weighing…")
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

/** Why a milk weigh set no time. */
enum class SteamNotSet { SteamOff, TooLittle, OverCapacity, NotCalibrated, FlowNotCalibrated }

/** Brew's steam note: the time set for the milk, or why none was. */
data class SteamNote(
    val milkG: Float?,
    val jug: String? = null,
    val seconds: Float? = null,
    /** Null: [seconds] is set. */
    val notSet: SteamNotSet? = null,
    val flowMlS: Float? = null,
) {
    val title get() = if (notSet == null) "Steam set · ${steamSeconds(seconds ?: 0f)}" else "Steam time not set"

    /** "Calibrate" follows the reason and opens the sheet. */
    val calibrate get() = notSet == SteamNotSet.NotCalibrated || notSet == SteamNotSet.FlowNotCalibrated

    fun reason(unit: String): String? = when (notSet) {
        null -> null
        SteamNotSet.SteamOff -> "Steam is off."
        SteamNotSet.TooLittle -> "${milkText(milkG, unit)} milk is too little."
        SteamNotSet.OverCapacity -> "${milkText(milkG, unit)} is more than ${jug ?: "the jug"} holds."
        SteamNotSet.NotCalibrated -> "This DE1 isn’t calibrated."
        SteamNotSet.FlowNotCalibrated -> "${flowText(flowMlS)} isn’t calibrated."
    }
}

/** What the steaming card can do now. */
data class SteamRun(
    /** When steam stops, seconds. */
    val stopsAtS: Float,
    val milkG: Float? = null,
    /** Crema can stop this steam. False at a group head: no buttons. */
    val appStop: Boolean = true,
    val canStopSooner: Boolean = true,
    /** The timer ended: the wand puffs until it is purged. */
    val puffing: Boolean = false,
) {
    /** "142 g milk · stops at 34 s", without the milk when it wasn't weighed. */
    fun line(unit: String): String =
        listOfNotNull(milkG?.let { "${milkText(it, unit)} milk" }, "stops at ${steamSeconds(stopsAtS)}").joinToString(" · ")
            .replaceFirstChar(Char::uppercase)
}

/** After a steam, for a minute: what it was, and Top up. */
data class SteamDone(val steamedS: Float, val milkG: Float? = null, val topUp: TopUp = TopUp.Offered) {
    enum class TopUp { Offered, Waiting, Set }
}
