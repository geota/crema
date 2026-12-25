/**
 * This device's picks on the recipe boot (recipes-unified §3.4, X69, #1226),
 * as Android's `RecipePicks`. The core decides a pick and ends the run it
 * leaves (`commit_pick`): one only armed is disarmed, one between steps gets
 * its End. The selection then changes here, in the same turn, and an Undo of
 * it is offered. Refused, nothing changes.
 *
 * Undo puts each part of the selection back if it is still as the pick left
 * it. The run stays ended: Undo arms and starts nothing.
 */
import { PickTarget, type PickRequest } from '#lib/core/crema-core.js';
import { bootedRecipeApp } from '#lib/state/app-boot.svelte.js';
import { getBeanStore } from '#lib/bean/store.svelte.js';
import { ordinaryLibraryWritable } from '#lib/history-db/recipe-capture.js';
import { getProfileStore } from '#lib/profiles/index.js';
import { dismissToast, toast } from '#lib/components/shared/toast.svelte.js';
import { CANT_CHECK, gateAnswer } from './pick-gate';
import { runArmedOrLive, runLive } from './recipe-run.svelte';
import { getBrewSelectionStore } from './selection.svelte.js';

/** The bean library waits for a recipe's change to be saved (Android's words). */
export const LIBRARY_HELD = 'A recipe shot is still being saved. Try again in a moment.';

/** What a pick can change. */
interface Selection {
	recipe: string | null;
	profile: string | null;
	bag: string | null;
}

function selection(): Selection {
	return {
		recipe: getBrewSelectionStore().recipeId,
		profile: getProfileStore().activeId,
		bag: getBeanStore().activeBeanId
	};
}

/** The offered Undo: its toast, and the selection before and after the pick. */
let undo: { seq: number; toast: number; before: Selection; after: Selection } | null = null;
let seq = 0;

/**
 * Make the pick `request`, called `name`: `make` changes the selection, once
 * the core has allowed it and ended the run it leaves. Whether it was made;
 * `refused` is told what to finish when not. `undefined` on the facade,
 * whose old rules the caller keeps.
 */
export function recipeBootPick(
	request: PickRequest,
	name: string,
	make: () => void,
	refused: (message: string) => void = (message) => void toast.info(message)
): boolean | undefined {
	const app = bootedRecipeApp();
	if (!app) return undefined;
	// Asked first: a pick that couldn't be made afterwards would have ended a recipe for nothing.
	if ((request.target === PickTarget.Bag || request.target === PickTarget.Grinder) && !ordinaryLibraryWritable()) {
		refused(LIBRARY_HELD);
		return false;
	}
	const run = app.localRecipeView;
	const before = selection();
	const answer = app.commitPick(request, make);
	if (answer != null && 'refused' in answer) {
		refused(answer.refused);
		return false;
	}
	const gate = gateAnswer(answer);
	if (!gate.allowed) {
		refused(gate.message ?? CANT_CHECK);
		return false;
	}
	// A parked run stays: nothing of it was left. A hub's pick has nobody here to undo it.
	if (request.origin.kind !== 'headless' && gate.endsRun && runArmedOrLive(run)) {
		offer(runLive(run) ? `Ended “${run?.recipeName ?? ''}”` : `Picked “${name}”`, before, after(request, before));
	}
	return true;
}

function after(request: PickRequest, before: Selection): Selection {
	switch (request.target) {
		case PickTarget.Recipe:
			return { ...before, recipe: request.id };
		case PickTarget.Profile:
			return { ...before, recipe: null, profile: request.id };
		case PickTarget.LibraryLoad:
			return { ...before, profile: request.id };
		default: {
			// A bag brings its linked profile, a moment later.
			const linked = getBeanStore().getBean(request.id)?.linkedProfileId;
			return { ...before, bag: request.id, profile: linked ?? before.profile };
		}
	}
}

function offer(message: string, before: Selection, after: Selection): void {
	if (undo) dismissToast(undo.toast);
	const n = ++seq;
	const id = toast.action(message, 'Undo', () => undoPick(n), 8000, 'info', {
		onDismiss: () => {
			if (undo?.seq === n) undo = null;
		}
	});
	undo = { seq: n, toast: id, before, after };
}

/**
 * Undo the pick `n`: each part it changed goes back, if it is still as the
 * pick left it. Refused, with what to finish, while something is being made.
 * The pick left no run, so one armed or in progress now is newer: the Undo
 * then changes nothing.
 */
function undoPick(n: number): void {
	const u = undo?.seq === n ? undo : null;
	undo = null;
	const app = bootedRecipeApp();
	if (!u || !app) return;
	const gate = gateAnswer(app.pickVerdict({ target: PickTarget.Recipe, id: u.before.recipe ?? '', origin: { kind: 'picker' } }));
	if (!gate.allowed) {
		toast.info(gate.message ?? CANT_CHECK);
		return;
	}
	const run = app.localRecipeView;
	if (runArmedOrLive(run)) {
		toast.info(runLive(run) ? 'Finish the current recipe first' : 'Not undone: another recipe is ready');
		return;
	}
	const now = selection();
	if (u.before.bag !== u.after.bag && now.bag === u.after.bag) {
		if (!ordinaryLibraryWritable()) {
			toast.info(LIBRARY_HELD);
			return;
		}
		getBeanStore().setActiveBean(u.before.bag);
	}
	// A bag's own profile too, unless another was picked since.
	if (u.before.profile !== null && u.before.profile !== u.after.profile && now.profile === u.after.profile) {
		getProfileStore().setActive(u.before.profile);
	}
	if (u.before.recipe !== u.after.recipe && now.recipe === u.after.recipe) {
		if (u.before.recipe) getBrewSelectionStore().pickRecipe(u.before.recipe);
		else getBrewSelectionStore().clearRecipe();
	}
}
