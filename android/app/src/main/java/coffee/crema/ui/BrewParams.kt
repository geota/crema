package coffee.crema.ui

import coffee.crema.profiles.CremaProfile

/** No value set: a cup with no changes. */
val coffee.crema.core.CupChanges.isEmpty: Boolean
    get() = dose == null && yield == null && ratio == null && brewTemp == null && preinf == null

/**
 * These changes with [edit]'s values laid over them: a paired remote's view
 * of the hub's cup with the edits it sent and hasn't seen back (#663). The
 * yield is grams or a ratio, never both.
 */
fun coffee.crema.core.CupChanges.with(edit: coffee.crema.core.CupChanges): coffee.crema.core.CupChanges =
    coffee.crema.core.CupChanges(
        dose = edit.dose ?: dose,
        yield = if (edit.ratio != null) null else edit.yield ?: yield,
        ratio = if (edit.yield != null) null else edit.ratio ?: ratio,
        brewTemp = edit.brewTemp ?: brewTemp,
        preinf = edit.preinf ?: preinf,
    )

/** These changes with [field] cleared (the yield and ratio as one); `null`
 *  when none are left. */
fun coffee.crema.core.CupChanges.without(field: coffee.crema.core.CupField): coffee.crema.core.CupChanges? = when (field) {
    coffee.crema.core.CupField.Dose -> copy(dose = null)
    coffee.crema.core.CupField.Yield, coffee.crema.core.CupField.Ratio -> copy(yield = null, ratio = null)
    coffee.crema.core.CupField.BrewTemp -> copy(brewTemp = null)
    coffee.crema.core.CupField.Preinf -> copy(preinf = null)
}.takeUnless { it.isEmpty }

/**
 * The next cup's dose / yield / brew temperature, as shown on Brew, Quick
 * Controls and the Scale target: the core's resolved cup ([MainUiState.resolvedCup],
 * #662). Before its first read, the profile's own values, else Settings ›
 * Brew defaults — never a hardcoded 18 g, × 2 or 93 °C.
 */
data class EffectiveBrew(val dose: Double, val yieldOut: Double, val brewTemp: Double)

/**
 * The profile currently driving the Brew surface: the mirror overlay
 * ([MainUiState.mirroredProfile]) when this device is showing a primary's custom
 * profile it doesn't itself have (issue 05), else the library lookup by
 * [MainUiState.activeProfileId]. One source so the header, curve, targets, and
 * scale dose all agree on a secondary.
 */
fun MainUiState.activeProfile(): CremaProfile? =
    mirroredProfile ?: profiles.firstOrNull { it.id == activeProfileId }

fun MainUiState.effectiveBrew(): EffectiveBrew {
    resolvedCup?.let { return EffectiveBrew(it.dose.value.toDouble(), it.yieldG.value.toDouble(), it.brewTemp.value.toDouble()) }
    val p = activeProfile()
    val dose = p?.dose?.toDouble() ?: defaultDoseG.toDouble()
    return EffectiveBrew(
        dose = dose,
        yieldOut = p?.yieldOut?.toDouble() ?: (dose * defaultRatio),
        brewTemp = p?.brewTemp?.toDouble() ?: defaultBrewTempC.toDouble(),
    )
}

/** The next cup's pre-infusion, seconds (the core's resolved cup), or the
 *  active profile's own, else Settings › Brew defaults. */
fun MainUiState.effectivePreinf(): Double =
    resolvedCup?.preinf?.value?.toDouble()
        ?: activeProfile()?.preinfuseSeconds?.toDouble()
        ?: defaultPreinfuseS.toDouble()

/** Whether [field] of the next cup is this cup's own change (italics, ↺): a
 *  weighed dose is upright. */
fun MainUiState.fromCup(field: coffee.crema.core.CupField): Boolean {
    val cup = resolvedCup ?: return false
    val v = when (field) {
        coffee.crema.core.CupField.Dose -> cup.dose
        coffee.crema.core.CupField.Yield, coffee.crema.core.CupField.Ratio -> cup.yieldG
        coffee.crema.core.CupField.BrewTemp -> cup.brewTemp
        coffee.crema.core.CupField.Preinf -> cup.preinf
    }
    return v.from == coffee.crema.core.Level.Cup && v.note != coffee.crema.core.SourceNote.Weighed
}

/** Whether this cup has any change of its own. */
fun MainUiState.hasCupChanges(): Boolean =
    coffee.crema.core.CupField.entries.any { fromCup(it) }

/** The values set since [before]; null when none is. */
internal fun coffee.crema.core.CupChanges.changedSince(before: coffee.crema.core.CupChanges): coffee.crema.core.CupChanges? =
    coffee.crema.core.CupChanges(
        dose = dose.takeIf { it != before.dose },
        yield = yield.takeIf { it != before.yield },
        ratio = ratio.takeIf { it != before.ratio },
        brewTemp = brewTemp.takeIf { it != before.brewTemp },
        preinf = preinf.takeIf { it != before.preinf },
    ).takeIf { it != coffee.crema.core.CupChanges() }

/** This cup's changes as the core's `CupChanges`: what a Save writes to the
 *  profile (a weighed dose stays with the cup). */
fun MainUiState.cupChanges(): coffee.crema.core.CupChanges {
    val cup = resolvedCup ?: return coffee.crema.core.CupChanges()
    val yieldFromCup = fromCup(coffee.crema.core.CupField.Yield)
    val ratio = (cup.yieldTarget as? coffee.crema.core.YieldTarget.Ratio)?.value
    return coffee.crema.core.CupChanges(
        dose = cup.dose.value.takeIf { fromCup(coffee.crema.core.CupField.Dose) },
        yield = cup.yieldG.value.takeIf { yieldFromCup && ratio == null },
        brewTemp = cup.brewTemp.value.takeIf { fromCup(coffee.crema.core.CupField.BrewTemp) },
        preinf = cup.preinf.value.takeIf { fromCup(coffee.crema.core.CupField.Preinf) },
        ratio = ratio.takeIf { yieldFromCup },
    )
}

/** Settings › Brew defaults, as the core's `BrewDefaults`. */
internal fun MainUiState.brewDefaults(): coffee.crema.core.BrewDefaults =
    coffee.crema.core.BrewDefaults(doseG = defaultDoseG, ratio = defaultRatio, brewTempC = defaultBrewTempC, preinfusionS = defaultPreinfuseS)
