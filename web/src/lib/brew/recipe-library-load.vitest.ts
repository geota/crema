/**
 * The web recipe store's move to the unified library (recipes-unified §8,
 * R10): one-way, idempotent, safe to run twice or be cut off, and the old
 * keys are never touched. The core's own mapping is tested by its
 * `recipe_store_load` vectors over the same fixture; this file tests the
 * shell's half (what is read, what is written, and in what order).
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { resetStorageStateForTest } from '#lib/utils/storage.js';

/** A hook into the core call, for the verification tests. */
const core = vi.hoisted(() => ({
	rewrite: null as null | ((out: Record<string, unknown>) => Record<string, unknown>)
}));
vi.mock('#lib/wasm/de1_wasm.js', async (importOriginal) => {
	const real = await importOriginal<typeof import('#lib/wasm/de1_wasm.js')>();
	return {
		...real,
		recipeCall: (fn: string, input: string): string => {
			const out = real.recipeCall(fn, input);
			return core.rewrite ? JSON.stringify(core.rewrite(JSON.parse(out))) : out;
		}
	};
});

import {
	BUILTIN_LAST_USED_KEY,
	OLD_POINTERS_KEY,
	OLD_RECIPES_KEY,
	RECIPE_STORE_V2,
	RECIPES_KEY,
	loadRecipeLibrary
} from './recipe-library-load';

const FIXTURE = resolve(process.cwd(), '../core/de1-domain/tests/fixtures/recipes/web-store.json');
const HIDDEN_KEY = 'crema.brewRecipes.hiddenBuiltins.v1';
const OLD_KEYS = [OLD_RECIPES_KEY, OLD_POINTERS_KEY, HIDDEN_KEY];
const NOW = 1_800_000_000_000;

/** The fixture's three keys, as the web stored them. */
function seedFixture(): void {
	const f = JSON.parse(readFileSync(FIXTURE, 'utf8')) as Record<string, unknown>;
	for (const k of OLD_KEYS) localStorage.setItem(k, JSON.stringify(f[k]));
}

/** Every key and its text: a whole-store snapshot. */
function snapshot(): Record<string, string> {
	const out: Record<string, string> = {};
	for (let i = 0; i < localStorage.length; i++) {
		const k = localStorage.key(i)!;
		out[k] = localStorage.getItem(k)!;
	}
	return out;
}

function ids(rows: unknown[]): string[] {
	return rows.map((r) => (r as { id: string }).id);
}

const load = (persist = true) => loadRecipeLibrary({ now: NOW, persist });

/** A guided brew with invented values; `extra` overrides any field. */
function oldRecipe(id: string, extra: Record<string, unknown> = {}): Record<string, unknown> {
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
	};
}

beforeEach(() => {
	localStorage.clear();
	resetStorageStateForTest();
	core.rewrite = null;
});
afterEach(() => vi.restoreAllMocks());

