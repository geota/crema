/**
 * `#lib/brew/quick-save.js` — what Quick Controls' **Save** writes
 * (save-boundaries review F1, 2026-11-21). The rule is the core's
 * (`de1_domain::quick_save`, REVIEW-CORE M2), so web and Android read one
 * plan:
 *
 *  - Brew's grind differs from the active bag's saved grind for the active
 *    grinder (#488) → the grind goes to that (bag, grinder) row, through the
 *    core's `save_bag_grind` (added if missing, the star never changes). No
 *    profile copy and no name prompt.
 *  - The recipe dials (dose, yield, brew temp, pre-infusion) differ from the
 *    active profile → a **custom** profile is updated in place (Undo in the
 *    message, and "Save as new…" beside Save); a **built-in** is read-only,
 *    so it is copied under a name the user gives. The copy is made active
 *    unless a shot or a guided brew holds the pick (the core's
 *    `activateCopy`, #611): then it is saved, and the message offers "Load
 *    now".
 *  - A recipe is armed and the cup has values for its steps → they go to the
 *    recipe instead, with Undo; "Save to profile instead…" is the plan with
 *    `toProfile` (settings-layering §2.9, #1390).
 *  - Nothing differs → Save is off. With no profile, Save still saves the
 *    grind.
 *
 * The Undo of an in-place Save is the core's too (`quick_save_undo`): each
 * part comes back only while it still holds what the Save wrote. The shell
 * keeps the name prompt, the store writes, the baked profile and the
 * message wording.
 */

import type { Bean } from '#lib/bean/index.js';
import {
	DEFAULT_GRIND_SCALE,
	formatGrind,
	NO_GRINDER_ID,
	type BagGrind,
	type Grinder,
	type GrindSave
} from '#lib/bean/grinder.js';
import {
	QuickSaveProfileKind,
	QuickSaveProfileWrite,
	QuickSaveUndoOutcome,
	type BrewPickLockInput,
	type GrinderSyncSettings,
	type QuickSaveRecipe,
	type QuickSavePlan as CorePlan,
	type QuickSaveUndo as CoreUndo,
	type QuickSaveUndoPlan
} from '#lib/core/crema-core.js';
import { quickSavePlanJson, quickSaveUndoJson } from '#lib/wasm/de1_wasm.js';
import type { RecipeRow } from './recipes.svelte.js';
import type { CremaProfile, ProfileFingerprintOverrides } from '#lib/profiles/index.js';

export { QuickSaveProfileKind, QuickSaveProfileWrite, QuickSaveUndoOutcome };

/** What Save would write, for the state on screen: the core's plan, with the grinder it names. */
export type QuickSavePlan = Omit<CorePlan, 'grind'> & {
	/** Brew's grind as the bag stores it, when it differs from the bag's for the active grinder; else `null`. */
	readonly grind: string | null;
	/** The active grinder the grind is saved for (`null` = the "no grinder" slot). */
	readonly grinder: Grinder | null;
};

/**
 * The plan for the active `bean`, the active `grinder`, Brew's grind
 * (`brewGrind` as text, `null` = not set), the active `profile` and its
 * `overrides` — normalized by the core's lifecycle rule
 * (`normalizeCupChanges`), so a dial back at the profile's own value is
 * no change. No grind on Brew is no grind change either. `lock` is what runs
 * now (`currentPickLockInput`): it decides whether a copy is made active.
 */
export function quickSavePlan(input: {
	bean: Bean | null;
	grinder: Grinder | null;
	brewGrind: string | null;
	profile: CremaProfile | null;
	overrides: ProfileFingerprintOverrides;
	lock: BrewPickLockInput;
	/** What `grinder` is set to now while the connected grinder is linked to
	 *  it (`app.grinderSettingsFor`): a speed or preset change alone is a
	 *  change Save writes (#1099 review). */
	grinderSettings?: GrinderSyncSettings | null;
	/** The armed recipe with this cup's values in it (`app.recipeToSave`). */
	recipe?: QuickSaveRecipe | null;
	/** "Save to profile instead…". */
	toProfile?: boolean;
}): QuickSavePlan {
	const { bean, grinder, brewGrind, profile, lock } = input;
	const core = JSON.parse(
		quickSavePlanJson(
			JSON.stringify({
				bag: bean ?? undefined,
				grinder: grinder ?? undefined,
				brewGrind: brewGrind ?? undefined,
				profile: profile
					? {
							id: profile.id,
							name: profile.name,
							kind: profile.source === 'custom' ? QuickSaveProfileKind.Custom : QuickSaveProfileKind.Builtin
						}
					: undefined,
				recipeOverrides: profile ? input.overrides : {},
				lock,
				grinderSettings: input.grinderSettings ?? undefined,
				recipe: input.recipe ?? undefined,
				toProfile: input.toProfile
			})
		)
	) as CorePlan;
	return { ...core, grind: core.grind ?? null, grinder };
}

