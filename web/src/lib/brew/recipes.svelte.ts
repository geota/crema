/**
 * `#lib/brew/recipes` — the guided-brew recipe library (issue #10).
 *
 * A recipe is a named multi-stage plan for a brew method (core
 * `BrewRecipe`, typeshared). Two kinds live side by side:
 *
 * - **Built-ins** — the core's credited catalogue (`builtin_brew_recipes`:
 *   Hoffmann, Kasuya, AeroPress, Stumptown, Hario …), bundled with the app
 *   and read-only, like the built-in DE1 profiles. Never persisted here and
 *   never written to a backup; "Duplicate to edit" makes an editable copy
 *   credited "Adapted from …". They can be hidden, never deleted. The DE1's
 *   drinks (`builtin_drinks`, #1488) are built-ins too, but only the step
 *   editor and the runner read them ({@link RecipeStore.drinkRows}).
 * - **User recipes** — shell-persisted like beans (`localStorage` via the
 *   shared storage helpers), soft-deleted with tombstones so a future sync
 *   can reconcile.
 *
 * User recipes live in the unified library (`crema.recipes.v1`, see
 * {@link RecipeStore}). A method's default is its most recently used recipe,
 * moved by running one on Brew or by Profiles' "Make default". Unused, a
 * method falls back to its default built-in (`default_builtin_recipe_id`);
 * methods without one (espresso, drip, free text) have no default.
 */

import type {
	BrewRecipe,
	BrewStep,
	RecipeTimeEstimate,
	StoreLoadNotes
} from '#lib/core/crema-core.js';
import { BrewStepKind, PickerLayout, PickerRole, StepAdvance } from '#lib/core/crema-core.js';
import type { DrinkProfile, DrinkProfiles, RecipeLibraryQuery, RecipeLibraryView, RecipePickerView, RecipeSummary, RunDetailRecipe } from '#lib/core/crema-core.js';
import {
	isJsonObject,
	noteStoreHealth,
	readStore,
	writeJsonChecked,
	writeRaw
} from '#lib/utils/storage.js';
import {
	blankRecipeJson,
	builtinBrewRecipesJson,
	defaultBuiltinRecipeId,
	duplicateRecipeJson,
	isBuiltinRecipe as wasmIsBuiltinRecipe,
	recipeCall,
	recipeEstimatedDurationJson,
	recipePlannedPourTotalGJson
} from '#lib/wasm/de1_wasm.js';
import { getBeanStore } from '#lib/bean/store.svelte.js';
import { getProfileStore } from '#lib/profiles/store.svelte.js';
import { getCustomMethodStore, isCustomMethodId } from './custom-methods.svelte';
import { methodLabel } from './methods';
import { BUILTIN_LAST_USED_KEY, OLD_POINTERS_KEY, RECIPES_KEY, loadRecipeLibrary } from './recipe-library-load';

/** The hidden built-in ids (unchanged by the unified library). */
export const HIDDEN_KEY = 'crema.brewRecipes.hiddenBuiltins.v1';
/** Built-in id → `pinRank`: the built-ins that are favorites (X108). They have no stored row to hold it. */
export const BUILTIN_PINS_KEY = 'crema.recipes.builtinPins.v1';
/**
 * The migration notice still to show (recipes-unified §5.1, §5.2):
 * `{ count }`, written once when the old store is migrated, removed when it
 * is dismissed. One key, so one dismissal hides the Library's and the
 * picker's copies.
 */
export const MIGRATION_NOTICE_KEY = 'crema.recipes.migrationNotice.v1';

/** Mint a `recipe:<uuid-v7>` id via the core, with a boot fallback. */
export function recipeId(): string {
	if (typeof window !== 'undefined') {
		const cached = (window as { __cremaWasmCore?: { newRecipeId?: () => string } })
			.__cremaWasmCore;
		if (cached?.newRecipeId) {
			try {
				return cached.newRecipeId();
			} catch {
				// Fall through.
			}
		}
	}
	const rnd =
		typeof crypto !== 'undefined' && 'randomUUID' in crypto
			? crypto.randomUUID()
			: Math.random().toString(36).slice(2) + Date.now().toString(36);
	return `recipe:${rnd}`;
}

let builtinCache: readonly BrewRecipe[] | null = null;

/** The core's credited built-in catalogue, parsed once. */
export function builtinRecipes(): readonly BrewRecipe[] {
	builtinCache ??= JSON.parse(builtinBrewRecipesJson()) as BrewRecipe[];
	return builtinCache;
}

/** A recipe's free-text notes as saved: trimmed, and absent when blank
 *  (the editor's "Notes" field — filter, water recipe, grinder …). */
export function cleanRecipeNotes(raw: string | null | undefined): string | undefined {
	const t = raw?.trim();
	return t ? t : undefined;
}

/** Whether `id` names a built-in (read-only) recipe — core catalogue membership. */
export function isBuiltinRecipe(id: string): boolean {
	return wasmIsBuiltinRecipe(id);
}

