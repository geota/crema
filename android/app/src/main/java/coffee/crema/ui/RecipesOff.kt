package coffee.crema.ui

/**
 * Why no recipe can start in this session (#860): a run needs the history.
 * Recipes can still be seen, picked and edited. Decided once startup has loaded, so it holds
 * until a restart.
 */
enum class RecipesOff(val line: String) {
    /** The history is lost, or wouldn't open. */
    HistoryClosed("Recipes can’t run until your shot history opens."),
    /** It opens, but hasn't moved to the database that holds runs. */
    NotUpgraded("Recipes can’t run until your shot history is upgraded."),
    /** A newer Crema wrote it, and this one may only read it. */
    TooNew("Recipes can’t run until you update Crema. A newer version wrote your shot history."),
}

/** Why this device can't start a recipe of its own, for the person; null when it can, or runs none of its own ([ownsRuns]). */
internal fun MainUiState.recipesOffLine(): String? = recipeRun.off?.takeIf { ownsRuns }?.let {
    // Opened since, by Try again or a choice: the route opens at the next start.
    if (it == RecipesOff.HistoryClosed && historyHealth == coffee.crema.history.HistoryHealth.OK) "Your shot history is open again. Restart Crema to run recipes."
    else it.line
}