/** The stores and core rules a Save writes through. */
export interface QuickSaveDeps {
	readonly beans: {
		getBean(id: string): Bean | null;
		/** The core's grind save onto the (bag, grinder) row; stored only when it changed. */
		saveBagGrind(beanId: string, grinder: Grinder | null, grind: string): GrindSave | null;
		/** Store a bag the core produced (an Undo's row put back), as it set `updatedAt`. */
		storeBagFromCore(bean: Bean): void;
	};
	readonly profiles: {
		get(id: string): CremaProfile | undefined;
		save(profile: CremaProfile): void;
		setActive(id: string | null): void;
	};
	/** The recipe library, for a Save to the armed recipe. */
	readonly recipes?: {
		doc(id: string): RecipeRow | null;
		/** Store it; false when storage refused. */
		putDoc(doc: RecipeRow & { id: string }): boolean;
		/** Store it as the person's own recipe called `name`: its id, or null when storage refused. */
		saveCopy(doc: RecipeRow, name: string): string | null;
	};
	/**
	 * Show on Brew the copy a Save made of `from`. What to finish first when a
	 * brew or shot holds the pick; `null` once it is picked.
	 */
	readonly pickRecipeCopy?: (id: string, name: string, from: string) => string | null;
	/** The dial baked into a profile exactly as a shot runs it (`effectiveCremaProfile`). */
	readonly bake: (profile: CremaProfile, qc: ProfileFingerprintOverrides) => CremaProfile;
	readonly newId: () => string;
	/**
	 * A copy this Save makes active, just before it is: the core ends this
	 * cup as saved to it first (#662), so the pick ends nothing.
	 */
	readonly beforeActivate?: (copy: CremaProfile) => void;
	/**
	 * Ask before a copy is made active, which `make` does (the recipe boot's
	 * pick gate, X69). What to finish when it isn't; `null` when it is.
	 * Absent: the plan's own lock has decided.
	 */
	readonly pickCopy?: (copy: CremaProfile, make: () => void) => string | null;
}

/** What an in-place Save replaced, for its Undo. */
export interface QuickSaveUndo {
	/** What the core compares: the body and the grind row the Save wrote. */
	readonly core: CoreUndo;
	/** The profile's body before the Save: what Undo stores back. `null` when a recipe was saved. */
	readonly previous: CremaProfile | null;
	/** What the core is told of a recipe's Save, and of its Undo. */
	readonly cup?: unknown;
}

export interface QuickSaveResult {
	readonly message: string;
	/** Set for an in-place profile update: the message offers Undo. */
	readonly undo: QuickSaveUndo | null;
	/** Set for a copy the lock held back: the message offers "Load now" for it. */
	readonly loadNow: { readonly profileId: string } | { readonly recipeId: string } | null;
	/**
	 * The profile an in-place Save wrote, as stored: this cup was saved to
	 * it (the shell tells the core, #662). `null` for a copy (told before it
	 * is made active, or held back) or a grind-only Save.
	 */
	readonly savedInPlace: CremaProfile | null;
	/** The recipe the Save wrote, as stored, for the core (`app.recipeSaved`). */
	readonly savedRecipe: { readonly doc: RecipeRow; readonly cup: unknown } | null;
}

/**
 * Run Save for `plan`. The recipe goes to the active `profile`: in place for
 * a custom one unless `asNew`; a built-in, or `asNew`, becomes a copy named
 * `copyName`, made active when the plan's `activateCopy` says so; so does a
 * built-in recipe (#1215). A copy without a name writes nothing (the prompt
 * asks first), nor does a plan with nothing to save: `null`.
 */
