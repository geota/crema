package coffee.crema.ui

/**
 * Which app this session boots (recipes-unified R12, web's `app-boot`). The
 * one place the choice is made:
 *
 * - **Recipes**: the history store runs on its stage-2 authority
 *   ([coffee.crema.history.HistoryStore.supportsRuns]). Brew offers the
 *   recipe runner. The recipe route opens
 *   ([LibraryController.enableRecipeRoute]) only while this device holds its
 *   own runs ([ownsRuns]): a paired remote shows its hub's run and a replay
 *   only draws, and neither opens one (#860). The role can change without a
 *   restart, the boot can't.
 * - **Facade**: anything else. Guided brews run on today's facade
 *   ([GuidedBrewController]) exactly as before; the route stays closed.
 *
 * The recipe boot is on by default (`BuildConfig.RECIPE_BOOT`); for one
 * release `-PrecipeBoot=0` builds the facade-only app, the off switch. While
 * it is off, every session boots the facade.
 *
 * Once Recipes is chosen, a failure to open the route is the boot's failure:
 * a local recipe capture may be waiting to be recovered, and the facade must
 * not write history around it. The runner shows it stopped instead.
 */
enum class AppBootKind { Recipes, Facade }

internal object AppBoot {
    /** The choice, from the build switch and the history authority. */
    fun choose(
        supportsRuns: Boolean,
        enabled: Boolean = enabledForTest ?: coffee.crema.BuildConfig.RECIPE_BOOT,
    ): AppBootKind =
        if (enabled && supportsRuns) AppBootKind.Recipes else AppBootKind.Facade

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
