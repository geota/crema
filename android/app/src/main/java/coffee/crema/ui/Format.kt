package coffee.crema.ui

import java.util.Locale

import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color
import coffee.crema.beans.freshnessVerdict
import coffee.crema.ui.theme.CremaTheme
import coffee.crema.core.StopReason
import coffee.crema.core.barToPsi
import coffee.crema.core.brewRatio
import coffee.crema.core.celsiusToFahrenheit
import coffee.crema.core.gramsToOz
import coffee.crema.core.mlToFlOz
import coffee.crema.core.waterTankMl
import coffee.crema.core.waterTankPercent

/**
 * Locale-pinned `String.format` — ALL numeric display formatting must go
 * through this (review #33). Kotlin's bare `fmt("…", x)` uses the device
 * locale: on de/fr/es/tr devices `%.1f` renders a comma decimal ("36,0 g",
 * "1:2,4") diverging from the web shell, and `%d` can emit non-Latin
 * digits under some locales. `Locale.US` keeps every readout dot-decimal
 * and ASCII, matching web + the wire formats.
 */
fun fmt(pattern: String, vararg args: Any?): String = String.format(Locale.US, pattern, *args)

/**
 * Canonical brew-ratio label `1:N` with **one decimal** (e.g. `1:2.4`), or
 * `1:—` when the pair is undefined (non-positive dose, missing yield, or a
 * non-finite quotient).
 *
 * The number comes from core `brewRatio` (`de1_domain::brew_ratio`) — the same
 * implementation the web shell reaches through wasm (`$lib/utils/ratio`). One
 * formatter, one precision, one source of truth: no `%.1f`-vs-`%.2f` drift
 * between screens or shells.
 */
fun formatRatio(dose: Float?, yieldOut: Float?): String =
    // The core's one ratio label, shared with the hot-water ratio: a trailing
    // ".0" dropped (1:2, 1:2.4), 1:— when undefined.
    coffee.crema.core.ratioLabel(if (dose == null || yieldOut == null) null else brewRatio(dose, yieldOut))

/** [Double] overload for call sites holding `Double` dose/yield values. */
fun formatRatio(dose: Double?, yieldOut: Double?): String =
    formatRatio(dose?.toFloat(), yieldOut?.toFloat())

// ── Unit-aware display formatting (issue 44) ─────────────────────────────────
//
// Crema stores everything canonical — grams / °C / bar / ml. These convert a
// canonical reading to the user's chosen unit and format it, mirroring the web
// shell's `$lib/settings/format`. The arithmetic rides the core's UniFFI
// conversions (`de1_domain::units`), so the two shells share one set of
// constants — no Kotlin-side drift. Unit strings match the web vocabulary
// (`"g"`/`"oz"`, `"C"`/`"F"`, `"bar"`/`"psi"`, `"ml"`/`"floz"`).

/** Placeholder for a missing reading — matches the dashboards' em dash. */
private const val DASH = "—"

/** A formatted measurement split into its numeric string and unit label. */
data class Measurement(val value: String, val unit: String)

private fun Float.isPresentReading(): Boolean = isFinite()

/** Convert a weight (canonical grams) to the chosen unit (`"g"`/`"oz"`). The
 *  unit label stays honest even when the reading is missing. */
fun convertWeight(grams: Float?, unit: String): Measurement {
    val oz = unit == "oz"
    val label = if (oz) "oz" else "g"
    if (grams == null || !grams.isPresentReading()) return Measurement(DASH, label)
    return if (oz) Measurement(fmt("%.2f", gramsToOz(grams)), "oz")
    else Measurement(fmt("%.1f", grams), "g")
}

/** Convert a temperature (canonical °C) to the chosen unit (`"C"`/`"F"`). */
fun convertTemp(celsius: Float?, unit: String): Measurement {
    val f = unit == "F"
    val label = if (f) "°F" else "°C"
    if (celsius == null || !celsius.isPresentReading()) return Measurement(DASH, label)
    return if (f) Measurement(fmt("%.1f", celsiusToFahrenheit(celsius)), "°F")
    else Measurement(fmt("%.1f", celsius), "°C")
}

/** Convert a pressure (canonical bar) to the chosen unit (`"bar"`/`"psi"`). */
fun convertPressure(bar: Float?, unit: String): Measurement {
    val psi = unit == "psi"
    val label = if (psi) "psi" else "bar"
    if (bar == null || !bar.isPresentReading()) return Measurement(DASH, label)
    return if (psi) Measurement(fmt("%.0f", barToPsi(bar)), "psi")
    else Measurement(fmt("%.1f", bar), "bar")
}

/** Convert a volume (canonical ml) to the chosen unit (`"ml"`/`"floz"`). */
fun convertVolume(ml: Float?, unit: String): Measurement {
    val floz = unit == "floz"
    val label = if (floz) "fl oz" else "ml"
    if (ml == null || !ml.isPresentReading()) return Measurement(DASH, label)
    return if (floz) Measurement(fmt("%.1f", mlToFlOz(ml)), "fl oz")
    else Measurement(fmt("%.0f", ml), "ml")
}

/** Water-tank readout — the tank depth (mm, `Event.WaterLevel.level`, which
 *  already includes core's 5 mm sensor offset) rendered per the
 *  Settings → Display "Water tank" style: the tank volume in the chosen
 *  volume unit, or a percent of a typical full fill. Conversion happens in
 *  core (`water_tank_ml` / `water_tank_percent`) so every shell shares the
 *  de1app tank-geometry calibration (geota/crema#33 — this readout used to
 *  show the raw sensor mm, unlike web's ml). */