describe('the web recipe store migration', () => {
	it('is on: the web reads and writes the unified store (R10)', () => {
		expect(RECIPE_STORE_V2).toBe(true);
	});

	it('migrates the web fixture, keeping every recipe and leaving the old keys as they were', () => {
		seedFixture();
		const before = snapshot();
		const r = load();
		expect(r.kind).toBe('ready');
		if (r.kind !== 'ready') return;
		expect(r.migrated).toBe(true);
		expect(r.wrote).toBe(true);
		// Every old row is kept, tombstone included, in the stored order.
		const old = JSON.parse(before[OLD_RECIPES_KEY]) as unknown[];
		expect(ids(r.library)).toEqual(ids(old));
		expect(r.notes.migrated).toBe(old.length);
		expect(r.notes.opaque).toBe(0);
		// The new key holds exactly the library.
		expect(JSON.parse(localStorage.getItem(RECIPES_KEY)!)).toEqual(r.library);
		// The old keys are byte-for-byte what they were.
		for (const k of OLD_KEYS) expect(localStorage.getItem(k)).toBe(before[k]);
		// The pointer became lastUsedAt on its recipe.
		const v60 = r.library.find((x) => (x as { id: string }).id.endsWith('b001')) as {
			lastUsedAt?: number;
		};
		expect(v60.lastUsedAt).toBe(NOW);
	});

	it('is idempotent: a second load writes nothing and reads the same library', () => {
		seedFixture();
		const first = load();
		const after = snapshot();
		const set = vi.spyOn(localStorage, 'setItem');
		const remove = vi.spyOn(localStorage, 'removeItem');
		const second = loadRecipeLibrary({ now: NOW + 60_000, persist: true });
		expect(set).not.toHaveBeenCalled();
		expect(remove).not.toHaveBeenCalled();
		expect(snapshot()).toEqual(after);
		expect(second.kind === 'ready' && second.wrote).toBe(false);
		expect(second.kind === 'ready' && second.library).toEqual(first.kind === 'ready' && first.library);
	});

	it('reads the new key once it exists and ignores the old store', () => {
		seedFixture();
		load();
		localStorage.setItem(OLD_RECIPES_KEY, JSON.stringify([oldRecipe('recipe:later')]));
		const r = load();
		expect(r.kind === 'ready' && ids(r.library)).not.toContain('recipe:later');
		expect(r.kind === 'ready' && r.migrated).toBe(false);
	});

	it('writes nothing on a dry run', () => {
		seedFixture();
		const before = snapshot();
		const set = vi.spyOn(localStorage, 'setItem');
		const r = load(false);
		expect(r.kind === 'ready' && r.migrated).toBe(true);
		expect(r.kind === 'ready' && r.wrote).toBe(false);
		expect(set).not.toHaveBeenCalled();
		expect(snapshot()).toEqual(before);
	});

	it('writes nothing when there is nothing to migrate', () => {
		const r = load();
		expect(r).toMatchObject({ kind: 'ready', library: [], migrated: false, wrote: false });
		expect(snapshot()).toEqual({});
	});

	it('keeps a pointer at a built-in in builtinLastUsedAt, written before the new key', () => {
		seedFixture();
		localStorage.setItem(
			OLD_POINTERS_KEY,
			JSON.stringify({ pourover: 'recipe:0193a1b2-0000-7000-8000-00000000b001', moka: 'builtin:hoffmann-moka' })
		);
		const order: string[] = [];
		const real = localStorage.setItem.bind(localStorage);
		vi.spyOn(localStorage, 'setItem').mockImplementation((k: string, v: string) => {
			order.push(k);
			real(k, v);
		});
		const r = load();
		expect(r.kind === 'ready' && r.builtinLastUsedAt).toEqual({ 'builtin:hoffmann-moka': NOW - 1 });
		expect(JSON.parse(localStorage.getItem(BUILTIN_LAST_USED_KEY)!)).toEqual({ 'builtin:hoffmann-moka': NOW - 1 });
		expect(order).toEqual([BUILTIN_LAST_USED_KEY, RECIPES_KEY]);
		// Read back from the stored key afterwards.
		const again = load();
		expect(again.kind === 'ready' && again.builtinLastUsedAt).toEqual({ 'builtin:hoffmann-moka': NOW - 1 });
	});

	it('keeps rows the core cannot read, and odd steps, rather than dropping them', () => {
		const rows = [
			oldRecipe('recipe:fav', { favourite: true }),
			oldRecipe('recipe:half', { steps: [{ kind: 'bloom', targetWaterG: 40, durationS: 30.5, advance: 'auto' }] }),
			oldRecipe('recipe:odd', { steps: [{ kind: 'warp', label: 'Unknown kind' }], colour: 'teal' }),
			{ id: 'recipe:broken', name: 7 },
			'not even an object'
		];
		localStorage.setItem(OLD_RECIPES_KEY, JSON.stringify(rows));
		const r = load();
		expect(r.kind).toBe('ready');
		if (r.kind !== 'ready') return;
		expect(r.library).toHaveLength(rows.length);
		expect(ids(r.library.slice(0, 4))).toEqual(['recipe:fav', 'recipe:half', 'recipe:odd', 'recipe:broken']);
		// The rows it can't migrate are kept as they were.
		expect(r.library[3]).toEqual(rows[3]);
		expect(r.library[4]).toEqual(rows[4]);
		expect(r.notes.opaque).toBe(2);
		// An unknown key and an unknown step are kept, not dropped.
		expect(JSON.stringify(r.library[2])).toContain('teal');
		expect(JSON.stringify(r.library[2])).toContain('warp');
		expect((r.library[0] as { pinRank?: number }).pinRank).toBe(0);
		// And a second load writes nothing.
		const set = vi.spyOn(localStorage, 'setItem');
		expect(load().kind === 'ready').toBe(true);
		expect(set).not.toHaveBeenCalled();
	});

	it('reads past a pointer that is not an id', () => {
		seedFixture();
		localStorage.setItem(
			OLD_POINTERS_KEY,
			JSON.stringify({ pourover: 'recipe:0193a1b2-0000-7000-8000-00000000b001', clever: 5, aeropress: null })
		);
		expect(load()).toMatchObject({ kind: 'ready', migrated: true, wrote: true });
	});

	it('rewrites an old-shape row found in the new store, in place', () => {
		seedFixture();
		localStorage.setItem(OLD_POINTERS_KEY, JSON.stringify({ moka: 'builtin:hoffmann-moka' }));
		load();
		const times = localStorage.getItem(BUILTIN_LAST_USED_KEY);
		const stored = JSON.parse(localStorage.getItem(RECIPES_KEY)!) as unknown[];
		localStorage.setItem(RECIPES_KEY, JSON.stringify([...stored, oldRecipe('recipe:restored')]));
		const r = load();
		expect(r.kind === 'ready' && r.wrote).toBe(true);
		const now = JSON.parse(localStorage.getItem(RECIPES_KEY)!) as Record<string, unknown>[];
		expect(ids(now)).toEqual([...ids(stored), 'recipe:restored']);
		expect(now.at(-1)!.v).toBeDefined();
		// Not a migration: the built-in times stay as stored.
		expect(r.kind === 'ready' && r.migrated).toBe(false);
		expect(localStorage.getItem(BUILTIN_LAST_USED_KEY)).toBe(times);
		expect(r.kind === 'ready' && r.builtinLastUsedAt).toEqual({ 'builtin:hoffmann-moka': NOW });
	});
});

