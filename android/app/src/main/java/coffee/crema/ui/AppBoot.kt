package coffee.crema.ui

/**
 * Which app this session boots (recipes-unified R12, web's `app-boot`). The
 * one place the choice is made:
 *
 * - **Recipes**: the history store runs on its stage-2 authority
 *   ([coffee.crema.history.HistoryStore.supportsRuns]) on a device that holds
 *   its own runs (not a paired remote, not a replay). The recipe route opens
 *   ([LibraryController.enableRecipeRoute]) and Brew offers the recipe runner.
 * - **Facade**: anything else. Guided brews run on today's facade
 *   ([GuidedBrewController]) exactly as before; the route stays closed.
 *
 * The recipe boot is behind a build switch, off by default
 * (`BuildConfig.RECIPE_BOOT`, `-PrecipeBoot=1` turns it on), as web's
 * `VITE_RECIPE_BOOT` is: recipes are switched on in every shell together.
 * While it is off, every session boots the facade.
 *
 * Once Recipes is chosen, a failure to open the route is the boot's failure:
 * a local recipe capture may be waiting to be recovered, and the facade must
 * not write history around it. The runner shows it stopped instead.
 */
enum class AppBootKind { Recipes, Facade }

internal object AppBoot {
    /** The choice, from the build switch, the history authority and this
     *  device's role. */
    fun choose(
        supportsRuns: Boolean,
        remote: Boolean,
        replay: Boolean,
        enabled: Boolean = enabledForTest ?: coffee.crema.BuildConfig.RECIPE_BOOT,
    ): AppBootKind =
        if (enabled && supportsRuns && !remote && !replay) AppBootKind.Recipes else AppBootKind.Facade

    /** Tests: the build switch as a test sets it (null: the build's). */
    @androidx.annotation.VisibleForTesting
    @Volatile
    internal var enabledForTest: Boolean? = null

    /** Tests: the boot every new session takes (null: the real choice). The
     *  ViewModel harness sets it per build. */
    @androidx.annotation.VisibleForTesting
    @Volatile
    internal var forcedForTest: AppBootKind? = null
}
