import { DeviceRole, type RecipeRunView } from '#lib/core/crema-core.js';

/**
 * The scale a run weighs on (#877, Android's `RecipeScale`): the core's
 * `weighsOn`, the brew scale with no run. The dose scale only for a recipe
 * with no machine step that chose it; its run never falls back to the brew
 * scale.
 */
export function runWeighsOn(view: RecipeRunView | null | undefined): DeviceRole {
	return view?.weighsOn ?? DeviceRole.CupScale;
}

/** The scale roles an arm reports as connected (`ResolveCup.scales`): the recipe's own. */
export function armScales(weighsOn: DeviceRole, connected: (role: DeviceRole) => boolean): DeviceRole[] {
	return connected(weighsOn) ? [weighsOn] : [];
}
