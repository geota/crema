package coffee.crema.ui

import coffee.crema.core.HotWaterMode
import coffee.crema.core.HotWaterTarget
import coffee.crema.core.WaterPourSource
import coffee.crema.core.WaterPourStatus
import coffee.crema.core.WaterPourView
import kotlin.math.floor

/*
 * The hot water now running, as every screen says it (water-pour-display.md):
 * how much is in, how much was asked for, and whether that is an estimate.
 * The core decides all three (`WaterPourView`); this only puts them in words.
 */

/** This pour as the core has it: the hub's on a remote, whose own core reads no DE1. */
fun MainUiState.waterPour(live: LiveTelemetry): WaterPourView? =
    if (mirror != null) mirror.recipes?.waterPour.takeUnless { hubLinkDown() } else live.waterPour

/** A pour in words. [number] is the big one: water added, or the seconds of a pour for a time. */
data class WaterPourText(
    val number: String,
    val unit: String,
    /** "165 g": what was asked for; null when [number] is that itself, or with no limit. */
    val target: String?,
    /** [number] is an estimate: "about 62". */
    val about: Boolean,
    /** The bar, 0 to 1; null with nothing to measure against. */
    val fraction: Float?,
    /** "12 s"; null when [number] is the time. */
    val time: String?,
    /** "about 62 g": a timed pour's water. */
    val beside: String?,
    /** The line under the amount. */
    val status: String?,
) {
    /** "of 165 g". */
    val of: String? get() = target?.let { "of $it" }

    /** "62 / 165 g", "about 62 / 165 g", "12 / 30 s": a button's short form. */
    val short: String
        get() = (if (about) "about " else "") + (target?.let { "$number / $it" } ?: "$number $unit")
}

/** The hot water running now in words; null while none does. */
fun MainUiState.waterRunning(live: LiveTelemetry): WaterPourText? =
    if (machineStateName != coffee.crema.core.MachineState.HotWater) null
    else waterPourText(waterPour(live), hotWaterTarget, live.modeElapsedMs, weightUnit, volumeUnit)

/** Whole grams, or ounces: how water shows while it runs. */
private fun water(grams: Float, unit: String): Measurement =
    if (unit == "oz") convertWeight(grams, unit) else Measurement(fmt("%.0f", grams.coerceAtLeast(0f)), "g")

private fun Measurement.words() = "$value $unit"

/**
 * [pour] in words, [elapsedMs] into it. With no [pour] (an older hub), the
 * time and what [asked], the resolved target, says.
 */
fun waterPourText(pour: WaterPourView?, asked: HotWaterTarget?, elapsedMs: Long, weightUnit: String, volumeUnit: String): WaterPourText {
    val elapsedS = (elapsedMs / 1000f).coerceAtLeast(0f)
    val seconds = floor(elapsedS).toInt().toString()
    val added = pour?.addedG?.takeIf { it.isFinite() }
    val status = when (pour?.status) {
        WaterPourStatus.EstimatedStop -> "Using estimated water. The scale’s weight can’t be used."
        WaterPourStatus.CheckCup -> "Check the cup. Stop by hand if needed."
        null -> null
    }
    val about = pour?.source == WaterPourSource.Estimate
    val targetG = pour?.targetG?.takeIf { it > 0f }
    if (targetG != null) {
        val target = water(targetG, weightUnit)
        // Not known yet, or first seen midway: what was asked for, and the time.
        if (added == null) return WaterPourText(target.value, target.unit, null, false, null, "$seconds s", null, status)
        val now = water(added, weightUnit)
        return WaterPourText(now.value, now.unit, target.words(), about, (added / targetG).coerceIn(0f, 1f), "$seconds s", null, status)
    }
    val volume = asked?.volumeMl?.takeIf { pour == null && asked.mode != HotWaterMode.Time }
    if (volume != null) {
        val m = convertVolume(volume, volumeUnit)
        return WaterPourText(m.value, m.unit, null, false, null, "$seconds s", null, null)
    }
    val targetS = (if (pour != null) pour.targetS else asked?.timeS)?.takeIf { it > 0f }
    return WaterPourText(
        seconds, "s", targetS?.let { steamSeconds(it) }, false, targetS?.let { (elapsedS / it).coerceIn(0f, 1f) }, null,
        added?.let { (if (about) "about " else "") + water(it, weightUnit).words() }, status,
    )
}
