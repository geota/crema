/**
 * `#lib/brew/load-verdict.js` — whether an action loads a profile (#607): the
 * core's rules (`de1_domain::load_verdict`), read by every entry point so
 * none picks its own default.
 *
 *  - {@link loadProfile}: an explicit load (Profiles "Load", History "Load
 *    profile only", a library save's "Load now") goes ahead, or is refused
 *    with the pick lock's note while a shot or a guided brew runs, as Brew's
 *    picker is (#650). It reads what runs itself, so no caller can forget.
 *    On the recipe boot the core's pick gate decides instead (`pick-gate.ts`).
 *  - {@link saveLoadPlan}: whether a save loads what it saved, by where it
 *    was saved and the same lock (#646, #611).
 *
 * A core call that fails refuses: nothing loads on a guess.
 */
import {
	HeadlessSource,
	PickTarget,
	SaveOrigin,
	type BrewPickLockInput,
	type DialInPlan,
	type PickOrigin,
	type PickRequest,
	type ProfileLoadVerdict,
	type SaveLoadPlan
} from '#lib/core/crema-core.js';
import { profileLoadVerdictJson, saveLoadPlanJson } from '#lib/wasm/de1_wasm.js';
import { getCremaUiState } from '#lib/state/ui-state.svelte.js';
import { getGuidedBrewStore } from './session.svelte.js';
import { brewPickLock, getBrewSelectionStore, guidedBrewRunning } from './selection.svelte.js';
import { bootedRecipeApp, bootedRecipeView } from '#lib/state/app-boot.svelte.js';
import { getRecipeStore } from './recipes.svelte.js';
import { runLive } from './recipe-run.svelte';
import { getBeanStore } from '#lib/bean/store.svelte.js';
import { getProfileStore } from '#lib/profiles/index.js';
import { toast } from '#lib/components/shared/toast.svelte.js';
import { recipeBootGate } from './pick-gate';
import { LIBRARY_HELD, recipeBootPick } from './recipe-picks';
import { ordinaryLibraryWritable, whenRecipeChangesSaved } from '#lib/history-db/recipe-capture.js';
import { requestRecipeGrinder } from '#lib/grinder/apply.js';

export { SaveOrigin };

/**
 * What runs now, as the pick lock reads it: a DE1 shot or its start (as on
 * Android: `shotInProgress || shotStarting`), and a guided brew on this device.
 */
export function currentPickLockInput(): BrewPickLockInput {
	const ui = getCremaUiState().current;
	return {
		shotRunning: ui.shotInProgress || ui.shotStarting,
		// A guided brew on the old facade, or a recipe run on the core (armed doesn't lock, §3.4).
		guidedBrewRunning: guidedBrewRunning(getGuidedBrewStore().phase) || runLive(bootedRecipeView())
	};
}

/** The core's verdict on an explicit profile load under `lock`. */
export function profileLoadVerdict(lock: BrewPickLockInput): ProfileLoadVerdict {
	try {
		return JSON.parse(profileLoadVerdictJson(JSON.stringify({ lock }))) as ProfileLoadVerdict;
	} catch {
		return { load: false, message: "Couldn't load the profile" };
	}
}

/** The core's plan for a save from `origin` under `lock`: load it, or offer "Load now". */
export function saveLoadPlan(origin: SaveOrigin, lock: BrewPickLockInput): SaveLoadPlan {
	try {
		return JSON.parse(saveLoadPlanJson(JSON.stringify({ origin, lock }))) as SaveLoadPlan;
	} catch {
		return { load: false, offerLoadNow: true };
	}
}

/**
 * Load profile `id` (make it the active one, which goes to the DE1), unless a
 * shot or a guided brew holds the pick: then nothing changes and the lock's
 * note is shown. Whether it loaded.
 */
