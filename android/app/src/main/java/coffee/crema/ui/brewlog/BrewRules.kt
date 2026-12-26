package coffee.crema.ui.brewlog

import coffee.crema.core.Bean
import coffee.crema.core.defaultBrewCueHaptics
import coffee.crema.core.defaultBrewCueSound

/** Effective cue settings: null = never chosen → the core's shared defaults
 *  (`DEFAULT_BREW_CUE_SOUND` / `DEFAULT_BREW_CUE_HAPTICS`, via the FFI —
 *  injectable for JVM unit tests). */
object BrewCueDefaults {
    fun soundOn(explicit: Boolean?, default: () -> Boolean = ::defaultBrewCueSound): Boolean =
        explicit ?: default()

    fun hapticsOn(explicit: Boolean?, default: () -> Boolean = ::defaultBrewCueHaptics): Boolean =
        explicit ?: default()
}

/** The Log-brew form's bag. */
object BrewBeanRules {
    /** The bean pickers' "No bean" key. */
    const val NO_BEAN = "none"

    /**
     * The dose would take more than the bag has left (a bag with no
     * remaining weight recorded never warns) — the web log form's rule.
     */
    fun overdraws(bean: Bean?, doseG: Double): Boolean {
        val left = bean?.remaining ?: return false
        return doseG > 0.0 && left > 0f && doseG > left + 0.05
    }

    /** The quiet inline note, worded like the web log form. */
    fun overdrawNote(bean: Bean): String =
        "More than the ${kotlin.math.max(0, kotlin.math.round(bean.remaining ?: 0f).toInt())} g left in this bag — saving floors the bag at zero."
}

/** The phone's pushed recipe-editor route (see [coffee.crema.ui.NavRestore]). */
const val RECIPE_EDIT_ROUTE = "recipe-edit"
