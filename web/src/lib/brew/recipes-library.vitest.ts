/**
 * `RecipeStore` on the unified library (recipes-unified §8, R10): what it
 * keeps when today's `BrewRecipe` screens can't show a row, and what a
 * damaged store, a failed write, a backup and a restore do to it.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { PickerLayout, type BrewRecipe } from '#lib/core/crema-core.js';
import { corruptKeyOf, resetStorageStateForTest } from '#lib/utils/storage.js';
import { BUILTIN_LAST_USED_KEY, RECIPES_KEY } from './recipe-library-load';
import { RecipeStore } from './recipes.svelte';

const OLD_KEY = 'crema.brewRecipes.v1';

/** A guided brew in the old shape, with invented values. */
function oldRecipe(id: string, extra: Record<string, unknown> = {}): BrewRecipe {
	return {
		id,
		name: 'Sample brew',
		method: 'pourover',
		doseG: 15,
		waterG: 250,
		tempC: 94,
		steps: [{ kind: 'pour', targetWaterG: 250, durationS: 60, advance: 'auto' }],
		favourite: false,
		createdAt: 1,
		updatedAt: 2,
		deletedAt: null,
		...extra
	} as unknown as BrewRecipe;
}

/** A row from a newer Crema: this build keeps it opaque. */
const FUTURE = { v: 99, id: 'recipe:future', name: 'From a newer Crema', parts: [1, 2] };

const stored = (): Record<string, unknown>[] => JSON.parse(localStorage.getItem(RECIPES_KEY) ?? 'null');

beforeEach(() => {
	localStorage.clear();
	resetStorageStateForTest();
});
afterEach(() => vi.restoreAllMocks());

describe('rows the old screens cannot show', () => {
	it('are kept through every edit of the others, and never offered to the editor', () => {
		localStorage.setItem(RECIPES_KEY, JSON.stringify([FUTURE]));
		const store = new RecipeStore();
		expect(store.get('recipe:future')).toBeUndefined();
		store.upsert(oldRecipe('recipe:a'));
		store.touch(store.get('recipe:a')!);
		store.remove('recipe:a');
		expect(stored().find((r) => r.id === 'recipe:future')).toEqual(FUTURE);
	});

	it('a recipe with more than BrewRecipe holds is never written over by the old editor', () => {
		localStorage.setItem(OLD_KEY, JSON.stringify([oldRecipe('recipe:a')]));
		new RecipeStore();
		const rows = stored();
		rows[0].drinker = 'Sample Person';
		localStorage.setItem(RECIPES_KEY, JSON.stringify(rows));
		const store = new RecipeStore();
		expect(store.get('recipe:a')).toBeUndefined();
		store.upsert(oldRecipe('recipe:a', { name: 'Overwritten' }));
		expect(stored()[0].drinker).toBe('Sample Person');
		expect(stored()[0].name).toBe('Sample brew');
	});

	it('an opaque row can be deleted, as a tombstone', () => {
		localStorage.setItem(RECIPES_KEY, JSON.stringify([FUTURE]));
		vi.useFakeTimers({ now: 5_000, toFake: ['Date'] });
		new RecipeStore().remove('recipe:future');
		vi.useRealTimers();
		expect(stored()).toEqual([{ ...FUTURE, deletedAt: 5_000 }]);
	});
});

describe('the default, from last use', () => {
	it('a run moves it; a deleted default falls back to the next most recent', () => {
		const store = new RecipeStore();
		vi.useFakeTimers({ now: 10, toFake: ['Date'] });
		store.upsert(oldRecipe('recipe:a'));
		store.touch(store.get('recipe:a')!);
		vi.setSystemTime(20);
		store.upsert(oldRecipe('recipe:b'));
		store.touch(store.get('recipe:b')!);
		vi.useRealTimers();
		expect(store.defaultFor('pourover')?.id).toBe('recipe:b');
		store.remove('recipe:b');
		expect(store.defaultFor('pourover')?.id).toBe('recipe:a');
		expect(new RecipeStore().defaultFor('pourover')?.id).toBe('recipe:a');
	});

	it('a new favorite goes after the last one and keeps its rank through an edit', () => {
		const store = new RecipeStore();
		store.upsert(oldRecipe('recipe:a', { favourite: true }));
		store.upsert(oldRecipe('recipe:b', { favourite: true }));
		const rank = (id: string) => stored().find((r) => r.id === id)?.pinRank;
		expect([rank('recipe:a'), rank('recipe:b')]).toEqual([0, 1]);
		store.upsert({ ...store.get('recipe:a')!, name: 'Renamed' });
		expect(rank('recipe:a')).toBe(0);
		store.upsert({ ...store.get('recipe:a')!, favourite: false });
		expect(rank('recipe:a')).toBeNull();
	});
});