export function loadProfile(id: string): boolean {
	// On the recipe boot the core's gate decides, and a load ends a recipe armed or between steps, with Undo (§3.4).
	const pick = recipeBootPick(
		{ target: PickTarget.LibraryLoad, id, origin: { kind: 'profilesLoad' } },
		getProfileStore().get(id)?.name ?? '',
		() => getProfileStore().setActive(id)
	);
	if (pick !== undefined) return pick;
	const verdict = profileLoadVerdict(currentPickLockInput());
	if (!verdict.load) {
		toast.info(verdict.message ?? "Couldn't load the profile");
		return false;
	}
	getProfileStore().setActive(id);
	return true;
}

/**
 * Brew recipe `id` (the Library card's Brew, recipes-unified §5.1; History's
 * Make again, §4.6): Brew's selection, as its picker makes it
 * ({@link pickBrewRecipe}), and the foot's one Start arms and starts it.
 * False, with what to finish, when the gate refuses. `origin`: who asks.
 */
export function brewRecipe(id: string, origin: PickOrigin = { kind: 'picker' }): boolean {
	// On the facade the old pick lock decides first; on the recipe boot the gate, in the pick.
	if (!bootedRecipeApp() && !askRecipePick(id, origin).allowed) return false;
	return pickBrewRecipe(id, origin);
}

/**
 * A person picked recipe `id` in Brew's picker. On the recipe boot the core's
 * gate decides (§3.4): refused while something is being made; a run armed or
 * between steps is ended first, with Undo. On the facade the
 * picker's own lock decides. Whether it was picked.
 */
export function pickBrewRecipe(id: string, origin: PickOrigin = { kind: 'picker' }): boolean {
	const pick = recipeBootPick({ target: PickTarget.Recipe, id, origin }, recipeName(id), () => selectRecipe(id, origin));
	if (pick !== undefined) return pick;
	selectRecipe(id, origin);
	return true;
}

/**
 * Show on Brew the recipe `id` its editor just saved, or its duplicate: a
 * pick as in the picker, except that it sets no grinder. Refused, the recipe
 * is saved all the same.
 */
export function pickSavedRecipe(id: string): void {
	const select = () => getBrewSelectionStore().pickRecipe(id);
	if (recipeBootPick({ target: PickTarget.Recipe, id, origin: { kind: 'picker' } }, recipeName(id), select) !== undefined) return;
	if (!brewPickLock(currentPickLockInput())?.recipesLocked) select();
}

/**
 * "Start from this shot" (#610) on the recipe boot: the plan's pick, before
 * any part of it is applied, so a refusal changes nothing. Whether to apply
 * the rest: once the recipe it left is saved, as the bag and the grinder are
 * the library's, and unless something else was picked meanwhile. The facade's
 * plan has its lock already.
 */
export async function pickDialIn(plan: DialInPlan): Promise<boolean> {
	if (!bootedRecipeApp()) return true;
	if ((plan.beanId || plan.grinderId) && !ordinaryLibraryWritable()) {
		toast.info(LIBRARY_HELD);
		return false;
	}
	const origin: PickOrigin = { kind: 'makeAgain' };
	const { profileId, beanId } = plan;
	const selection = getBrewSelectionStore();
	const profiles = getProfileStore();
	const request: PickRequest = profileId
		? { target: PickTarget.Profile, id: profileId, origin }
		: beanId
			? { target: PickTarget.Bag, id: beanId, origin }
			: { target: PickTarget.Grinder, id: plan.grinderId ?? '', origin };
	const name = (profileId ? profiles.get(profileId)?.name : beanId ? getBeanStore().getBean(beanId)?.name : null) ?? '';
	const pick = recipeBootPick(request, name, () => {
		if (profileId) selection.pickProfile(profileId);
	});
	if (!pick) return false;
	await whenRecipeChangesSaved();
	return !profileId || (selection.recipeId === null && profiles.activeId === profileId);
}

/**
 * A person picked profile `id` in Brew's picker: Espresso, the recipe cleared.
 * The core's gate decides on the recipe boot, as for a recipe. Whether it was
 * picked.
 */
