/**
 * The web guided-brew store fixture for the recipe migration (#832,
 * recipes-unified §8): `core/de1-domain/tests/fixtures/recipes/web-store.json`
 * holds the three `localStorage` keys the old `RecipeStore` wrote (made by
 * its own paths before R10). The core's `recipe_store_load` vectors migrate
 * this file; here the store itself opens it, as a device updating to R10
 * does, and every recipe, its default and the hidden built-in come through.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import type { BrewRecipe } from '#lib/core/crema-core.js';
import { resetStorageStateForTest } from '#lib/utils/storage.js';
import { RecipeStore } from './recipes.svelte';

const FIXTURE = resolve(process.cwd(), '../core/de1-domain/tests/fixtures/recipes/web-store.json');
const KEYS = ['crema.brewRecipes.v1', 'crema.brewRecipes.lastUsed.v1', 'crema.brewRecipes.hiddenBuiltins.v1'];
const fixture = JSON.parse(readFileSync(FIXTURE, 'utf8')) as Record<string, unknown>;
const old = fixture['crema.brewRecipes.v1'] as { id: string; deletedAt: number | null }[];

describe('the web recipe store fixture', () => {
	beforeEach(() => {
		localStorage.clear();
		resetStorageStateForTest();
		vi.useFakeTimers({ now: 1_800_000_000_000, toFake: ['Date'] });
		for (const k of KEYS) localStorage.setItem(k, JSON.stringify(fixture[k]));
	});
	afterEach(() => vi.useRealTimers());

	it('opens on the unified library with every recipe, its default and the hidden built-in', () => {
		const store = new RecipeStore();
		// Every stored row is kept, the tombstone too; the live ones show.
		expect(store.libraryRows.map((r) => r.id)).toEqual(old.map((r) => r.id));
		expect(store.all.map((r) => r.id).sort()).toEqual(
			old
				.filter((r) => r.deletedAt == null)
				.map((r) => r.id)
				.sort()
		);
		expect(store.defaultFor('pourover')?.id).toBe('recipe:0193a1b2-0000-7000-8000-00000000b001');
		expect(store.isHidden('builtin:hoffmann-moka')).toBe(true);
		expect(store.migrationNotes?.migrated).toBe(old.length);
		// The old keys stay as they were, read-only.
		for (const k of KEYS) expect(JSON.parse(localStorage.getItem(k)!)).toEqual(fixture[k]);
	});

	it('shows each recipe as the old store did', () => {
		/** Absent and null read the same in both stores. */
		const bare = (v: unknown): unknown => JSON.parse(JSON.stringify(v, (_, x: unknown) => (x === null ? undefined : x)));
		const store = new RecipeStore();
		for (const r of old.filter((x) => x.deletedAt == null) as unknown as BrewRecipe[]) {
			// A recipe with no steps ran one implicit pour; it is explicit now (§8).
			const steps = r.steps?.length ? r.steps : [{ kind: 'pour', targetWaterG: r.waterG, advance: 'auto' }];
			expect(bare(store.get(r.id)), r.id).toEqual(bare({ ...r, steps }));
		}
	});

	it('reopens from the unified library with nothing to write', () => {
		new RecipeStore();
		const set = vi.spyOn(localStorage, 'setItem');
		const again = new RecipeStore();
		expect(set).not.toHaveBeenCalled();
		expect(again.all.length).toBe(old.filter((r) => r.deletedAt == null).length);
		expect(again.migrationNotes).toBeNull();
	});
});
