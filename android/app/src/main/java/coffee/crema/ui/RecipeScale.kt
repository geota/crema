package coffee.crema.ui

import coffee.crema.core.DeviceRole

/**
 * Which scale a recipe that doesn't need the machine weighs on: the one seam
 * for the open owner question in #877 (web's `recipe-scale.ts`). Today's rule
 * (Option A) is the cup scale, as guided brews always have. Whatever the
 * answer, it changes here: the readings the runner is fed
 * ([RecipeRunController.onReading]) and the scales an arm reports
 * ([armScales]) both read it.
 */
internal object RecipeScale {
    /** The role the hand steps weigh on. */
    fun handWeighRole(): DeviceRole = DeviceRole.CupScale

    /** The scale roles an arm reports as connected (`ResolveCup.scales`). */
    fun armScales(connected: (DeviceRole) -> Boolean): List<DeviceRole> =
        listOf(handWeighRole()).filter(connected)
}