/**
 * A brand-new recipe for the editor's "+ New recipe" door — the core's
 * `blank_recipe` (preset numbers, one pour, no credit) named with the UI
 * label ("Chemex recipe"); for a custom method, `blank_recipe_for_style`
 * ("ORB recipe"). NOT persisted until saved.
 */
export function newRecipeFor(method: string): BrewRecipe {
	// A custom method starts from its style's shape (core `blank_recipe_for_style`).
	if (isCustomMethodId(method)) {
		const own = getCustomMethodStore().blankRecipe(method, recipeId());
		if (own) return own;
	}
	const recipe = JSON.parse(blankRecipeJson(method, recipeId(), Date.now())) as BrewRecipe;
	// "V60 / pourover" reads clumsy as a recipe name — take the first word.
	return { ...recipe, name: `${methodLabel(recipe.method).split(' / ')[0]} recipe` };
}

/**
 * A recipe's estimated run time — the core's
 * `BrewRecipe::estimated_duration`: the sum of every step's duration (a
 * drawdown's expected time included, no hidden windows for untimed
 * steps), `openEnded` when some step holds for an unknown time. `null`
 * when no step has a duration (moka): show no estimate at all.
 */
export function recipeEstimate(recipe: BrewRecipe): RecipeTimeEstimate | null {
	const json = recipeEstimatedDurationJson(JSON.stringify(recipe));
	return json == null ? null : (JSON.parse(json) as RecipeTimeEstimate);
}

/**
 * The estimate as display text — "3:00", or "2:45+" when open-ended —
 * for the library card's "~…" and the guided panel's "of about …";
 * `null` = show nothing. Same rule as Android's `recipeEstimateLabel`.
 */
export function recipeEstimateLabel(recipe: BrewRecipe): string | null {
	const e = recipeEstimate(recipe);
	return e == null ? null : `${brewClock(e.totalMs)}${e.openEnded ? '+' : ''}`;
}

/**
 * Whether a step's duration is an expectation, not a countdown — the
 * core's `BrewStep::has_expected_duration` (a tap-to-finish drawdown with
 * a duration). The session never advances or cues it on time; the panel
 * shows "about 0:40 left", then "+0:12 over".
 */
export function hasExpectedDuration(step: BrewStep | undefined): boolean {
	return (
		step != null &&
		step.kind === BrewStepKind.Drawdown &&
		step.advance === StepAdvance.Manual &&
		step.durationS != null
	);
}

/**
 * The recipe's planned cumulative pour total, grams — the core's
 * `BrewRecipe::planned_pour_total_g` (largest finite step target), or
 * `null` when no step has one. The editor's "250 g planned" check.
 */
export function plannedPourTotalG(recipe: BrewRecipe): number | null {
	return recipePlannedPourTotalGJson(JSON.stringify(recipe)) ?? null;
}

/**
 * A session clock: "m:ss", or "h:mm:ss" from an hour up (the cold brew's
 * 12-hour steep reads "12:00:00", not "720:00").
 */
export function brewClock(ms: number): string {
	const total = Math.max(0, Math.floor(ms / 1000));
	const h = Math.floor(total / 3600);
	const m = Math.floor((total % 3600) / 60);
	const s = String(total % 60).padStart(2, '0');
	return h > 0 ? `${h}:${String(m).padStart(2, '0')}:${s}` : `${m}:${s}`;
}

/** The `recipeMeta` backup line: default pointers, hidden built-ins and built-in favorites. */
export interface RecipeBackupMeta {
	defaults: Record<string, string>;
	hiddenBuiltins: string[];
	/** Built-in id → `pinRank`. A backup from before has none. */
	builtinPins: Record<string, number>;
}

/** A stored library row: opaque JSON, the core's to read (§2.1). */
export type RecipeRow = Record<string, unknown> & { id?: unknown };

/**
 * A recipe by id, name and method only (Android's `DocRecipe`): a stored
 * recipe today's guided-brew screens can't show (a machine step, a tea), or
 * what the recipe runner shows of any recipe it brews. `method` is null for
 * a recipe of mixed steps.
 */
export interface DocRecipe {
	id: string;
	name: string;
	method: string | null;
	/** The icon picked for it, by name. */
	icon?: string | null;
	/** One of the library's built-in drinks: read-only, changed only through a copy (#1488). */
	builtin?: boolean;
	/** A built-in drink's one-line description. */
	notes?: string | null;
	/** Where a built-in drink's amounts come from. */
	credit?: string | null;
	sourceUrl?: string | null;
}

/** One stored row as today's screens read it (core `recipe_legacy_views`). */
interface LegacyRow {
	id: string | null;
	name: string | null;
	method: string | null;
	/** The icon picked for it, by name. */
	icon?: string;
	/** The row as a `BrewRecipe`; `null` when it can't be shown whole. */
	recipe: BrewRecipe | null;
	pinRank: number | null;
	lastUsedAt: number | null;
	updatedAt: number | null;
	deletedAt: number | null;
	opaque: boolean;
	/** Why an opaque row can't be made, for its card. */
	unusable?: string;
}

