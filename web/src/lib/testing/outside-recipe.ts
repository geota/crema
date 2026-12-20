/** A recipe from another app that this build keeps but can't make, as the importer stores it. */
import { importApply, importPreview, mintRecipeId, type RecipeDocJson } from '#lib/brew/recipe-doc.js';

export function xbloom(): RecipeDocJson {
	const text = JSON.stringify({
		id: 'local-example', name: 'Example filter', dose_g: 15, ratio: '1:16', water_ratio: 240, pour_count: 1,
		pours: [{ id: 0, volume_ml: 240, temperature_c: 93, pattern: 1, flow_rate: 3, pause_s: 0 }]
	});
	const library = { recipeNames: [], recipeIds: [], profiles: [], coffees: [], grinders: [], containers: [] };
	return importApply(importPreview(text, library), { recipeId: mintRecipeId(), nowMs: 1, newProfileIds: [], references: {} }).recipes[0];
}