describe('the star on a card (X108)', () => {
	const V60 = 'builtin:hoffmann-ultimate-v60';
	const AMERICANO = 'builtin:drink-americano';
	const rank = (s: RecipeStore, id: string) => JSON.parse(s.docJson(id)!).pinRank ?? null;

	it('puts built-ins and own recipes in one order, each new one last, across a restart', () => {
		const store = new RecipeStore();
		store.upsert(oldRecipe('recipe:a'));
		const before = stored().find((r) => r.id === 'recipe:a')!;
		store.setFavorite(V60, true);
		store.setFavorite('recipe:a', true);
		store.setFavorite(AMERICANO, true);
		expect([V60, 'recipe:a', AMERICANO].map((id) => rank(store, id))).toEqual([0, 1, 2]);
		// Only the rank changed: it isn't an edit.
		expect(stored()).toEqual([{ ...before, pinRank: 1 }]);

		const next = new RecipeStore();
		expect(next.inLibraryOrder([{ id: 'recipe:a' }, { id: AMERICANO }, { id: V60 }]).map((r) => r.id)).toEqual([V60, 'recipe:a', AMERICANO]);
		expect(next.pickerView(PickerLayout.Phone)?.ids).toEqual([V60, 'recipe:a', AMERICANO]);
		// The hub's menu has the ones that need the DE1.
		expect(next.hubMenu.map((r) => r.id)).toEqual([AMERICANO]);
		next.hide(AMERICANO);
		expect(next.hubMenu).toEqual([]);
		expect(next.isFavorite(AMERICANO)).toBe(true);

		next.setFavorite(V60, false);
		next.setFavorite('recipe:a', false);
		expect([V60, 'recipe:a', AMERICANO].map((id) => next.isFavorite(id))).toEqual([false, false, true]);
		expect(new RecipeStore().isFavorite(V60)).toBe(false);
	});

	it('a copy of a favorite is not one', () => {
		const store = new RecipeStore();
		store.setFavorite(V60, true);
		store.setFavorite(AMERICANO, true);
		const copies = [store.duplicateDoc(V60)!, store.duplicateDoc(AMERICANO)!, store.saveEdit(store.duplicate(V60)!).id];
		expect(copies.map((id) => store.isFavorite(id))).toEqual([false, false, false]);
	});
});

describe('loading a store that is damaged or will not write', () => {
	it('a damaged library is kept aside and the old store is migrated again', () => {
		localStorage.setItem(OLD_KEY, JSON.stringify([oldRecipe('recipe:a')]));
		localStorage.setItem(RECIPES_KEY, '{not json');
		const store = new RecipeStore();
		expect(localStorage.getItem(corruptKeyOf(RECIPES_KEY))).toBe('{not json');
		expect(store.get('recipe:a')?.name).toBe('Sample brew');
		expect(stored().map((r) => r.id)).toEqual(['recipe:a']);
	});

	it('a migration that cannot write keeps the library in memory and writes it whole later', () => {
		localStorage.setItem(OLD_KEY, JSON.stringify([oldRecipe('recipe:a')]));
		localStorage.setItem('crema.brewRecipes.lastUsed.v1', JSON.stringify({ moka: 'builtin:hoffmann-moka' }));
		const real = localStorage.setItem.bind(localStorage);
		const set = vi.spyOn(localStorage, 'setItem').mockImplementation((k: string, v: string) => {
			if (k === RECIPES_KEY || k === BUILTIN_LAST_USED_KEY) throw new DOMException('full', 'QuotaExceededError');
			real(k, v);
		});
		const store = new RecipeStore();
		expect(store.get('recipe:a')).toBeDefined();
		expect(localStorage.getItem(RECIPES_KEY)).toBeNull();
		set.mockRestore();
		const order: string[] = [];
		vi.spyOn(localStorage, 'setItem').mockImplementation((k: string, v: string) => {
			order.push(k);
			real(k, v);
		});
		store.upsert(oldRecipe('recipe:b'));
		expect(order).toEqual([BUILTIN_LAST_USED_KEY, RECIPES_KEY]);
		expect(stored().map((r) => r.id).sort()).toEqual(['recipe:a', 'recipe:b']);
		expect(Object.keys(JSON.parse(localStorage.getItem(BUILTIN_LAST_USED_KEY)!))).toEqual(['builtin:hoffmann-moka']);
	});
});

describe('backup and restore', () => {
	it('backs up every row as stored, opaque ones and tombstones included', () => {
		localStorage.setItem(RECIPES_KEY, JSON.stringify([FUTURE]));
		const store = new RecipeStore();
		store.upsert(oldRecipe('recipe:a'));
		store.remove('recipe:a');
		expect(store.backupRecipes()).toEqual(stored());
		expect(store.backupRecipes().map((r) => r.id)).toEqual(['recipe:a', 'recipe:future']);
	});

	it('restores rows of either shape, migrating the old ones in place', () => {
		const store = new RecipeStore();
		expect(store.restore([oldRecipe('recipe:old'), FUTURE], { defaults: { pourover: 'recipe:old' }, hidden: ['builtin:kasuya-4-6'], pins: {} })).toBe(true);
		expect(stored().map((r) => r.id)).toEqual(['recipe:old', 'recipe:future']);
		expect(stored()[0].v).toBe(1);
		expect(stored()[1]).toEqual(FUTURE);
		expect(store.defaultFor('pourover')?.id).toBe('recipe:old');
		expect(store.isHidden('builtin:kasuya-4-6')).toBe(true);
		// What the next load reads needs no write.
		const set = vi.spyOn(localStorage, 'setItem');
		new RecipeStore();
		expect(set).not.toHaveBeenCalled();
	});
});

