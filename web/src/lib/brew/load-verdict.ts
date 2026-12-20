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
	PickTarget,
	SaveOrigin,
	type BrewPickLockInput,
	type PickOrigin,
	type ProfileLoadVerdict,
	type SaveLoadPlan
} from '#lib/core/crema-core.js';
import { profileLoadVerdictJson, saveLoadPlanJson } from '#lib/wasm/de1_wasm.js';
import { getCremaUiState } from '#lib/state/ui-state.svelte.js';
import { getGuidedBrewStore } from './session.svelte.js';
import { brewPickLock, getBrewSelectionStore, guidedBrewRunning } from './selection.svelte.js';
import { bootedRecipeApp, bootedRecipeView } from '#lib/state/app-boot.svelte.js';
import { runLive } from './recipe-run.svelte';
import { getProfileStore } from '#lib/profiles/index.js';
import { toast } from '#lib/components/shared/toast.svelte.js';
import { endRunForPick, recipeBootGate } from './pick-gate';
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
	// On the recipe boot the core's gate decides, and a load ends an armed run (§3.4).
	const gate = recipeBootGate({ target: PickTarget.LibraryLoad, id, origin: { kind: 'profilesLoad' } });
	if (gate) {
		if (!gate.allowed) {
			toast.info(gate.message ?? "Couldn't load the profile");
			return false;
		}
		if (gate.endsRun) void endRunForPick();
		getProfileStore().setActive(id);
		return true;
	}
	const verdict = profileLoadVerdict(currentPickLockInput());
	if (!verdict.load) {
		toast.info(verdict.message ?? "Couldn't load the profile");
		return false;
	}
	getProfileStore().setActive(id);
	return true;
}

/**
 * Brew recipe `id` (the Library card's Brew, recipes-unified §5.1): the
 * core's gate decides, as Brew's picker does; a pick it allows is Brew's
 * selection, and the foot's one Start arms and starts it. A pick between
 * steps ends that run first (§3.4). False, with what to finish, when the
 * gate refuses. On the facade the old pick lock decides. `origin`: who
 * asks (History's Make again, §4.6).
 */
export function brewRecipe(id: string, origin: PickOrigin = { kind: 'picker' }): boolean {
	const gate = askRecipePick(id, origin);
	if (!gate.allowed) return false;
	// An armed run is replaced by the next arm; only a live one is ended.
	if (gate.endsRun && runLive(bootedRecipeApp()?.localRecipeView)) void endRunForPick();
	pickBrewRecipe(id, origin);
	return true;
}

/**
 * A person picked recipe `id` and may: select it on Brew and submit its
 * grinder settings (#861). A save or a duplicate that selects its recipe
 * isn't a pick and sets no grinder.
 */
export function pickBrewRecipe(id: string, origin: PickOrigin = { kind: 'picker' }): void {
	getBrewSelectionStore().pickRecipe(id);
	requestRecipeGrinder(id, origin);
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
