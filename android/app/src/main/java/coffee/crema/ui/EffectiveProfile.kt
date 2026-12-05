package coffee.crema.ui

import coffee.crema.core.CupChanges
import coffee.crema.core.BrewTempRange
import coffee.crema.core.PreinfusionDial
import kotlinx.serialization.json.Json

/**
 * A remote's view of the hub's cup, from the snapshot's brew values, as the
 * core's `CupChanges` JSON (`{dose, yield, brewTemp, preinf}`), until the
 * relay carries the cup (#663). Display only: the remote's mirror never
 * stops a shot, and the device holding the machine sets its cup one changed
 * value at a time (#735's review), never through this. `null` = none.
 */
internal fun BrewParams?.overridesJson(json: Json): String? = this?.let {
    json.encodeToString(
        CupChanges.serializer(),
        CupChanges(
            dose = it.dose?.toFloat(),
            yield = it.yieldOut?.toFloat(),
            brewTemp = it.brewTemp?.toFloat(),
            preinf = it.preinf?.toFloat(),
        ),
    )
}

/**
 * The brew-temperature dial for the active profile, from the core: its range
 * (no step may leave the core's temperature bounds once every step is
 * shifted), the profile's own brew temperature it is measured from, and the
 * profile's pre-infusion seconds (the total of its leading pre-infusion
 * segments) — the pre-infusion dial's seed.
 */
data class BrewDial(
    val min: Double,
    val max: Double,
    val anchor: Double,
    val preinfS: Double,
    /** The pre-infusion dial's top, seconds: the stepper's 30, raised to the
     *  profile's own value when that is longer (the core's). */
    val preinfMax: Double = 30.0,
    /** False for a profile with no pre-infusion segment: nothing to rescale,
     *  so the sheets disable the dial and say why. */
    val preinfAdjustable: Boolean = true,
) {
    /** How far [brewTemp] sits from the profile's own, °C: the
     *  "+x.x °C from profile" hint; `null` at the anchor. */
    fun offsetLabel(brewTemp: Double): String? {
        val delta = brewTemp - anchor
        if (kotlin.math.abs(delta) < 0.05) return null
        val sign = if (delta > 0) "+" else "−"
        return "$sign${"%.1f".format(java.util.Locale.ROOT, kotlin.math.abs(delta))} °C from profile"
    }
}

/** [BrewDial] for a `CremaProfile` JSON; `null` when there is none or the core
 *  can't read it. [range] / [preinfusion] are the core's `brewTempRange` /
 *  `preinfusionDial`. */
internal fun brewDialOf(
    cremaJson: String?,
    json: Json,
    range: (String) -> String,
    preinfusion: (String) -> String,
): BrewDial? = cremaJson?.let { profile ->
    runCatching {
        val r = json.decodeFromString(BrewTempRange.serializer(), range(profile))
        val p = json.decodeFromString(PreinfusionDial.serializer(), preinfusion(profile))
        BrewDial(
            r.min.toDouble(), r.max.toDouble(), r.anchor.toDouble(), p.seconds.toDouble(),
            preinfMax = p.max.toDouble(), preinfAdjustable = p.adjustable,
        )
    }.getOrNull()
}

/** The DE1 holds the desired profile (the core's profile sync pushed it on
 *  this connection). */
internal fun coffee.crema.core.ProfileSyncStatus.holdsDesired(): Boolean =
    desired != null && desired == lastPushed