export function pickBrewProfile(id: string): boolean {
	const selection = getBrewSelectionStore();
	const pick = recipeBootPick(
		{ target: PickTarget.Profile, id, origin: { kind: 'picker' } },
		getProfileStore().get(id)?.name ?? '',
		() => selection.pickProfile(id)
	);
	if (pick !== undefined) return pick;
	selection.pickProfile(id);
	return true;
}

/**
 * A home automation hub picked profile `id` over MQTT (#1322): what Brew
 * shows from now on, as when it is picked here. The core's gate decides on
 * the recipe boot, the profile lock on the facade. `null` once picked, or
 * why not: nothing changed then.
 */
export function pickProfileForHub(id: string): string | null {
	if (!getProfileStore().get(id)) return 'That profile is gone';
	const selection = getBrewSelectionStore();
	let why: string | null = null;
	const pick = recipeBootPick(
		{ target: PickTarget.Profile, id, origin: { kind: 'headless', content: HeadlessSource.Mqtt } },
		'',
		() => selection.pickProfile(id),
		(message) => (why = message)
	);
	if (pick !== undefined) return why;
	const verdict = profileLoadVerdict(currentPickLockInput());
	if (!verdict.load) return verdict.message ?? "Couldn't load the profile";
	selection.pickProfile(id);
	return null;
}

/** Select recipe `id` on Brew and submit its grinder settings (#861). A save or a duplicate sets no grinder ({@link pickSavedRecipe}). */
function selectRecipe(id: string, origin: PickOrigin): void {
	getBrewSelectionStore().pickRecipe(id);
	requestRecipeGrinder(id, origin);
}

function recipeName(id: string): string {
	return getRecipeStore().get(id)?.name ?? getBrewSelectionStore().runnableDocRecipes.find((r) => r.id === id)?.name ?? '';
}

/** Whether {@link brewRecipe} would pick now; says what to finish when not. Picks nothing. */
export const mayBrewRecipe = (id: string, origin: PickOrigin): boolean => askRecipePick(id, origin).allowed;

function askRecipePick(id: string, origin: PickOrigin): { allowed: boolean; endsRun: boolean } {
	const gate = recipeBootGate({ target: PickTarget.Recipe, id, origin });
	if (gate === undefined) {
		const lock = brewPickLock(currentPickLockInput());
		if (lock?.recipesLocked) toast.info(lock.note);
		return { allowed: !lock?.recipesLocked, endsRun: false };
	}
	if (!gate.allowed) toast.info(gate.message ?? "Couldn't check what's running");
	return gate;
}

/**
 * Load profile `id`, called `name`, that a save just wrote (`make`: how), as
 * {@link saveLoadPlan} says for `origin`. On the recipe boot the core's gate
 * decides whether a profile not in use yet may load, and ends the recipe it
 * leaves, with Undo; refused, the plan offers "Load now" with what to finish.
 */
export function loadSaved(id: string, name: string, origin: SaveOrigin, make: () => void = () => getProfileStore().setActive(id)): SaveLoadPlan {
	const gated = bootedRecipeApp() != null && getProfileStore().activeId !== id;
	const plan = saveLoadPlan(origin, gated ? { shotRunning: false, guidedBrewRunning: false } : currentPickLockInput());
	if (!plan.load) return plan;
	let note = '';
	const pick = gated
		? recipeBootPick({ target: PickTarget.LibraryLoad, id, origin: { kind: 'saveAsNew' } }, name, make, (message) => (note = message))
		: undefined;
	if (pick === false) return { load: false, offerLoadNow: true, note };
	if (pick === undefined) make();
	return plan;
}

/** "Saved “name”", with the lock's note when it held the load back. */
export function savedMessage(name: string, plan: Pick<SaveLoadPlan, 'note'>): string {
	return plan.note ? `Saved “${name}” · ${plan.note}` : `Saved “${name}”`;
}

/** Show a save's message, with "Load now" when the plan offers it. */
export function showSaved(name: string, profileId: string, plan: SaveLoadPlan): void {
	const message = savedMessage(name, plan);
	if (plan.offerLoadNow) toast.action(message, 'Load now', () => void loadProfile(profileId));
	else toast.success(message);
}
