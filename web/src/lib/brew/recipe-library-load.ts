/**
 * `#lib/brew/recipe-library-load` — reading the web recipe store into the
 * unified library (recipes-unified §8, slice R10).
 *
 * The core decides what to read (`recipe_store_load`, through `recipeCall`):
 * when `crema.recipes.v1` exists the old store is ignored; when only the old
 * `crema.brewRecipes.v1` exists, every guided brew is migrated, and each
 * per-method default pointer becomes `lastUsedAt` on its recipe (or, for a
 * built-in, an entry in `builtinLastUsedAt`). This module is the shell's
 * half: it reads the raw keys, hands them over, and writes what comes back.
 *
 * {@link RECIPE_STORE_V2} is on from R10, with the screens that read the
 * new shape (§8, Arch 3): `RecipeStore` loads through here.
 *
 * The rules, so no recipe is ever lost:
 * - **The old keys are never written or removed.** They stay, read-only, for
 *   one release.
 * - **Nothing is migrated from a store that can't be read.** A damaged or
 *   unreadable key (new or old) refuses the load and writes nothing; no
 *   value is quarantined here, so the caller decides what the user sees.
 * - **Verified before it is written.** The library to write is loaded again
 *   as the new store: it must need no further write, keep every id the input
 *   held (less the core's legacy cleanup), and keep the row count.
 * - **The new key is written last.** It is the commit point: once it exists
 *   the old store is never read again, so `builtinLastUsedAt` (the only
 *   record of a pointer at a built-in, #930) is written first. An attempt
 *   cut off before the new key lands is simply redone on the next load.
 * - **Read back after writing.** If the stored text isn't what was written,
 *   the key is put back as it was (removed when the migration created it, so
 *   the old store is read again next time).
 * - **Idempotent.** A second load reads the new key, the core asks for no
 *   write, and nothing is written.
 */

import type { StoreLoadNotes } from '#lib/core/crema-core.js';
import { recipeCall } from '#lib/wasm/de1_wasm.js';
import { isJsonObject, writeRaw } from '#lib/utils/storage.js';

/** The unified library: a list of opaque recipe rows, each the core's to read. */
export const RECIPES_KEY = 'crema.recipes.v1';
/** Built-in id → Unix ms: when a default pointer last named that built-in (#930). */
export const BUILTIN_LAST_USED_KEY = 'crema.recipes.builtinLastUsed.v1';
/** The old guided-brew store, read-only once migrated. */
export const OLD_RECIPES_KEY = 'crema.brewRecipes.v1';
/** The old per-method default pointers: method → recipe id. */
export const OLD_POINTERS_KEY = 'crema.brewRecipes.lastUsed.v1';

/** Whether the web reads and writes the unified store (on from R10, §8). */
export const RECIPE_STORE_V2 = true;

/** What `recipe_store_load` answers (core `StoreLoadOutput`). */
interface StoreLoadOutput {
	library: unknown[];
	writeNew: boolean;
	builtinLastUsedAt: Record<string, number>;
	notes: StoreLoadNotes;
}

/** Why a load wrote nothing and left the stores as they are. */
export type LoadRefusal =
	| 'unavailable' // storage can't be read at all
	| 'damaged' // a key holds text that isn't JSON, or not the expected shape
	| 'core' // the core refused the input
	| 'unverified' // the library to write failed its check
	| 'write-failed'; // the write didn't land (quota, refused key) or read back wrong

/** {@link loadRecipeLibrary}'s answer. */
export type LibraryLoad =
	| {
			readonly kind: 'ready';
			/** The library, as the new store's rows. */
			readonly library: unknown[];
			/** Built-in id → its `lastUsedAt` (from the stored key, or this migration). */
			readonly builtinLastUsedAt: Record<string, number>;
			/** For the "Your guided brews are recipes now" notice. */
			readonly notes: StoreLoadNotes;
			/** Whether this load migrated the old store (new key absent before). */
			readonly migrated: boolean;
			/** Whether this load wrote the new key. */
			readonly wrote: boolean;
			/** The stored built-in times couldn't be read (they read as none). */
			readonly builtinUnread: boolean;
	  }
	| {
			readonly kind: 'refused';
			readonly reason: LoadRefusal;
			/** Which key, when one is to blame. */
			readonly key?: string;
	  };

/** Options for {@link loadRecipeLibrary}. */
export interface LoadOptions {
	/** Unix ms: the migration time. */
	readonly now: number;
	/** Write what the core asks for. `false` is a dry run that writes nothing. */
	readonly persist: boolean;
}

type Raw = { kind: 'absent' } | { kind: 'loaded'; value: unknown; raw: string } | { kind: 'bad'; reason: LoadRefusal };

/** Read `key` without side effects: no quarantine, no blocking. */
function readRaw(key: string): Raw {
	let raw: string | null;
	try {
		if (typeof localStorage === 'undefined') return { kind: 'bad', reason: 'unavailable' };
		raw = localStorage.getItem(key);
	} catch {
		return { kind: 'bad', reason: 'unavailable' };
	}
	if (raw == null) return { kind: 'absent' };
	try {
		return { kind: 'loaded', value: JSON.parse(raw) as unknown, raw };
	} catch {
		return { kind: 'bad', reason: 'damaged' };
	}
}

function call(input: unknown): StoreLoadOutput | null {
	try {
		return JSON.parse(recipeCall('recipe_store_load', JSON.stringify(input))) as StoreLoadOutput;
	} catch {
		return null;
	}
}

/** The ids of `rows` that have one. */
function ids(rows: readonly unknown[]): string[] {
	return rows.flatMap((r) =>
		isJsonObject(r) && typeof r.id === 'string' ? [r.id] : []
	);
}

