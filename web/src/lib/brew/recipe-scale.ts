import { DeviceRole } from '#lib/core/crema-core.js';

/**
 * Which scale a recipe that doesn't need the machine weighs on: the one seam
 * for the open owner question in #877. Today's rule (Option A) is the cup
 * scale, as guided brews always have. Whatever the answer, it changes here:
 * the readings the runner is fed and the scales an arm reports both read it.
 */
export function handWeighRole(): DeviceRole {
	return DeviceRole.CupScale;
}

/** The scale roles an arm reports as connected (`ResolveCup.scales`). */
export function armScales(weighScaleConnected: boolean): DeviceRole[] {
	return weighScaleConnected ? [handWeighRole()] : [];
}
