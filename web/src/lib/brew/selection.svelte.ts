/**
 * `#lib/brew/selection` — Brew's selection and the mode it decides (brew
 * modes spec §2, §4).
 *
 * Brew selects either a DE1 profile (**Espresso**, the DE1 dashboard) or a
 * brew recipe (**Manual**, the guided brew). The rules are the core's
 * (`brew_selection`); this store keeps what the shell stores:
 *
 * - the profile key it always had, `crema.profiles.activeId.v1`, owned by
 *   the profile store and still "the profile Espresso uses";
 * - the recipe key beside it, {@link RECIPE_KEY}, set while a recipe is
 *   selected.
 *
 * A pick in Brew's picker goes through {@link BrewSelectionStore.pickProfile}
 * or {@link BrewSelectionStore.pickRecipe} (the core's
 * `pick_brew_selection`): a profile clears the recipe, a recipe keeps the
 * profile. Other ways the profile key changes (a bag's linked profile, a
 * saved edit) leave the recipe alone, as the core's remote rule does.
 *
 * Like the profile key, the recipe key is not followed across tabs: it is
 * what this tab's Brew shows.
 */

import type {
	BrewPickLock,
	BrewPickLockInput,
	BrewRecipe,
	BrewSelection,
	BrewSelectionView,
	RecipeSummary,
	StoredBrewSelection
} from '#lib/core/crema-core.js';
import { BrewMode, BrewSelectionKind } from '#lib/core/crema-core.js';
import { getProfileStore } from '#lib/profiles/index.js';
import { isIdOrNull, readJson, writeJson } from '#lib/utils/storage.js';
import {
	brewPickLockJson,
	brewSelectionViewJson,
	pickBrewSelectionJson,
	recipeSummaryJson
} from '#lib/wasm/de1_wasm.js';
import { getRecipeStore, type DocRecipe } from './recipes.svelte';
import { appBoot } from '#lib/state/app-boot.svelte.js';
import type { GuidedBrewPhase } from './session.svelte';

/** The recipe Brew has selected, beside the profile key. */
export const RECIPE_KEY = 'crema.profiles.activeRecipeId.v1';

/** The view of nothing selected (and the fallback if the core can't read). */
const ESPRESSO: BrewSelectionView = { mode: BrewMode.Espresso };

export class BrewSelectionStore {
	/** The stored recipe id; `null` = none. */
	recipeId = $state<string | null>(readJson<string | null>(RECIPE_KEY, null, { valid: isIdOrNull }));

	private readonly profiles = getProfileStore();
	private readonly recipes = getRecipeStore();

	/** The selection and its mode (the core's `brew_selection`). */
	readonly view: BrewSelectionView = $derived.by(() => {
		const id = this.recipeId;
		try {
			return JSON.parse(
				brewSelectionViewJson(
					JSON.stringify({
						activeProfileId: this.profiles.activeId ?? undefined,
						activeRecipeId: id ?? undefined,
						recipeLive: id != null && (this.recipes.get(id) != null || this.docRecipeOf(id) != null)
					})
				)
			) as BrewSelectionView;
		} catch {
			return ESPRESSO;
		}
	});

	/** Brew's mode. */
	get mode(): BrewMode {
		return this.view.mode;
	}

	/** True in Manual. */
	get manual(): boolean {
		return this.view.mode === BrewMode.Manual;
	}

	/** The selected recipe while in Manual, else `null`. */
	readonly recipe: BrewRecipe | null = $derived.by(() => {
		const sel = this.view.selection;
		return sel?.kind === BrewSelectionKind.Recipe ? (this.recipes.get(sel.id) ?? null) : null;
	});

	/**
	 * Stored recipes only the recipe boot's runner brews (a machine step, a
	 * tea, mixed steps; Android #1066): all of them on the recipe boot, none
	 * on the facade, whose guided brew can't run them.
	 */
	get runnableDocRecipes(): DocRecipe[] {
		return appBoot.kind === 'recipes' ? this.recipes.docOnlyRows : [];
	}

