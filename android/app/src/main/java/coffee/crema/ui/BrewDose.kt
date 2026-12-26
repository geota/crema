package coffee.crema.ui

import coffee.crema.core.BrewDoseView
import coffee.crema.core.CupBrewInput
import coffee.crema.core.CupDoseFrom
import coffee.crema.core.StepKindName

/** This cup's dose for the hand brew of recipe [recipeId] (#1215), on this device or the hub. */
data class BrewDose(val recipeId: String, val view: BrewDoseView)

/** The dose of the hand brew on Brew: this device's, or the hub's run with what was just typed here. */
fun MainUiState.brewDose(): BrewDose? {
    if (mirror == null) return recipeRun.dose
    val run = mirror.recipes?.recipeRun ?: return null
    val dose = run.brewDose ?: return null
    return BrewDose(run.recipeId, mirror.brewDose?.takeIf { it.runId == run.runId }?.over(dose) ?: dose)
}

/** The hub's hand brew for this remote's "This cup" chip; null when its run has none. */
internal fun MainUiState.hubBrewInput(): CupBrewInput? {
    val dose = brewDose()?.view ?: return null
    return CupBrewInput(
        label = dose.label,
        typedG = dose.g.takeIf { dose.from == CupDoseFrom.Typed && dose.open },
        shot = mirror?.recipes?.recipeRun?.steps.orEmpty().any { it.kind == StepKindName.Shot },
    )
}