/** A stored recipe this build can't read: the Library lists it, and it can only be deleted. */
export interface UnusableRecipe {
	id: string;
	name: string;
	/** "Needs a newer Crema". */
	why: string;
}

function call<T>(fn: string, input: unknown): T {
	return JSON.parse(recipeCall(fn, JSON.stringify(input))) as T;
}

/** The active bag's linked profile and the one selected on Brew, each while the library has it. */
function drinkProfiles(): DrinkProfiles {
	const profiles = getProfileStore();
	const named = (id: string | null | undefined): DrinkProfile | undefined => {
		const p = id ? profiles.get(id) : undefined;
		return p && { id: p.id, name: p.name };
	};
	return { bean: named(getBeanStore().activeBean?.linkedProfileId), brew: named(profiles.activeId) };
}

/** The profiles each Shot step of a recipe can run now, by step id, the first to use first (the core's rule). */
export function shotProfileIds(docJson: string): Record<string, string[]> {
	try {
		return call('shot_profile_ids', { doc: JSON.parse(docJson), profiles: drinkProfiles() });
	} catch {
		return {};
	}
}

/** A built-in in the stored shape (built-ins don't change, so each is converted once). */
const builtinDocs = new Map<string, RecipeRow | null>();
function builtinDoc(r: BrewRecipe): RecipeRow | null {
	if (!builtinDocs.has(r.id)) {
		let doc: RecipeRow | null = null;
		try {
			doc = call<RecipeRow>('recipe_from_legacy', { recipe: r, nextPinRank: 0 });
		} catch {
			doc = null;
		}
		builtinDocs.set(r.id, doc);
	}
	return builtinDocs.get(r.id) ?? null;
}

const isRow = (v: unknown): v is RecipeRow => isJsonObject(v);
const isNotice = (v: unknown): v is { count: number } =>
	isJsonObject(v) && typeof v.count === 'number' && Number.isInteger(v.count) && v.count > 0;

/** The user-facing name of a recipe store key, for its notices. */
function whatOf(key: string): string {
	return key === OLD_POINTERS_KEY || key === BUILTIN_LAST_USED_KEY ? 'recipe defaults' : 'brew recipes';
}
const isTimes = (v: unknown): v is Record<string, number> => isJsonObject(v);

/** `pins` without what isn't a built-in's rank. */
function builtinRanks(pins: Record<string, unknown> | undefined): Record<string, number> {
	return Object.fromEntries(
		Object.entries(pins ?? {}).filter((p): p is [string, number] => isBuiltinRecipe(p[0]) && Number.isInteger(p[1]) && (p[1] as number) >= 0)
	);
}

/**
 * The recipe library — a Svelte 5 `$state` class; obtain the singleton
 * with {@link getRecipeStore}.
 *
 * It stores the unified library (`crema.recipes.v1`, recipes-unified §8):
 * opaque rows only the core reads, loaded through `recipe_store_load`
 * ({@link loadRecipeLibrary}), which migrates the old guided-brew store once
 * and leaves it in place, read-only. Today's screens still read
 * `BrewRecipe`s: each row is projected for them by the core, and a row they
 * can't show whole (an opaque row, a recipe from a newer Crema) is kept and
 * never offered to them, so it can't be saved back without its fields.
 *
 * A method's default is its most recently used recipe (`lastUsedAt`, or
 * `builtinLastUsedAt` for a built-in), else its default built-in.
 */
export class RecipeStore {
	private rows = $state.raw<RecipeRow[]>([]);
	private builtinLast = $state<Record<string, number>>({});
	private hidden = $state<string[]>([]);
	private builtinPins = $state.raw<Record<string, number>>({});
	/** Whether this load wrote the new store, or still has to (a failed write). */
	private committed = true;
	/** A store that couldn't be read: nothing is written over it this session. */
	private frozen = false;
	/** The migration's notes, when this load migrated the old store. */
	migrationNotes = $state<StoreLoadNotes | null>(null);
	/** How many guided brews the migration notice names, until it is dismissed. */
	migrationNotice = $state<number | null>(null);

	/** Each row as today's screens read it, in stored order. */
	private readonly views: LegacyRow[] = $derived.by(() => {
		if (this.rows.length === 0) return [];
		try {
			return call<LegacyRow[]>('recipe_legacy_views', { rows: this.rows });
		} catch {
			return [];
		}
	});

	/**
	 * The built-in drinks as the core runs them, each Shot pinned to the
	 * active bag's linked profile, else the one selected on Brew
	 * (`builtin_drinks`, #1488). Never stored: they follow both.
	 */
	private readonly drinkDocs: (RecipeRow & { id: string; name: string })[] = $derived.by(() => {
		try {
			return call<(RecipeRow & { id: string; name: string })[]>('builtin_drinks', drinkProfiles());
		} catch {
			return [];
		}
	});

	/** Every built-in in the stored shape, with the `pinRank` this device keeps for it. */
	private readonly builtinRows: (RecipeRow & { id: string })[] = $derived.by(() =>
		[...builtinRecipes().map(builtinDoc), ...this.drinkDocs].flatMap((doc) => {
			if (!doc) return [];
			const id = doc.id as string;
			const rank = this.builtinPins[id];
			return [{ ...doc, id, ...(rank == null ? {} : { pinRank: rank }) }];
		})
	);