export function runQuickSave(
	plan: QuickSavePlan,
	deps: QuickSaveDeps,
	opts: {
		profile: CremaProfile | null;
		overrides: ProfileFingerprintOverrides;
		copyName?: string | null;
		asNew?: boolean;
	}
): QuickSaveResult | null {
	if (!plan.enabled) return null;
	const recipe = plan.writesRecipe;
	const copying =
		recipe && (plan.profileWrite === QuickSaveProfileWrite.Copy || (opts.asNew === true && plan.offersSaveAsNew));
	const name = opts.copyName?.trim() || null;
	if ((copying || plan.recipe?.copy) && name === null) return null;
	const profile = opts.profile;
	if (recipe && (profile == null || profile.id !== plan.profileId)) return null;
	// Everything that can fail first: nothing is written unless all of it can be.
	const baked = recipe && profile ? deps.bake(profile, opts.overrides) : null;

	const parts: string[] = [];
	let undo: QuickSaveUndo | null = null;
	let loadNow: QuickSaveResult['loadNow'] = null;
	let copyHeld = plan.copyLoadNote ?? null;
	let savedInPlace: CremaProfile | null = null;
	let savedRecipe: QuickSaveResult['savedRecipe'] = null;
	const { recipe: toRecipe } = plan;
	if (toRecipe?.copy && deps.recipes) {
		const id = deps.recipes.saveCopy(toRecipe.doc as RecipeRow, name!);
		if (id === null) throw new Error("Couldn't write the library");
		parts.push(`Saved “${name}”`);
		// A drink that isn't finished goes on: picking the copy would end it.
		if (toRecipe.keepRun !== true) {
			copyHeld = deps.pickRecipeCopy?.(id, name!, toRecipe.id) ?? null;
			if (copyHeld !== null) loadNow = { recipeId: id };
		}
	} else if (toRecipe && deps.recipes) {
		const before = deps.recipes.doc(toRecipe.id);
		if (!before) return null;
		if (!deps.recipes.putDoc(toRecipe.doc as RecipeRow & { id: string })) throw new Error("Couldn't write the library");
		const doc = plain(deps.recipes.doc(toRecipe.id)!);
		savedRecipe = { doc, cup: toRecipe.cup };
		const name = toRecipe.name || 'recipe';
		undo = {
			core: {
				profileId: '',
				profileName: name,
				writtenProfile: null,
				recipe: { id: toRecipe.id, name, before: plain(before), written: doc }
			},
			previous: null,
			cup: toRecipe.cup
		};
		parts.push(`Saved to ${name}`);
	}
	if (baked && profile) {
		if (copying) {
			const copy: CremaProfile = {
				...baked,
				source: 'custom',
				id: deps.newId(),
				name: name!,
				pinned: false,
				lastUsed: null
			};
			deps.profiles.save(copy);
			parts.push(`Saved “${name}”`);
			let active = plan.activateCopy;
			if (active) {
				const make = () => {
					deps.beforeActivate?.(copy);
					deps.profiles.setActive(copy.id);
				};
				copyHeld = deps.pickCopy ? deps.pickCopy(copy, make) : (make(), null);
				active = copyHeld === null;
			}
			if (!active) loadNow = { profileId: copy.id };
		} else {
			deps.profiles.save(baked);
			savedInPlace = deps.profiles.get(profile.id) ?? baked;
			undo = {
				core: {
					profileId: profile.id,
					profileName: profile.name,
					writtenProfile: plain(deps.profiles.get(profile.id) ?? baked)
				},
				previous: plain(profile)
			};
			parts.push(`“${profile.name}” updated`);
		}
	}
	if (plan.grind !== null && plan.beanId != null) {
		const before = deps.beans.getBean(plan.beanId);
		const beforeRow = before ? plain(rowFor(before, plan.grinderId)) : undefined;
		const saved = deps.beans.saveBagGrind(plan.beanId, plan.grinder, plan.grind);
		// A message only when the saved value changed.
		if (saved?.changed) {
			const where = plan.grinder ? `${plan.beanName} · ${plan.grinder.name}` : plan.beanName;
			const value = formatGrind(plan.grind, plan.grinder?.scale ?? DEFAULT_GRIND_SCALE);
			parts.push(`${parts.length === 0 ? 'Grind' : 'grind'} ${value} saved to ${where}`);
			if (undo) {
				undo = {
					...undo,
					core: {
						...undo.core,
						grind: {
							beanId: plan.beanId,
							grinderId: plan.grinderId ?? NO_GRINDER_ID,
							before: beforeRow,
							written: plain(rowFor(saved.bean, plan.grinderId)),
							grindsWereNone: before?.grinds == null
						}
					}
				};
			}
		}
	}
	if (parts.length === 0) return null;
	// Why the copy wasn't loaded, last: "Saved “X” · grind … · Finish the current shot first".
	if ((loadNow || toRecipe?.keepRun) && copyHeld) parts.push(copyHeld);
	return { message: parts.join(' · '), undo, loadNow, savedInPlace, savedRecipe };
}

