/**
 * `#lib/core/bounds` — the stepper and editor ranges, from the core's one
 * table (`de1_domain::bounds`) so the web shell, Android and the core's own
 * enforcement can't disagree: Quick Controls, Settings → Brew defaults, the
 * profile editor and the recipe editor (#1240). Hot water is `hotWaterBoundsJson`; the brew-temp range
 * for a profile is the core's `brew_temp_range`.
 *
 * Parsed once on first read (after the wasm has loaded), like `ProfileBounds`.
 * The profile editor's ranges apply when the user edits a field (the steppers
 * clamp on a press); a stored profile outside them shows its own value.
 */

import type {
	BrewDefaultsBounds,
	ProfileEditorBounds,
	QuickControlBounds,
	RecipeEditorBounds
} from '#lib/core/crema-core.js';
import {
	brewDefaultsBoundsJson,
	profileEditorBoundsJson,
	quickControlBoundsJson,
	recipeEditorBoundsJson
} from '#lib/wasm/de1_wasm.js';

let qc: QuickControlBounds | null = null;
let defaults: BrewDefaultsBounds | null = null;
let editor: ProfileEditorBounds | null = null;
let recipe: RecipeEditorBounds | null = null;

/** The Quick Controls steppers' ranges. */
export function quickControlBounds(): QuickControlBounds {
	return (qc ??= JSON.parse(quickControlBoundsJson()) as QuickControlBounds);
}

/** Settings → Brew defaults' ranges. */
export function brewDefaultsBounds(): BrewDefaultsBounds {
	return (defaults ??= JSON.parse(brewDefaultsBoundsJson()) as BrewDefaultsBounds);
}

/** The profile editor's ranges. */
export function profileEditorBounds(): ProfileEditorBounds {
	return (editor ??= JSON.parse(profileEditorBoundsJson()) as ProfileEditorBounds);
}

/**
 * The recipe editor's ranges (#1240): a step's fields and a hand brew's, the
 * same on Android, and what an import fits a file to. They apply when the
 * user edits a field; a saved recipe outside them shows its own values.
 */
export function recipeEditorBounds(): RecipeEditorBounds {
	return (recipe ??= JSON.parse(recipeEditorBoundsJson()) as RecipeEditorBounds);
}