	constructor() {
		const hidden = readStore<string[]>(HIDDEN_KEY, { what: 'hidden recipes list', valid: Array.isArray });
		this.hidden = hidden.kind === 'loaded' ? hidden.value : [];
		const pins = readStore<Record<string, number>>(BUILTIN_PINS_KEY, { what: 'favorite recipes list', valid: isJsonObject });
		this.builtinPins = builtinRanks(pins.kind === 'loaded' ? pins.value : undefined);
		this.load();
		const notice = readStore<{ count: number }>(MIGRATION_NOTICE_KEY, { what: 'recipe notice', valid: isNotice });
		this.migrationNotice = notice.kind === 'loaded' ? notice.value.count : null;
	}

	/** Hide the migration notice, everywhere it shows. */
	dismissMigrationNotice(): void {
		this.migrationNotice = null;
		try {
			localStorage.removeItem(MIGRATION_NOTICE_KEY);
		} catch {
			// Shown again next load: harmless.
		}
	}

	/**
	 * Read the library (§8). A damaged key is kept aside first, the way
	 * every store's is, and the load runs again over what is left. A key
	 * storage won't read is refused (saving disabled), and so is the
	 * library: writing it would hide the rows that couldn't be read. A
	 * migration that couldn't write keeps the library in memory and writes
	 * it whole, built-in times first, at the next change.
	 */
	private load(): void {
		const now = Date.now();
		let r = loadRecipeLibrary({ now, persist: true });
		for (let i = 0; i < 3 && r.kind === 'refused' && r.reason === 'damaged' && r.key; i++) {
			// Kept aside under `<key>.corrupt` with a notice, then read again.
			readStore(r.key, { what: whatOf(r.key), valid: () => false });
			r = loadRecipeLibrary({ now, persist: true });
		}
		if (r.kind === 'refused') {
			if (r.key) readStore(r.key, { what: whatOf(r.key) });
			const dry = r.reason === 'write-failed' ? loadRecipeLibrary({ now, persist: false }) : r;
			if (dry.kind !== 'ready') {
				this.frozen = true;
				noteStoreHealth(RECIPES_KEY, 'unavailable');
				return;
			}
			r = dry;
			this.committed = !dry.migrated;
		}
		this.rows = r.library.filter(isRow);
		this.builtinLast = r.builtinLastUsedAt;
		// Unreadable built-in times: kept aside, or refused (never written over).
		if (r.builtinUnread) readStore(BUILTIN_LAST_USED_KEY, { what: whatOf(BUILTIN_LAST_USED_KEY), valid: isTimes });
		if (r.migrated && r.notes.migrated > 0) {
			this.migrationNotes = r.notes;
			// The guided brews a person sees: live and their own.
			const count = this.rows.filter((row) => row.deletedAt == null && typeof row.id === 'string' && !wasmIsBuiltinRecipe(row.id)).length;
			if (count > 0 && r.wrote) writeRaw(MIGRATION_NOTICE_KEY, JSON.stringify({ count }));
		}
		noteStoreHealth(RECIPES_KEY, 'ok');
		if (!r.builtinUnread) noteStoreHealth(BUILTIN_LAST_USED_KEY, 'ok');
	}

	/** The stored rows, tombstones and rows this build can't read included. */
	get libraryRows(): readonly RecipeRow[] {
		return this.rows;
	}

	/**
	 * The recipes a home automation hub can arm: the favorites that need the
	 * DE1, as the core's `recipe_menu` lists them. A hidden built-in keeps its
	 * star, but isn't offered, as with profiles.
	 */
	readonly hubMenu: readonly RecipeSummary[] = $derived.by(() => {
		try {
			return call<RecipeSummary[]>('recipe_menu', { records: this.viewRecords.filter((r) => !this.hidden.includes(r.id as string)) });
		} catch {
			return [];
		}
	});

	/** Built-in id → when it was last used on this device. */
	get builtinLastUsedAt(): Readonly<Record<string, number>> {
		return this.builtinLast;
	}

	/** Live (non-tombstoned) USER recipes today's screens can show, favorites first, then most recent. */
	get all(): BrewRecipe[] {
		return this.views
			.filter((v) => v.deletedAt == null && v.recipe != null)
			.map((v) => v.recipe as BrewRecipe)
			.sort(
				(a, b) =>
					Number(b.favourite ?? false) - Number(a.favourite ?? false) ||
					b.updatedAt - a.updatedAt
			);
	}

	/** Every built-in, hidden ones included (catalogue order). */
	get builtins(): readonly BrewRecipe[] {
		return builtinRecipes();
	}

	/** The built-ins not hidden by the user. */
	get visibleBuiltins(): BrewRecipe[] {
		return builtinRecipes().filter((r) => !this.hidden.includes(r.id));
	}

	/** The hidden built-in ids. */
	get hiddenBuiltinIds(): readonly string[] {
		return this.hidden;
	}