describe('a load that cannot be trusted writes nothing', () => {
	it.each([
		[RECIPES_KEY, '{not json'],
		[RECIPES_KEY, '{"a":1}'],
		[OLD_RECIPES_KEY, '{not json'],
		[OLD_RECIPES_KEY, '"a string"'],
		[OLD_POINTERS_KEY, '[1,2]'],
		[OLD_POINTERS_KEY, 'nope']
	])('%s holding %s', (key, raw) => {
		seedFixture();
		localStorage.setItem(key, raw);
		const before = snapshot();
		const r = load();
		expect(r).toMatchObject({ kind: 'refused', reason: 'damaged', key });
		// Nothing written, nothing kept aside, nothing removed.
		expect(snapshot()).toEqual(before);
	});

	it('when storage cannot be read', () => {
		seedFixture();
		const before = snapshot();
		vi.spyOn(localStorage, 'getItem').mockImplementation(() => {
			throw new DOMException('denied', 'SecurityError');
		});
		expect(load()).toMatchObject({ kind: 'refused', reason: 'unavailable' });
		vi.restoreAllMocks();
		expect(snapshot()).toEqual(before);
	});

	it('when the library to write would lose a row', () => {
		seedFixture();
		const before = snapshot();
		core.rewrite = (out) => ({ ...out, library: (out.library as unknown[]).slice(1) });
		expect(load()).toMatchObject({ kind: 'refused', reason: 'unverified' });
		expect(snapshot()).toEqual(before);
	});

	it('when the library to write would lose a row with no id', () => {
		localStorage.setItem(OLD_RECIPES_KEY, JSON.stringify([oldRecipe('recipe:kept'), 'a row with no id']));
		const before = snapshot();
		core.rewrite = (out) => ({ ...out, library: (out.library as unknown[]).slice(0, 1) });
		expect(load()).toMatchObject({ kind: 'refused', reason: 'unverified' });
		expect(snapshot()).toEqual(before);
	});

	it('when the library to write would lose an id', () => {
		seedFixture();
		const before = snapshot();
		core.rewrite = (out) => ({
			...out,
			library: (out.library as Record<string, unknown>[]).map((r, i) => (i === 0 ? { ...r, id: 'recipe:other' } : r))
		});
		expect(load()).toMatchObject({ kind: 'refused', reason: 'unverified' });
		expect(snapshot()).toEqual(before);
	});

	it('when loading the library again would still ask for a write', () => {
		seedFixture();
		const before = snapshot();
		core.rewrite = (out) => ({ ...out, writeNew: true });
		expect(load()).toMatchObject({ kind: 'refused', reason: 'unverified' });
		expect(snapshot()).toEqual(before);
	});
});