describe('rules a mutation run found untested', () => {
	it('an unreadable old store is never hidden behind a new library or new built-in times', () => {
		localStorage.setItem(OLD_KEY, JSON.stringify([oldRecipe('recipe:a')]));
		const real = localStorage.getItem.bind(localStorage);
		vi.spyOn(localStorage, 'getItem').mockImplementation((k: string) => {
			if (k === OLD_KEY) throw new DOMException('read failed', 'UnknownError');
			return real(k);
		});
		const store = new RecipeStore();
		store.upsert(oldRecipe('recipe:b'));
		store.touch(store.get('builtin:kasuya-4-6')!);
		vi.restoreAllMocks();
		expect(localStorage.getItem(RECIPES_KEY)).toBeNull();
		expect(localStorage.getItem(BUILTIN_LAST_USED_KEY)).toBeNull();
		expect(new RecipeStore().get('recipe:a')?.name).toBe('Sample brew');
	});

	it('a stored row with no id, which no restore plan can name, survives a restore', () => {
		const noId = { v: 99, name: 'No id yet' };
		localStorage.setItem(RECIPES_KEY, JSON.stringify([noId]));
		expect(new RecipeStore().restore([oldRecipe('recipe:a')], null)).toBe(true);
		expect(stored()).toContainEqual(noId);
	});

	it('the notice waits for the migration to be written', () => {
		localStorage.setItem(OLD_KEY, JSON.stringify([oldRecipe('recipe:a')]));
		const real = localStorage.setItem.bind(localStorage);
		vi.spyOn(localStorage, 'setItem').mockImplementation((k: string, v: string) => {
			if (k === RECIPES_KEY) throw new DOMException('full', 'QuotaExceededError');
			real(k, v);
		});
		expect(new RecipeStore().migrationNotice).toBeNull();
		expect(localStorage.getItem('crema.recipes.migrationNotice.v1')).toBeNull();
	});

	it('the most recently run built-in is the default', () => {
		const store = new RecipeStore();
		vi.useFakeTimers({ now: 10, toFake: ['Date'] });
		store.touch(store.get('builtin:kasuya-4-6')!);
		vi.setSystemTime(20);
		store.touch(store.get('builtin:hoffmann-ultimate-v60')!);
		vi.useRealTimers();
		expect(store.defaultFor('pourover')?.id).toBe('builtin:hoffmann-ultimate-v60');
		expect(new RecipeStore().defaultFor('pourover')?.id).toBe('builtin:hoffmann-ultimate-v60');
	});
});

describe("the core's list views (§5)", () => {
	/** A store with the old recipes `seed`, then `runs` made at the given times. */
	function storeWith(seed: BrewRecipe[], runs: [string, number][]): RecipeStore {
		localStorage.setItem(OLD_KEY, JSON.stringify(seed));
		const store = new RecipeStore();
		vi.useFakeTimers({ now: 1, toFake: ['Date'] });
		for (const [id, at] of runs) {
			vi.setSystemTime(at);
			store.touch(store.get(id)!);
		}
		vi.useRealTimers();
		return store;
	}

	it('orders the library pinned, then by last made (built-ins too), then by name', () => {
		const store = storeWith(
			[oldRecipe('recipe:never', { name: 'Never made' }), oldRecipe('recipe:recent', { name: 'Recent' }), oldRecipe('recipe:pinned', { name: 'Pinned', favourite: true })],
			[
				['builtin:kasuya-4-6', 40],
				['recipe:recent', 50]
			]
		);
		const ids = store.inLibraryOrder([...store.all, ...store.visibleBuiltins]).map((r) => r.id);
		expect(ids.slice(0, 3)).toEqual(['recipe:pinned', 'recipe:recent', 'builtin:kasuya-4-6']);
		expect(ids.indexOf('recipe:never')).toBeGreaterThan(2);
		// A row the core doesn't list keeps its place after the rest.
		expect(store.inLibraryOrder([{ id: 'recipe:gone' }, { id: 'recipe:pinned' }]).map((r) => r.id)).toEqual(['recipe:pinned', 'recipe:gone']);
	});

	it("the phone picker's rows are the pinned and recent ones, three at most, and hidden built-ins aren't offered", () => {
		const store = storeWith(
			[oldRecipe('recipe:a', { favourite: true }), oldRecipe('recipe:b'), oldRecipe('recipe:c'), oldRecipe('recipe:d')],
			[
				['recipe:d', 7],
				['recipe:c', 8],
				['recipe:b', 9],
				['builtin:kasuya-4-6', 99]
			]
		);
		store.hide('builtin:kasuya-4-6');
		const v = store.pickerView(PickerLayout.Phone);
		expect(v?.ids).toEqual(['recipe:a', 'recipe:b', 'recipe:c']);
		expect(v?.more).toBe(true);
	});
});
