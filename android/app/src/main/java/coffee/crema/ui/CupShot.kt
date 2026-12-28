package coffee.crema.ui

import coffee.crema.core.CupDoseFrom
import coffee.crema.core.MachineState
import coffee.crema.core.RecipeRunView
import coffee.crema.core.RecipeShotView

/**
 * A recipe's one shot for this cup (#1494), on this device or the hub: the
 * numbers and the words are the core's. Null for a recipe with no shot or
 * several, and from a hub that doesn't say.
 */
data class CupShot(
    val recipeId: String,
    val view: RecipeShotView,
    /** Changed from this remote, and the hub hasn't shown it yet. */
    val waiting: Boolean = false,
    /** On a remote, the hub's run it is of: an edit is for that one alone. */
    val runId: String? = null,
)

/** The dose is another than the recipe's by hand; a weighed one has its badge, upright. */
internal val RecipeShotView.doseTyped: Boolean get() = doseChanged && from != CupDoseFrom.Scale

/** What the recipe on Brew has for this cup: its hand brew's dose, its shot, and before Start its first Steam step. */
data class RecipeCupValues(val dose: BrewDose? = null, val shot: CupShot? = null, val steam: CupSteam? = null)

/** The shot of the recipe on Brew: the run's, else the picked recipe's; on a remote the hub's, with what was just set here. */
fun MainUiState.cupShot(): CupShot? {
    if (mirror == null) {
        val run = recipeRun.view?.takeIf { recipeRun.armedOrLive } ?: return recipeRun.shot
        return run.shot?.let { CupShot(run.recipeId, it) }
    }
    val run = mirror.recipes?.recipeRun ?: return null
    val shot = run.shot ?: return null
    val edit = mirror.shotStep?.takeIf { it.runId == run.runId && it.stepId == shot.stepId && !it.shownBy(shot) }
    return CupShot(run.recipeId, edit?.over(shot) ?: shot, waiting = edit != null, runId = run.runId)
}

/** [cupShot] of recipe [recipeId], while it can change from here. */
internal fun MainUiState.openShot(recipeId: String?): CupShot? =
    cupShot()?.takeIf { it.recipeId == recipeId && it.view.open && (mirror == null || hubTakesTaps()) }

/** The run on Brew: this device's, or on a remote the hub's. */
internal fun MainUiState.brewRun(): RecipeRunView? = if (mirror != null) mirror.recipes?.recipeRun else recipeRun.view

private val FLOWS = setOf(MachineState.Espresso, MachineState.HotWater, MachineState.HotWaterRinse, MachineState.Steam)

/** Something flows on the DE1, or was asked for: Stop is what there is to do. Water only counting down can still be called off. */
internal fun MainUiState.brewFlows(): Boolean = shotStarting || brewRun()?.starting != null || machineStateName in FLOWS
