package coffee.crema.ui

import coffee.crema.profiles.CremaProfile

/**
 * A paired remote's view of the hub's cup changes, adopted from the hub's
 * snapshot, with the edits it sent and hasn't seen back laid over them
 * (the mirror's pending edits), until the relay carries the cup (#663). Each
 * value is set only when it is this cup's. The device holding the machine
 * keeps its cup in the core and never fills this (#662).
 */
data class BrewParams(
    val dose: Double? = null,
    val yieldOut: Double? = null,
    val brewTemp: Double? = null,
    val preinf: Double? = null,
) {
    /** No value set: the hub's cup has no changes. */
    val isEmpty: Boolean get() = dose == null && yieldOut == null && brewTemp == null && preinf == null

    /** These changes with [cmd]'s values laid over them. */
    fun with(cmd: coffee.crema.machine.MachineCommand.AdjustBrew): BrewParams = BrewParams(
        dose = cmd.dose ?: dose,
        yieldOut = cmd.yieldOut ?: yieldOut,
        brewTemp = cmd.brewTemp ?: brewTemp,
        preinf = cmd.preinf ?: preinf,
    )

    /** These changes with [field] cleared; `null` when none are left. */
    fun without(field: coffee.crema.core.CupField): BrewParams? = when (field) {
        coffee.crema.core.CupField.Dose -> copy(dose = null)
        coffee.crema.core.CupField.Yield, coffee.crema.core.CupField.Ratio -> copy(yieldOut = null)
        coffee.crema.core.CupField.BrewTemp -> copy(brewTemp = null)
        coffee.crema.core.CupField.Preinf -> copy(preinf = null)
    }.takeUnless { it.isEmpty }
}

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