/**
 * Undo an in-place Save through the core's `quick_save_undo`: the profile's
 * body comes back only while it is still the body the Save wrote (a later
 * pin, rename or edit stands), and the bag's grind only while that one
 * (bag, grinder) row is still the one written.
 */
export function undoQuickSave(
	u: QuickSaveUndo,
	deps: Pick<QuickSaveDeps, 'beans' | 'profiles' | 'recipes'>,
	nowMs = Date.now()
): { profileRestored: boolean; /** As stored again. */ recipeRestored: RecipeRow | null; outcome: QuickSaveUndoOutcome; message: string } {
	const recipeId = u.core.recipe?.id;
	const nowRecipe = recipeId ? (deps.recipes?.doc(recipeId) ?? null) : null;
	const nowProfile = u.previous ? deps.profiles.get(u.core.profileId) : undefined;
	const nowBag = u.core.grind ? deps.beans.getBean(u.core.grind.beanId) : null;
	const out = JSON.parse(
		quickSaveUndoJson(
			JSON.stringify({ undo: u.core, nowProfile: nowProfile ?? null, nowBag: nowBag ?? undefined, nowRecipe }),
			nowMs
		)
	) as QuickSaveUndoPlan;
	if (out.restoreProfile && u.previous) deps.profiles.save(u.previous);
	if (out.restoreRecipe && !deps.recipes?.putDoc(out.restoreRecipe as RecipeRow & { id: string })) {
		throw new Error("Couldn't write the library");
	}
	if (out.restoreBean) {
		// The core puts a bag that had no saved grinds back to none (`grindsWereNone`,
		// #488 follow-up 44), so the migration still runs for it (PLAN follow-up 13).
		deps.beans.storeBagFromCore(out.restoreBean as Bean);
	}
	return {
		profileRestored: out.restoreProfile,
		recipeRestored: recipeId && out.restoreRecipe ? (deps.recipes?.doc(recipeId) ?? null) : null,
		outcome: out.outcome,
		message: undoMessage(out.outcome, u.core.profileName)
	};
}

/** The Undo's message for how it came out. */
function undoMessage(outcome: QuickSaveUndoOutcome, name: string): string {
	switch (outcome) {
		case QuickSaveUndoOutcome.Undone:
			return 'Save undone';
		case QuickSaveUndoOutcome.ProfileOnly:
			return `“${name}” put back; the grind changed since, not undone`;
		case QuickSaveUndoOutcome.GrindOnly:
			return `Grind put back; “${name}” changed since, not undone`;
		case QuickSaveUndoOutcome.NotUndone:
			return `“${name}” changed since; not undone`;
	}
}

/** The bag's row for `grinderId` (`undefined` = the "no grinder" slot), or `undefined` (the core's absent). */
function rowFor(bean: { grinds?: BagGrind[] | null }, grinderId: string | undefined): BagGrind | undefined {
	const id = grinderId ?? NO_GRINDER_ID;
	return bean.grinds?.find((g) => g.grinderId === id) ?? undefined;
}

/** A plain copy of a (possibly reactive) row, as stored. */
function plain<T>(row: T): T {
	return row === undefined ? row : (JSON.parse(JSON.stringify(row)) as T);
}