	isHidden(id: string): boolean {
		return this.hidden.includes(id);
	}

	/**
	 * What the recipe picker offers for `method`: the user's recipes, then
	 * the visible built-ins. The method's default and the current
	 * selection (`selectedId`) are always included, even when hidden.
	 */
	forMethod(method: string, selectedId?: string): BrewRecipe[] {
		const list = [
			...this.all.filter((r) => r.method === method),
			...this.visibleBuiltins.filter((r) => r.method === method)
		];
		for (const extra of [this.defaultFor(method), selectedId ? this.get(selectedId) : undefined]) {
			if (extra && extra.method === method && !list.some((r) => r.id === extra.id)) {
				list.push(extra);
			}
		}
		return list;
	}

	/**
	 * A recipe as the core runs it (the unified shape, JSON), by id: the
	 * stored row, or a built-in in the new shape. Null for an unknown id or a
	 * row this build can't read (it never runs, §2.9).
	 */
	docJson(id: string): string | null {
		const v = this.views.find((x) => x.id === id && x.deletedAt == null);
		if (v) {
			const row = this.rows.find((r) => r.id === id);
			return v.opaque || !row ? null : JSON.stringify(row);
		}
		const doc = this.builtinRows.find((r) => r.id === id);
		return doc ? JSON.stringify(doc) : null;
	}

	/** {@link docJson}, parsed: what the one editor opens (R11). */
	doc(id: string): (RecipeRow & { id: string }) | null {
		const json = this.docJson(id);
		return json ? (JSON.parse(json) as RecipeRow & { id: string }) : null;
	}

	/** Whether no recipe has this id any more: deleted, and not a built-in. */
	isGone(id: string): boolean {
		return !isBuiltinRecipe(id) && !this.rows.some((r) => r.id === id && r.deletedAt == null);
	}

	/**
	 * Every recipe, deleted ones and built-ins too, as History's Recipe
	 * section asks (§4.6). Null when the library couldn't be read: that says
	 * nothing about a recipe.
	 */
	get detailRows(): RunDetailRecipe[] | null {
		if (this.frozen) return null;
		return [
			...this.views.flatMap((v) =>
				v.id ? [{ id: v.id, name: v.name ?? '', deletedAt: v.deletedAt ?? undefined, unreadable: v.opaque }] : []
			),
			...[...builtinRecipes(), ...this.drinkDocs].map((r) => ({ id: r.id, name: r.name, unreadable: false }))
		];
	}

	/**
	 * The live stored recipes today's screens can't show (a Shot, Water or
	 * mixed recipe), by name: the one editor lists them on the recipe boot.
	 * A row this build can't read is left out (`unusableRows`).
	 */
	get docOnlyRows(): DocRecipe[] {
		return this.views
			.filter((v) => v.id && v.deletedAt == null && !v.opaque && v.recipe == null)
			.map((v) => ({ id: v.id as string, name: v.name ?? '', method: v.method ?? null, icon: v.icon }))
			.sort((a, b) => a.name.localeCompare(b.name));
	}

	/** The built-in drinks, hidden ones included, in the core's order (#1488). */
	get drinkRows(): DocRecipe[] {
		return this.drinkDocs.map((d) => ({
			id: d.id,
			name: d.name,
			method: null,
			icon: (d.icon as { name?: string } | null)?.name,
			builtin: true,
			notes: d.notes as string | null,
			credit: d.credit as string | null,
			sourceUrl: d.sourceUrl as string | null
		}));
	}

	/** The live stored recipes this build can't read, by name. */
	get unusableRows(): UnusableRecipe[] {
		return this.views
			.filter((v) => v.id && v.deletedAt == null && v.opaque)
			.map((v) => ({ id: v.id as string, name: v.name ?? '', why: v.unusable ?? '' }))
			.sort((a, b) => a.name.localeCompare(b.name));
	}

	/**
	 * Write a recipe from the one editor (create or replace by id) and
	 * persist. A built-in is never written: the editor saves a copy first.
	 */
	putDoc(doc: RecipeRow & { id: string }): boolean {
		if (isBuiltinRecipe(doc.id)) return false;
		const row = { ...doc, updatedAt: Date.now() };
		const idx = this.rows.findIndex((r) => r.id === doc.id);
		this.rows = idx >= 0 ? this.rows.map((r, i) => (i === idx ? row : r)) : [row, ...this.rows];
		return this.persist();
	}

	/**
	 * What the core's list views read (§5): the stored rows, then each
	 * built-in in the stored shape, with its rank and last use on this device.
	 */
	private get viewRecords(): RecipeRow[] {
		const builtins = this.builtinRows.map((doc) => {
			const last = this.builtinLast[doc.id];
			return last == null ? doc : { ...doc, lastUsedAt: last };
		});
		return [...this.rows, ...builtins];
	}

	/** Library › Recipes as the core orders and counts it; `null` when the core can't read the library. */
	libraryView(query: RecipeLibraryQuery): RecipeLibraryView | null {
		try {
			return call<RecipeLibraryView>('recipe_library_view', { records: this.viewRecords, hidden: [...this.hidden], query });
		} catch {
			return null;
		}
	}

