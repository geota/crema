package coffee.crema.ui

/**
 * Why no recipe can start now (#860): a run needs the history. Recipes can
 * still be seen, picked and edited. Decided once startup has loaded, and again
 * when the history opens ([RecipeRunController.historyOpened]).
 */
enum class RecipesOff(val line: String) {
    /** The history is lost, or wouldn't open. */
    HistoryClosed("Recipes can’t run until your shot history opens."),
    /** It opens, but hasn't moved to the database that holds runs. */
    NotUpgraded("Recipes can’t run until your shot history is upgraded."),
    /** A newer Crema wrote it, and this one may only read it. */
    TooNew("Recipes can’t run until you update Crema. A newer version wrote your shot history."),
    /** It is open again, but a recipe's shot from before can't be written yet. */
    ShotWaits("Recipes can’t run until the last recipe’s shot is saved. Crema keeps trying."),
    /** It is open again, and something runs on the machine: what began without recipes ends without them. */
    MachineBusy("Your shot history is open again. Recipes can run once the machine is done."),
}

/** Whether trying the history again by itself can help: it wouldn't open, or a recipe's shot still waits to go in. */
internal fun MainUiState.historyRetries(): Boolean =
    historyHealth == coffee.crema.history.HistoryHealth.UNAVAILABLE && !storedData.historyTooNew || recipeRun.off == RecipesOff.ShotWaits

/** Why this device can't start a recipe of its own, for the person; null when it can, or runs none of its own ([ownsRuns]). */
internal fun MainUiState.recipesOffLine(): String? = recipeRun.off?.takeIf { ownsRuns }?.line
