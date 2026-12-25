package coffee.crema.ui

/**
 * Which app this session boots. The app itself always boots **Recipes**: Brew
 * offers the recipe runner, and the recipe route opens
 * ([LibraryController.enableRecipeRoute]) while this device holds its own runs
 * ([ownsRuns]): a paired remote shows its hub's run and a replay only draws,
 * and neither opens one (#860). Where the history can't hold a run, recipes
 * are off and Brew says why ([RecipesOff]); all else works.
 *
 * **Facade** is the guided brew before the runner ([GuidedBrewController]).
 * Only tests boot it, until it is deleted (#860).
 *
 * A failure to open the route is the boot's failure: a local recipe capture
 * may be waiting to be recovered. The runner shows it stopped.
 */
enum class AppBootKind { Recipes, Facade }

internal object AppBoot {
    /** Tests: the boot every new session takes (null: the app's own). The
     *  ViewModel harness sets it per build. */
    @androidx.annotation.VisibleForTesting
    @Volatile
    internal var forcedForTest: AppBootKind? = null
}

/**
 * Why no recipe can start in this session (#860): a run needs the history.
 * Recipes can still be seen, picked and edited. Decided at boot, so it holds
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