	/** The picker's Recipes section as the core ranks it (pinned, then recent). */
	pickerView(layout: PickerLayout): RecipePickerView | null {
		try {
			return call<RecipePickerView>('recipe_picker_view', {
				records: this.viewRecords,
				hidden: [...this.hidden],
				layout,
				role: PickerRole.Local
			});
		} catch {
			return null;
		}
	}

	/**
	 * `list` in the library's one order (§5.1: pinned in the user's order,
	 * then by last made, then by name). Rows the core doesn't list (a
	 * selection no longer in the library) keep their place after it; with
	 * no answer from the core, `list` is returned as it came.
	 */
	inLibraryOrder<T extends { id: string }>(list: readonly T[]): T[] {
		const ids = this.libraryView({ text: '', showBuiltins: true, showHidden: true })?.ids;
		if (!ids) return [...list];
		const at = new Map(ids.map((id, i) => [id, i]));
		return list
			.map((r, i) => ({ r, i, k: at.get(r.id) ?? ids.length + i }))
			.sort((a, b) => a.k - b.k)
			.map(({ r }) => r);
	}

	/** A live user recipe today's screens can show, or a built-in, by id. */
	get(id: string): BrewRecipe | undefined {
		const v = this.views.find((x) => x.id === id && x.deletedAt == null);
		return v?.recipe ?? builtinRecipes().find((r) => r.id === id);
	}

	/**
	 * The default recipe for `method`: its most recently used recipe (one of
	 * the user's, or a built-in), else the method's default built-in, else
	 * nothing (espresso, drip, free text have no built-in).
	 */
	defaultFor(method: string): BrewRecipe | undefined {
		let best: { id: string; at: number } | null = null;
		for (const v of this.views) {
			if (v.recipe == null || v.deletedAt != null || v.method !== method || v.lastUsedAt == null) continue;
			if (!best || v.lastUsedAt > best.at) best = { id: v.recipe.id, at: v.lastUsedAt };
		}
		for (const r of builtinRecipes()) {
			const at = this.builtinLast[r.id];
			if (r.method !== method || at == null) continue;
			if (!best || at > best.at) best = { id: r.id, at };
		}
		const chosen = best ? this.get(best.id) : undefined;
		if (chosen) return chosen;
		const builtin = defaultBuiltinRecipeId(method);
		return builtin ? this.get(builtin) : undefined;
	}

	/** Whether `recipe` is its method's default. */
	isDefault(recipe: BrewRecipe): boolean {
		return this.defaultFor(recipe.method)?.id === recipe.id;
	}

	/** The rank a new favorite takes: after the last one, built-ins included (core `recipe_next_pin_rank`). */
	nextPinRank(): number {
		return call<number>('recipe_next_pin_rank', { records: this.viewRecords });
	}

	/** Whether recipe `id`, a built-in or the person's own, is a favorite. */
	isFavorite(id: string): boolean {
		return isBuiltinRecipe(id) ? this.builtinPins[id] != null : this.views.some((v) => v.id === id && v.pinRank != null);
	}

	/**
	 * Add recipe `id` to the favorites, after the others, or take it out: its
	 * card's star (X108). The same `pinRank` as the editor's switch; a
	 * built-in's is kept beside the library, so it needs no copy.
	 */
	setFavorite(id: string, on: boolean): void {
		if (this.isFavorite(id) === on) return;
		const rank = on ? this.nextPinRank() : null;
		if (!isBuiltinRecipe(id)) {
			if (this.setRow(id, { pinRank: rank })) this.persist();
			return;
		}
		const { [id]: _, ...rest } = this.builtinPins;
		this.builtinPins = rank == null ? rest : { ...rest, [id]: rank };
		writeJsonChecked(BUILTIN_PINS_KEY, this.builtinPins);
	}

	private indexOf(id: string): number {
		return this.views.findIndex((v) => v.id === id);
	}

	/** Create-or-replace a USER recipe by id; bumps `updatedAt` and persists. */
	upsert(recipe: BrewRecipe): void {
		if (isBuiltinRecipe(recipe.id)) return; // Built-ins are bundled, never stored.
		const idx = this.indexOf(recipe.id);
		const base = idx >= 0 ? this.rows[idx] : undefined;
		let row: RecipeRow;
		try {
			row = call<RecipeRow>('recipe_from_legacy', {
				recipe: { ...recipe, updatedAt: Date.now() },
				base,
				nextPinRank: this.nextPinRank()
			});
		} catch (e) {
			// A recipe the old editor couldn't show whole is never written over.
			console.warn('[recipes] not saved:', e);
			return;
		}
		this.rows = idx >= 0 ? this.rows.map((r, i) => (i === idx ? row : r)) : [row, ...this.rows];
		this.persist();
	}

