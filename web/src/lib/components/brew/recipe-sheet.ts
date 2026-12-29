import type { RecipeShotView } from '#lib/core/crema-core.js';

/**
 * Quick Controls on a recipe with one shot (X91): the values are its shot's,
 * for this cup. What would leave the recipe, or says nothing of it, is hidden:
 * the pinned profiles, the yield dot (another profile turns the weight target
 * back on, and Start loads the recipe's), the Steam card with no Steam step
 * to set, and Hot water, whose ratio is of the active profile's shot.
 */
export interface RecipeSheet {
	shot: RecipeShotView;
	/** Back to the recipe's dose, or the weighed one. */
	onBack: () => void;
	/** Keep the recipe's yield, or scale it with the dose. */
	onKeep: (keep: boolean) => void;
}
