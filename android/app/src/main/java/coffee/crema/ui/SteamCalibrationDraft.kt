package coffee.crema.ui

import coffee.crema.core.CalibrationPoint
import coffee.crema.core.CalibrationSource
import coffee.crema.core.SteamMilkStatus
import coffee.crema.core.SteamStopRecord

/**
 * What the calibration sheet holds (#848, section 6). Milk follows the scale
 * and Time the steam the user stops, each until it is typed over. The milk
 * stays when the jug is lifted to steam it.
 */
data class SteamCalibrationDraft(
    /** When the sheet opened, wall-clock ms: an older stop isn't this steam. */
    val openedAtMs: Long,
    val milkTyped: String? = null,
    val milkWeighedG: Float? = null,
    val timeTyped: String? = null,
    val timeSteamedS: Float? = null,
    val finishC: Float = 60f,
) {
    /** The milk on the scale now: a steady weigh replaces the last one. */
    fun weighed(milkG: Float?, status: SteamMilkStatus): SteamCalibrationDraft =
        if (milkG == null || status == SteamMilkStatus.Weighing) this else copy(milkWeighedG = milkG)

    /** A steam that ended while the sheet is open. */
    fun steamed(stop: SteamStopRecord?): SteamCalibrationDraft =
        if (stop == null || stop.atMs < openedAtMs || stop.steamingS <= 0f) this else copy(timeSteamedS = stop.steamingS, timeTyped = null)

    /** The milk in grams: typed in [unit], or weighed. */
    fun milkG(unit: String): Float? = milkTyped?.let { typed -> number(typed)?.let { if (unit == "oz") coffee.crema.core.ozToGrams(it) else it } } ?: milkWeighedG.takeIf { milkTyped == null }

    val seconds: Float? get() = if (timeTyped != null) number(timeTyped) else timeSteamedS

    /** The point to save at [flowMlS], or null until every part is there. */
    fun point(flowMlS: Float?, unit: String, nowMs: Long): CalibrationPoint? {
        return CalibrationPoint(
            flowMlS = flowMlS ?: return null,
            milkG = milkG(unit)?.takeIf { it > 0f } ?: return null,
            seconds = seconds?.takeIf { it > 0f } ?: return null,
            finishC = finishC,
            atMs = nowMs,
            source = if (milkTyped == null && timeTyped == null) CalibrationSource.Guided else CalibrationSource.Typed,
        )
    }

    private fun number(text: String): Float? = text.trim().replace(',', '.').toFloatOrNull()?.takeIf { it.isFinite() }
}

/** The points at one flow, as a Settings row and its Edit list show them. */
data class SteamFlowRow(val flowMlS: Float, val points: List<CalibrationPoint>, val seconds: Float?)

/** "2 points · 142 g steams for 34 s". */
fun steamFlowSub(row: SteamFlowRow, milkG: Float?, unit: String): String {
    val count = if (row.points.size == 1) "1 point" else "${row.points.size} points"
    val example = if (milkG != null && row.seconds != null) " · ${milkText(milkG, unit)} steams for ${steamSeconds(row.seconds)}" else ""
    return count + example
}

/** "Add a flow"'s line: what Crema does between and outside the calibrated flows. */
fun addFlowSub(flows: List<Float>): String = when (flows.size) {
    0 -> "Steam a weighed jug once, and Crema works out the rest."
    1 -> fmt("Crema sets the time at %.1f ml/s only. At other flows it leaves your own time alone.", flows.first())
    else -> fmt("Crema works out flows between %.1f and %.1f ml/s. Outside them it leaves your own time alone.", flows.min(), flows.max())
}

/** "Steamed 19 Dec · ≈ 60 °C" under a point in the Edit list. */
fun pointSub(point: CalibrationPoint, tempUnit: String, date: (Long) -> String): String {
    val how = when (point.source) {
        CalibrationSource.Guided -> "Steamed"
        CalibrationSource.Typed -> "Typed"
        CalibrationSource.Learned -> "Learned"
    }
    return "${if (point.atMs > 0) "$how ${date(point.atMs)}" else how} · ${finishText(point.finishC, tempUnit)}"
}

/** "≈ 60 °C": a finish is the user's guess, so it always reads as about. */
fun finishText(finishC: Float, tempUnit: String): String = "≈ ${formatTempCompact(finishC, tempUnit)}"