	/**
	 * Clone `id` into an editable user recipe (core `duplicate_recipe`:
	 * fresh id, "<name> (copy)", credit "Adapted from …", same source) and
	 * persist it — the Profiles "Duplicate" / "Duplicate to edit" door.
	 */
	duplicate(id: string): BrewRecipe | undefined {
		const base = this.get(id);
		if (!base) return undefined;
		const copy = JSON.parse(
			duplicateRecipeJson(JSON.stringify(base), recipeId(), Date.now())
		) as BrewRecipe;
		this.upsert(copy);
		return this.get(copy.id) ?? copy;
	}

	/**
	 * A copy of stored recipe `id`, whatever its steps (core
	 * `recipe_row_copy`, {@link duplicate}'s rule on the document): its id, or
	 * null when it can't be read or stored.
	 */
	duplicateDoc(id: string): string | null {
		const row = this.doc(id);
		if (!row) return null;
		try {
			const copy = call<RecipeRow & { id: string }>('recipe_row_copy', { row, id: recipeId(), now: Date.now() });
			return this.putDoc(copy) ? copy.id : null;
		} catch {
			return null;
		}
	}

	/**
	 * Store `row` as the person's own recipe called `name`, by {@link duplicateDoc}'s
	 * rule: Brew's Save on a built-in (#1215). Its id, or null when storage refused.
	 */
	saveCopy(row: RecipeRow, name: string): string | null {
		const copy = call<RecipeRow & { id: string }>('recipe_row_copy', { row, id: recipeId(), now: Date.now() });
		return this.putDoc({ ...copy, name }) ? copy.id : null;
	}

	/** Set top-level times or the rank (null: none) on the row `id` (core `recipe_row_set`). */
	private setRow(id: string, set: { lastUsedAt?: number; deletedAt?: number; pinRank?: number | null }): boolean {
		const idx = this.indexOf(id);
		if (idx < 0) return false;
		try {
			const row = call<RecipeRow>('recipe_row_set', { row: this.rows[idx], ...set });
			this.rows = this.rows.map((r, i) => (i === idx ? row : r));
			return true;
		} catch {
			return false;
		}
	}

	/** Soft-delete (tombstone) a user recipe and persist. Built-ins can't be deleted. */
	remove(id: string): void {
		if (isBuiltinRecipe(id)) return;
		if (this.setRow(id, { deletedAt: Date.now() })) this.persist();
	}

	/** Hide a built-in from the library and pickers (reversible). */
	hide(id: string): void {
		if (!isBuiltinRecipe(id) || this.hidden.includes(id)) return;
		this.hidden = [...this.hidden, id];
		writeJsonChecked(HIDDEN_KEY, this.hidden);
	}

	/** Bring a hidden built-in back. */
	unhide(id: string): void {
		if (!this.hidden.includes(id)) return;
		this.hidden = this.hidden.filter((h) => h !== id);
		writeJsonChecked(HIDDEN_KEY, this.hidden);
	}

	/** Whether any recipe of `method` (the user's or a built-in) has been used. */
	private methodUsed(method: string): boolean {
		return (
			this.views.some((v) => v.method === method && v.lastUsedAt != null && v.deletedAt == null) ||
			builtinRecipes().some((r) => r.method === method && this.builtinLast[r.id] != null)
		);
	}

	/**
	 * Save a recipe from the editor. It becomes its method's default only
	 * when the method has neither a used recipe nor a built-in one (so
	 * saving a copy of a built-in never silently moves the default off the
	 * built-in); changing an existing default is the Profiles "Make
	 * default" door's job. A built-in handed in is saved as a copy instead
	 * (the editor never writes over the catalogue). Android's rule too.
	 * Returns the stored copy.
	 */
	saveEdit(recipe: BrewRecipe): BrewRecipe {
		const toSave = isBuiltinRecipe(recipe.id)
			? (JSON.parse(
					duplicateRecipeJson(JSON.stringify(recipe), recipeId(), Date.now())
				) as BrewRecipe)
			: recipe;
		const firstOfMethod = !this.methodUsed(toSave.method) && !defaultBuiltinRecipeId(toSave.method);
		this.upsert(toSave);
		if (firstOfMethod) this.touch(toSave);
		return this.get(toSave.id) ?? toSave;
	}

	/**
	 * Remember `recipe` as just used — run from Brew's Manual mode, or "Make
	 * default" in Profiles — so it becomes its method's default. A user
	 * recipe not yet stored is persisted; a built-in is remembered on this
	 * device only (`builtinLastUsedAt`, never backed up).
	 */
	touch(recipe: BrewRecipe): void {
		if (!isBuiltinRecipe(recipe.id) && this.indexOf(recipe.id) < 0) this.upsert(recipe);
		this.touchId(recipe.id);
	}

	/** Remember recipe `id` as just made, whatever its steps: the pickers' recent ones. */
	touchId(id: string): void {
		const now = Date.now();
		if (isBuiltinRecipe(id)) {
			this.builtinLast = { ...this.builtinLast, [id]: now };
			this.persistBuiltinTimes();
		} else if (this.setRow(id, { lastUsedAt: now })) this.persist();
	}

	// ── Backup ───────────────────────────────────────────────────

