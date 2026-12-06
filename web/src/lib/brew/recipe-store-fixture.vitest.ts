/**
 * The web guided-brew store fixture for the recipe migration (#832,
 * recipes-unified §8): `core/de1-domain/tests/fixtures/recipes/web-store.json`
 * holds the three `localStorage` keys `RecipeStore` writes, made here by the
 * store's own paths (`saveEdit`, `touch`, `remove`, `hide`) over recipes
 * from the core (`newRecipeFor`, `duplicateRecipeJson`). The core's
 * `recipe_store_load` vectors migrate this file, so a change to how the web
 * stores a recipe fails here first.
 *
 * Run with `UPDATE_RECIPE_FIXTURES=1` to rewrite the fixture after a
 * deliberate change.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { readFileSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import type { BrewRecipe, BrewStep } from '#lib/core/crema-core.js';
import { duplicateRecipeJson } from '#lib/wasm/de1_wasm.js';
import { RecipeStore, builtinRecipes, cleanRecipeNotes, newRecipeFor } from './recipes.svelte';

const FIXTURE = resolve(process.cwd(), '../core/de1-domain/tests/fixtures/recipes/web-store.json');
const KEYS = ['crema.brewRecipes.v1', 'crema.brewRecipes.lastUsed.v1', 'crema.brewRecipes.hiddenBuiltins.v1'];

/** What `RecipeEditor.svelte`'s `recipeFrom` hands to Save: trimmed text, blank numbers dropped. */
function edited(base: BrewRecipe, f: Partial<BrewRecipe> & { notes?: string }): BrewRecipe {
	const steps = (f.steps ?? base.steps ?? []).map((s: BrewStep) => ({
		...s,
		label: s.label?.trim() ? s.label.trim() : undefined,
		targetWaterG: s.targetWaterG != null && s.targetWaterG > 0 ? s.targetWaterG : undefined,
		durationS: s.durationS != null && s.durationS > 0 ? s.durationS : undefined
	}));
	return {
		...base,
		...f,
		name: (f.name ?? base.name).trim() || base.name,
		tempC: f.tempC ?? base.tempC ?? undefined,
		notes: cleanRecipeNotes(f.notes ?? base.notes),
		steps
	};
}

describe('the web recipe store fixture', () => {
	beforeEach(() => {
		localStorage.clear();
		vi.useFakeTimers({ now: 1_790_000_000_000, toFake: ['Date'] });
	});
	afterEach(() => vi.useRealTimers());

	it('is what RecipeStore writes', () => {
		const store = new RecipeStore();
		// A new V60 recipe from the editor: renamed, a decimal dose, a relabelled step.
		const v60 = newRecipeFor('pourover');
		const mine = edited(
			{ ...v60, id: 'recipe:0193a1b2-0000-7000-8000-00000000b001' },
			{
				name: ' My V60 ',
				doseG: 15.3,
				waterG: 255,
				notes: ' Cafec filter ',
				steps: [
					{ kind: 'bloom', label: ' Swirl ', targetWaterG: 45, durationS: 40, advance: 'auto' },
					{ kind: 'pour', label: '', targetWaterG: 255, durationS: 0, advance: 'auto' },
					{ kind: 'drawdown', advance: 'manual', durationS: 60 }
				] as BrewStep[]
			}
		);
		store.saveEdit(mine);
		vi.setSystemTime(1_790_000_001_000);
		// A copy of a built-in through the core's duplicate, then edited.
		const base = builtinRecipes().find((r) => r.id === 'builtin:kasuya-4-6')!;
		const copy = JSON.parse(
			duplicateRecipeJson(JSON.stringify(base), 'recipe:0193a1b2-0000-7000-8000-00000000b002', Date.now())
		) as BrewRecipe;
		store.saveEdit(edited(copy, { tempC: 92 }));
		// A step-less recipe, a deleted one, and the per-method pointers.
		const bare = edited({ ...newRecipeFor('clever'), id: 'recipe:0193a1b2-0000-7000-8000-00000000b003' }, {
			steps: [],
			tempC: undefined
		});
		store.saveEdit(bare);
		const gone = edited({ ...mine, id: 'recipe:0193a1b2-0000-7000-8000-00000000b004', name: 'Old one' }, {
			steps: [{ kind: 'other', label: 'Rinse the paper', advance: 'manual' }] as BrewStep[]
		});
		store.saveEdit(gone);
		store.remove(gone.id);
		store.touch(store.get(mine.id)!);
		store.hide('builtin:hoffmann-moka');

		const written = Object.fromEntries(KEYS.map((k) => [k, JSON.parse(localStorage.getItem(k) ?? 'null')]));
		if (process.env.UPDATE_RECIPE_FIXTURES) writeFileSync(FIXTURE, JSON.stringify(written, null, '\t') + '\n');
		expect(written).toEqual(JSON.parse(readFileSync(FIXTURE, 'utf8')));
	});
});