/**
 * Whether `out` keeps everything `input` held: every row (less the ids the
 * legacy cleanup dropped) and every id, and loading it again as the new
 * store asks for no write (so the next load writes nothing).
 */
function verified(input: readonly unknown[], out: StoreLoadOutput, now: number): boolean {
	const dropped = new Set(out.notes.droppedIds);
	const expected = input.filter(
		(r) => !(isJsonObject(r) && typeof r.id === 'string' && dropped.has(r.id))
	);
	if (out.library.length !== expected.length) return false;
	const have = new Set(ids(out.library));
	if (!ids(expected).every((id) => have.has(id))) return false;
	const again = call({ newRecipes: out.library, oldRecipes: null, pointers: {}, now });
	return again != null && !again.writeNew && again.library.length === out.library.length;
}

/** Write `raw` to `key` and read it back; whether it holds exactly `raw`. */
function writeExact(key: string, raw: string): boolean {
	if (!writeRaw(key, raw)) return false;
	try {
		return localStorage.getItem(key) === raw;
	} catch {
		return false;
	}
}

/** Put `key` back to `prior` (its text before this load), or remove it when it had none. */
function putBack(key: string, prior: string | null): void {
	try {
		if (prior == null) localStorage.removeItem(key);
		else localStorage.setItem(key, prior);
	} catch {
		// Storage is failing: the next load starts from whatever is there.
	}
}

/** The stored `builtinLastUsedAt`, dropping any entry that isn't a number. */
function storedBuiltinTimes(): Record<string, number> | null {
	const r = readRaw(BUILTIN_LAST_USED_KEY);
	if (r.kind === 'absent') return {};
	if (r.kind === 'bad' || !isJsonObject(r.value)) return null;
	return Object.fromEntries(
		Object.entries(r.value).filter(([, t]) => typeof t === 'number' && Number.isFinite(t))
	) as Record<string, number>;
}

/**
 * Read the web recipe store as the unified library, migrating the old store
 * when the new one doesn't exist yet. See the module docs for the rules.
 */
export function loadRecipeLibrary(opts: LoadOptions): LibraryLoad {
	const fresh = readRaw(RECIPES_KEY);
	if (fresh.kind === 'bad') return { kind: 'refused', reason: fresh.reason, key: RECIPES_KEY };
	if (fresh.kind === 'loaded' && !Array.isArray(fresh.value)) {
		return { kind: 'refused', reason: 'damaged', key: RECIPES_KEY };
	}

	let input: unknown[];
	let request: unknown;
	if (fresh.kind === 'loaded') {
		input = fresh.value as unknown[];
		request = { newRecipes: input, oldRecipes: null, pointers: {}, now: opts.now };
	} else {
		const old = readRaw(OLD_RECIPES_KEY);
		if (old.kind === 'bad') return { kind: 'refused', reason: old.reason, key: OLD_RECIPES_KEY };
		if (old.kind === 'loaded' && !Array.isArray(old.value)) {
			return { kind: 'refused', reason: 'damaged', key: OLD_RECIPES_KEY };
		}
		const ptr = readRaw(OLD_POINTERS_KEY);
		if (ptr.kind === 'bad') return { kind: 'refused', reason: ptr.reason, key: OLD_POINTERS_KEY };
		if (ptr.kind === 'loaded' && !isJsonObject(ptr.value)) {
			return { kind: 'refused', reason: 'damaged', key: OLD_POINTERS_KEY };
		}
		input = old.kind === 'loaded' ? (old.value as unknown[]) : [];
		// A pointer is a method → id string; anything else never named a recipe.
		const pointers =
			ptr.kind === 'loaded'
				? Object.fromEntries(
						Object.entries(ptr.value as Record<string, unknown>).filter(
							([, id]) => typeof id === 'string'
						)
					)
				: {};
		request = {
			newRecipes: null,
			oldRecipes: old.kind === 'loaded' ? input : null,
			pointers,
			now: opts.now
		};
	}

	const out = call(request);
	if (out == null) return { kind: 'refused', reason: 'core' };
	const migrated = fresh.kind === 'absent' && out.writeNew;

	// A migration replaces the built-in times; otherwise they are the stored
	// ones. Unreadable, they only order the defaults: the library still loads,
	// and the caller keeps the key aside or refuses it.
	const stored = migrated ? null : storedBuiltinTimes();
	const builtinUnread = !migrated && stored == null;
	const builtinLastUsedAt = migrated ? out.builtinLastUsedAt : (stored ?? {});
	const ready = (wrote: boolean): LibraryLoad => ({
		kind: 'ready',
		library: out.library,
		builtinLastUsedAt,
		notes: out.notes,
		migrated,
		wrote,
		builtinUnread
	});

	if (!out.writeNew || !opts.persist) return ready(false);
	if (!verified(input, out, opts.now)) return { kind: 'refused', reason: 'unverified' };

	const priorNew = fresh.kind === 'loaded' ? fresh.raw : null;
	if (migrated) {
		// Before the commit point: an attempt cut off here is redone in full.
		if (!writeExact(BUILTIN_LAST_USED_KEY, JSON.stringify(builtinLastUsedAt))) {
			return { kind: 'refused', reason: 'write-failed', key: BUILTIN_LAST_USED_KEY };
		}
	}
	// The commit point.
	if (!writeExact(RECIPES_KEY, JSON.stringify(out.library))) {
		putBack(RECIPES_KEY, priorNew);
		return { kind: 'refused', reason: 'write-failed', key: RECIPES_KEY };
	}
	return ready(true);
}