	/** Every stored row (tombstones and opaque rows included) — never a built-in. */
	backupRecipes(): RecipeRow[] {
		return this.rows;
	}

	/**
	 * The `recipeMeta` line: hidden and favorite built-ins, and each method's default
	 * when one was used, so a build from before the unified library still
	 * restores it.
	 */
	backupMeta(): RecipeBackupMeta {
		const defaults: Record<string, string> = {};
		const methods = new Set<string>();
		for (const v of this.views) if (v.method) methods.add(v.method);
		for (const r of builtinRecipes()) methods.add(r.method);
		for (const m of methods) {
			if (!this.methodUsed(m)) continue;
			const d = this.defaultFor(m);
			if (d) defaults[m] = d.id;
		}
		return { defaults, hiddenBuiltins: [...this.hidden], builtinPins: { ...this.builtinPins } };
	}

	/**
	 * Apply a backup's rows and `recipeMeta`. `wipe` replaces the library; a
	 * merge adds rows whose id isn't known and unions the hidden set
	 * (existing defaults win). Returns how many rows were added.
	 */
	applyBackup(recipes: readonly unknown[], meta: Partial<RecipeBackupMeta> | null, wipe: boolean): number {
		const base = wipe ? [] : this.ownRecipes;
		const known = new Set(base.map((r) => r.id));
		const added = recipes
			.filter(isRow)
			.filter((r) => typeof r.id === 'string' && !known.has(r.id) && !isBuiltinRecipe(r.id));
		const hidden = (meta?.hiddenBuiltins ?? []).filter((id) => isBuiltinRecipe(id));
		const defaults = wipe ? { ...(meta?.defaults ?? {}) } : {};
		if (wipe) this.builtinLast = {};
		this.restore([...added, ...base], {
			defaults,
			hidden: wipe ? hidden : [...new Set([...this.hidden, ...hidden])],
			pins: wipe ? (meta?.builtinPins ?? {}) : { ...meta?.builtinPins, ...this.builtinPins }
		});
		return added.length;
	}

	/** The user's own rows with an id: a restore plans against these. */
	get ownRecipes(): readonly (RecipeRow & { id: string })[] {
		return this.rows.filter((r): r is RecipeRow & { id: string } => typeof r.id === 'string');
	}

	/**
	 * The rows a restore leaves (either shape: an old-shape row from an older
	 * backup is migrated by the next load), and its defaults, hidden built-ins
	 * and built-in favorites when the plan applies them. Memory first, then the writes.
	 * Whether all landed.
	 */
	restore(
		recipes: readonly unknown[],
		meta: { defaults: Record<string, string>; hidden: string[]; pins: Record<string, number> } | null
	): boolean {
		// Rows without an id this store can't name (opaque, no id) stay.
		const unnamed = this.rows.filter((r) => typeof r.id !== 'string');
		let ok = writeRaw(RECIPES_KEY, JSON.stringify([...recipes.filter(isRow), ...unnamed]));
		if (ok) {
			// Migrate any old-shape row in place, verified, as a load does.
			const r = loadRecipeLibrary({ now: Date.now(), persist: true });
			if (r.kind === 'ready') this.rows = r.library.filter(isRow);
			else ok = false;
		}
		if (meta) {
			this.applyDefaults(meta.defaults);
			this.hidden = meta.hidden.filter((id) => isBuiltinRecipe(id));
			ok = writeJsonChecked(HIDDEN_KEY, this.hidden) && ok;
			this.builtinPins = builtinRanks(meta.pins);
			ok = writeJsonChecked(BUILTIN_PINS_KEY, this.builtinPins) && ok;
			ok = this.persist() && this.persistBuiltinTimes() && ok;
		}
		return ok;
	}

	/** A backup's per-method pointers, as last-used times (most recent first in method order). */
	private applyDefaults(defaults: Record<string, string>): void {
		const now = Date.now();
		let rank = 0;
		for (const id of Object.values(defaults)) {
			const at = now - rank++;
			if (isBuiltinRecipe(id)) this.builtinLast = { ...this.builtinLast, [id]: at };
			else this.setRow(id, { lastUsedAt: at });
		}
	}

	/** Write the built-in times; whether they landed. */
	private persistBuiltinTimes(): boolean {
		if (this.frozen) return false;
		return writeRaw(BUILTIN_LAST_USED_KEY, JSON.stringify(this.builtinLast));
	}

	/**
	 * Write the library whole. After a migration that couldn't write, the
	 * built-in times go first: the library is the commit point (§8).
	 */
	private persist(): boolean {
		if (this.frozen) return false;
		if (!this.committed && !this.persistBuiltinTimes()) return false;
		const ok = writeRaw(RECIPES_KEY, JSON.stringify(this.rows));
		if (ok) this.committed = true;
		return ok;
	}
}

let store: RecipeStore | null = null;
export function getRecipeStore(): RecipeStore {
	store ??= new RecipeStore();
	return store;
}

/** Tests: drop the shared store, so the next `getRecipeStore` loads afresh. */
export function resetRecipeStoreForTest(): void {
	store = null;
}
