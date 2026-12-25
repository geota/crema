/**
 * A recipe's icon as the core answers it (`recipe_icon`): which drawing the
 * recipe gets, and the drawing. `RecipeIcon.svelte` paints it.
 */
import { recipeCall } from '#lib/wasm/de1_wasm.js';
import type { RecipeIconDrawing } from '#lib/core/crema-core.js';

const drawn = new Map<string, RecipeIconDrawing>();

/** The icon of a recipe with this picked `icon`, `method` and, for a custom method, its icon key. */
export function recipeIcon(
	icon: string | null | undefined,
	method: string | null | undefined,
	methodIcon: string | null = null
): RecipeIconDrawing {
	const input = JSON.stringify({ icon: icon ?? null, method: method ?? null, methodIcon });
	let d = drawn.get(input);
	if (!d) {
		d = JSON.parse(recipeCall('recipe_icon', input)) as RecipeIconDrawing;
		drawn.set(input, d);
	}
	return d;
}