describe('unreadable built-in times', () => {
	it('read as none and are reported, so the library still loads and nothing is written', () => {
		seedFixture();
		load();
		localStorage.setItem(BUILTIN_LAST_USED_KEY, '{not json');
		const before = snapshot();
		const r = load();
		expect(r).toMatchObject({ kind: 'ready', builtinUnread: true, builtinLastUsedAt: {}, wrote: false });
		expect(snapshot()).toEqual(before);
	});

	it('are replaced by a migration, which reads none of them', () => {
		seedFixture();
		localStorage.setItem(BUILTIN_LAST_USED_KEY, '{not json');
		expect(load()).toMatchObject({ kind: 'ready', migrated: true, builtinUnread: false });
		expect(JSON.parse(localStorage.getItem(BUILTIN_LAST_USED_KEY)!)).toEqual({});
	});
});

describe('a migration cut off halfway', () => {
	/** Make `setItem` throw a quota error for `key`. */
	function failWrites(key: string): void {
		const real = localStorage.setItem.bind(localStorage);
		vi.spyOn(localStorage, 'setItem').mockImplementation((k: string, v: string) => {
			if (k === key) throw new DOMException('full', 'QuotaExceededError');
			real(k, v);
		});
	}

	it('before the built-in times: nothing is written, and the next load migrates', () => {
		seedFixture();
		const before = snapshot();
		failWrites(BUILTIN_LAST_USED_KEY);
		expect(load()).toMatchObject({ kind: 'refused', reason: 'write-failed', key: BUILTIN_LAST_USED_KEY });
		expect(snapshot()).toEqual(before);
		vi.restoreAllMocks();
		expect(load()).toMatchObject({ kind: 'ready', migrated: true, wrote: true });
	});

	it('at the new key: the old store is read again next time, and the old keys are untouched', () => {
		seedFixture();
		localStorage.setItem(
			OLD_POINTERS_KEY,
			JSON.stringify({ moka: 'builtin:hoffmann-moka' })
		);
		const before = snapshot();
		failWrites(RECIPES_KEY);
		expect(load()).toMatchObject({ kind: 'refused', reason: 'write-failed', key: RECIPES_KEY });
		expect(localStorage.getItem(RECIPES_KEY)).toBeNull();
		for (const k of OLD_KEYS) expect(localStorage.getItem(k)).toBe(before[k]);
		vi.restoreAllMocks();
		// The retry redoes the whole migration, built-in times included.
		const r = loadRecipeLibrary({ now: NOW + 1000, persist: true });
		expect(r).toMatchObject({ kind: 'ready', migrated: true, wrote: true });
		expect(JSON.parse(localStorage.getItem(BUILTIN_LAST_USED_KEY)!)).toEqual({ 'builtin:hoffmann-moka': NOW + 1000 });
	});

	it('when the new key reads back wrong: it is removed, so the old store is read again', () => {
		seedFixture();
		const before = snapshot();
		const real = localStorage.setItem.bind(localStorage);
		vi.spyOn(localStorage, 'setItem').mockImplementation((k: string, v: string) => {
			real(k, k === RECIPES_KEY ? v.slice(0, -2) + ']' : v);
		});
		expect(load()).toMatchObject({ kind: 'refused', reason: 'write-failed', key: RECIPES_KEY });
		vi.restoreAllMocks();
		expect(localStorage.getItem(RECIPES_KEY)).toBeNull();
		for (const k of OLD_KEYS) expect(localStorage.getItem(k)).toBe(before[k]);
	});

	it('when a rewrite of the new store reads back wrong: the stored text is put back', () => {
		seedFixture();
		load();
		const stored = JSON.parse(localStorage.getItem(RECIPES_KEY)!) as unknown[];
		const prior = JSON.stringify([...stored, oldRecipe('recipe:restored')]);
		localStorage.setItem(RECIPES_KEY, prior);
		const real = localStorage.setItem.bind(localStorage);
		let first = true;
		vi.spyOn(localStorage, 'setItem').mockImplementation((k: string, v: string) => {
			// The rewrite lands damaged; the put-back lands as written.
			real(k, k === RECIPES_KEY && first ? '[]' : v);
			if (k === RECIPES_KEY) first = false;
		});
		expect(load()).toMatchObject({ kind: 'refused', reason: 'write-failed', key: RECIPES_KEY });
		vi.restoreAllMocks();
		expect(localStorage.getItem(RECIPES_KEY)).toBe(prior);
	});
});