	private docRecipeOf(id: string): DocRecipe | null {
		return this.runnableDocRecipes.find((r) => r.id === id) ?? null;
	}

	/**
	 * The recipe the recipe boot's runner brews: the selected recipe, or the
	 * selected doc-only one. Null in Espresso.
	 */
	readonly runnerRecipe: DocRecipe | null = $derived.by(() => {
		const sel = this.view.selection;
		if (sel?.kind !== BrewSelectionKind.Recipe) return null;
		const r = this.recipes.get(sel.id);
		return r ? { id: r.id, name: r.name, method: r.method } : this.docRecipeOf(sel.id);
	});

	/** The selected recipe's header summary. */
	readonly summary: RecipeSummary | null = $derived(this.recipe ? recipeSummary(this.recipe) : null);

	/** Pick a DE1 profile: Espresso, the recipe cleared. */
	pickProfile(id: string): void {
		this.store(this.pick({ kind: BrewSelectionKind.Profile, id }));
		if (this.profiles.activeId !== id) this.profiles.setActive(id);
	}

	/** Pick a recipe: Manual, the profile kept for Espresso. */
	pickRecipe(id: string): void {
		this.store(this.pick({ kind: BrewSelectionKind.Recipe, id }));
	}

	/** No recipe: Espresso, the profile as it is (an Undo back to it, #1226). */
	clearRecipe(): void {
		this.store({ activeProfileId: this.profiles.activeId ?? undefined, activeRecipeId: undefined });
	}

	/**
	 * The core's own selection (`Event::StoreSelection`, recipes-unified
	 * §3.6): a run's prepared Shot step stores its profile key and the run's
	 * recipe key. Persistence only: the core already holds the profile
	 * (#1057). One no longer in the library shows as no profile, never as the
	 * one before it, which the DE1 doesn't hold.
	 */
	adoptStored(stored: StoredBrewSelection): void {
		const profileId = stored.activeProfileId;
		const gone = this.profiles.loaded && !this.profiles.get(profileId ?? '');
		if (profileId) this.profiles.storeActiveId(gone ? null : profileId);
		if (stored.activeRecipeId) this.store(stored);
	}

	private pick(pick: BrewSelection): StoredBrewSelection {
		const stored: StoredBrewSelection = {
			activeProfileId: this.profiles.activeId ?? undefined,
			activeRecipeId: this.recipeId ?? undefined
		};
		return JSON.parse(pickBrewSelectionJson(JSON.stringify({ stored, pick }))) as StoredBrewSelection;
	}

	private store(next: StoredBrewSelection): void {
		const id = next.activeRecipeId ?? null;
		if (id === this.recipeId) return;
		this.recipeId = id;
		writeJson(RECIPE_KEY, id);
	}
}

/** A recipe's header summary (the core's `recipe_summary`). */
export function recipeSummary(recipe: BrewRecipe): RecipeSummary | null {
	try {
		return JSON.parse(recipeSummaryJson(JSON.stringify(recipe))) as RecipeSummary;
	} catch {
		return null;
	}
}

/** A guided brew runs on this device: armed, running or paused (not done). */
export function guidedBrewRunning(phase: GuidedBrewPhase): boolean {
	return phase === 'armed' || phase === 'running' || phase === 'paused';
}

/**
 * The picker lock (§4, the core's `brew_pick_lock`): a shot disables the
 * profile rows, a guided brew every row. `null` = the rows are enabled.
 */
export function brewPickLock(input: BrewPickLockInput): BrewPickLock | null {
	try {
		const out = brewPickLockJson(JSON.stringify(input));
		return out == null ? null : (JSON.parse(out) as BrewPickLock);
	} catch {
		return null;
	}
}

let store: BrewSelectionStore | null = null;

/** The app's selection store, created on first use (after the core loads). */
export function getBrewSelectionStore(): BrewSelectionStore {
	store ??= new BrewSelectionStore();
	return store;
}