fun formatTankLevel(mm: Float?, waterLevelUnit: String, volumeUnit: String): Measurement {
    if (mm == null || !mm.isPresentReading()) {
        return Measurement(DASH, if (waterLevelUnit == "percent") "%" else volumeLabel(volumeUnit))
    }
    return if (waterLevelUnit == "percent") {
        Measurement(waterTankPercent(mm).toString(), "%")
    } else {
        convertVolume(waterTankMl(mm).toFloat(), volumeUnit)
    }
}

private fun volumeLabel(unit: String): String = if (unit == "floz") "fl oz" else "ml"

internal fun Measurement.joined(): String = if (unit.isNotEmpty()) "$value $unit" else value

/** Format a weight (canonical grams) as one string in the chosen unit, e.g. "18.0 g". */
fun formatWeight(grams: Float?, unit: String): String = convertWeight(grams, unit).joined()

/** Format a temperature (canonical °C) as one string in the chosen unit, e.g. "93.0 °C". */
fun formatTemp(celsius: Float?, unit: String): String = convertTemp(celsius, unit).joined()

/** Format a pressure (canonical bar) as one string in the chosen unit, e.g. "9.0 bar". */
fun formatPressure(bar: Float?, unit: String): String = convertPressure(bar, unit).joined()

/** The pour's averages (#299) as one line in the chosen units — "9.0 bar ·
 *  2.0 ml/s · 92.0°C", the head temperature left out when the shot has none —
 *  the web's wording. Null with no averages, so the detail shows nothing. */
fun pourAverageLine(averages: coffee.crema.core.PourAverages?, pressureUnit: String, tempUnit: String): String? {
    val a = averages ?: return null
    val parts = mutableListOf(convertPressure(a.pressure, pressureUnit).joined(), "${fmt("%.1f", a.flow)} ml/s")
    a.headTemp?.let { t -> convertTemp(t, tempUnit).let { parts += "${it.value}${it.unit}" } }
    return parts.joinToString(" · ")
}

/** The shot-detail line for the flow multiplier the shot ran with (#673):
 *  "Flow ×1.06", two decimals; null on a shot that didn't record it, so the
 *  detail shows nothing — the web's wording. */
fun flowMultiplierLine(multiplier: Float?): String? =
    multiplier?.takeIf { it.isFinite() && it > 0f }?.let { "Flow \u00d7${fmt("%.2f", it)}" }

/** Format a volume (canonical ml) as one string in the chosen unit, e.g. "250 ml". */
fun formatVolume(ml: Float?, unit: String): String = convertVolume(ml, unit).joined()

/**
 * One compact-relative "time ago" label, shared by both Android shells (issue 43):
 * `just now` / `5m ago` / `2h ago` / `6d ago` / `4w ago` / `3mo ago` / `2y ago`.
 *
 * Thresholds match the web `relativeLastUsed` (`$lib/profiles/model`) exactly, so a
 * given shot reads identically on web ShotRow, web Profiles, tablet History, and
 * phone History. [now] defaults to the wall clock; pass it for deterministic tests.
 */
fun relativeAgo(epochMs: Long, now: Long = System.currentTimeMillis()): String {
    val min = ((now - epochMs) / 60_000L).coerceAtLeast(0L)
    if (min < 1L) return "just now"
    if (min < 60L) return "${min}m ago"
    val hours = min / 60L
    if (hours < 24L) return "${hours}h ago"
    val days = hours / 24L
    if (days < 7L) return "${days}d ago"
    val weeks = days / 7L
    if (weeks < 5L) return "${weeks}w ago"
    val months = days / 30L
    if (months < 12L) return "${months}mo ago"
    return "${days / 365L}y ago"
}

/**
 * Band-aware freshness status colour for the bean dot — the single palette
 * shared by the Beans library, the Brew bean block, and the phone bean card
 * (was three byte-divergent copies). The verdict, and its roast-band rest
 * window, comes from core via [freshnessVerdict]; this only maps the verdict
 * to a hue. Frozen → icy blue; best → green; ok → amber; bad → muted red;
 * unknown (no roast date) → neutral.
 */
@Composable
fun freshnessColor(frozen: Boolean, level: Int?, days: Int?): Color {
    val c = CremaTheme.freshness
    return when (freshnessVerdict(frozen, level, days)) {
        "frozen" -> c.frozen
        "best" -> c.best
        "ok" -> c.ok
        "bad" -> c.bad
        else -> c.unknown
    }
}

/** Phosphor icon for what ended the last shot — the "Stopped" stat on the
 *  Last-shot cards renders it ALONE (user direction), so it must be the SAME
 *  icon each condition wears on the stop-conditions rows for the tie-back to
 *  read: scales = the SAW yield target, drop-half = the SAV cap, timer = the
 *  global time cap. Null (manual stop / unclassified) → the card shows a
 *  quiet dash instead. */
fun stopIcon(reason: StopReason?): String? = when (reason) {
    StopReason.Weight, StopReason.EstimatedWeight, StopReason.FlowEstimate -> "scales"
    StopReason.Volume -> "drop-half"
    StopReason.MaxTime -> "timer"
    // A scale-button stop is a manual stop, from the scale: words, not an
    // icon ([stopText]).
    StopReason.ScaleButton -> null
    // A steam stop on the milk probe: never on the espresso cards. Its
    // words come with the probe UI (milk-probes MP7).
    StopReason.MilkTemperature -> null
    null -> null
}

/** The "Stopped" stat's text beside [stopIcon]: empty under an icon, "Scale
 *  button" for a press of the scale's button (#672), else a quiet dash. */
fun stopText(reason: StopReason?): String = when {
    reason == StopReason.ScaleButton -> "Scale button"
    stopIcon(reason) != null -> ""
    else -> "\u2014"
}
