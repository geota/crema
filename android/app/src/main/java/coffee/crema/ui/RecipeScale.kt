package coffee.crema.ui

import coffee.crema.core.DeviceRole

/**
 * The scales recipes weigh on (#877, web's `recipe-scale.ts`). Which one is
 * the core's to say: the run view's `weighsOn`, or the editor view's
 * `weighOn` before a run. The dose scale only for a recipe with no machine
 * step that chose it; its run never falls back to the brew scale.
 */
internal object RecipeScale {
    /** The scale roles an arm reports as connected (`ResolveCup.scales`): the recipe's own. */
    fun armScales(weighsOn: DeviceRole, connected: (DeviceRole) -> Boolean): List<DeviceRole> =
        listOf(weighsOn).filter(connected)

    /** The scale roles connected now, for the editor's checks: the recipe open in it may weigh on either. */
    fun connectedScales(connected: (DeviceRole) -> Boolean): List<DeviceRole> =
        listOf(DeviceRole.CupScale, DeviceRole.DoseScale).filter(connected)
}
