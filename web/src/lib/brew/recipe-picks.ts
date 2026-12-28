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
import { getProfileStore } from '#lib/profiles/index.js';
import { dismissToast, toast } from '#lib/components/shared/toast.svelte.js';
import { hubUndo } from './hub-undo.svelte';
import { CANT_CHECK, gateAnswer } from './pick-gate';
import { runArmedOrLive, runLive } from './recipe-run.svelte';
import { getBrewSelectionStore } from './selection.svelte.js';

/** What a pick can change. */
export interface PickSelection {
	recipe: string | null;
	profile: string | null;
	bag: string | null;
}

/** What Brew has selected now. */
export function pickSelection(): PickSelection {
	return {
		recipe: getBrewSelectionStore().recipeId,
		profile: getProfileStore().activeId,
		bag: getBeanStore().activeBeanId
	};
}

/** The offered Undo: its toast, and the selection before and after the pick. */
let undo: { seq: number; toast: number; before: PickSelection; after: PickSelection } | null = null;
let seq = 0;

/**
 * Make the pick `request`, called `name`: `make` changes the selection, once
 * the core has allowed it and ended the run it leaves. Whether it was made;
 * `refused` is told what to finish when not. `undefined` on the facade,
 * whose old rules the caller keeps. `undoable`: offer an Undo of it.
 */
export function recipeBootPick(
	request: PickRequest,
	name: string,
	make: () => void,
	refused: (message: string) => void = (message) => void toast.info(message),
	undoable = true
): boolean | undefined {
	const app = bootedRecipeApp();
	if (!app) return undefined;
	const run = app.localRecipeView;
	const before = pickSelection();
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
	// Newer than a hub's pick, whose Undo goes with it.
	hubUndo.offered = null;
	// A parked run stays: nothing of it was left. A hub's pick has nobody here to undo it.
	if (undoable && request.origin.kind !== 'headless' && gate.endsRun && runArmedOrLive(run)) {
		offer(runLive(run) ? `Ended “${run?.recipeName ?? ''}”` : `Picked “${name}”`, before, after(request, before));
	}
	return true;
}

function after(request: PickRequest, before: PickSelection): PickSelection {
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

function offer(message: string, before: PickSelection, after: PickSelection): void {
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
	const now = pickSelection();
	const profile = u.before.profile !== u.after.profile && now.profile === u.after.profile ? u.before.profile : null;
	// What was set for the recipe's cup comes back with it (#1494).
	if (u.before.recipe !== u.after.recipe && now.recipe === u.after.recipe) void app.undoPickedCup();
	putBack(u.before, u.after, profile);
}

/**
 * Each part a pick changed from `before` to `after` goes back, if it is still
 * as the pick left it; then the profile is `profile` (`null`: as it is).
 */
export function putBack(before: PickSelection, after: PickSelection, profile: string | null): void {
	const now = pickSelection();
	if (before.bag !== after.bag && now.bag === after.bag) {
		getBeanStore().setActiveBean(before.bag);
	}
	// A bag's own profile too, unless another was picked since.
	if (profile !== null) getProfileStore().setActive(profile);
	if (before.recipe !== after.recipe && now.recipe === after.recipe) {
		if (before.recipe) getBrewSelectionStore().pickRecipe(before.recipe);
		else getBrewSelectionStore().clearRecipe();
	}
}
