/**
 * This device's picks on the recipe boot (recipes-unified §3.4, #1226), as
 * Android's `RecipePicks`: the core's gate refuses one while something is
 * being made, and says when one ends the run armed or between steps.
 *
 * - A live run (between steps) is ended first, on its current step through
 *   the entry that step takes, then the pick is made, with an Undo of the
 *   selection. The pick waits for the End, and isn't made if the run moved on.
 * - An armed run is left: the core keeps it until the next arm replaces it,
 *   and its pour no longer starts it. The pick is made at once, with Undo.
 *
 * Undo puts each part back if it is still as the pick left it. The run stays
 * ended: Undo arms and starts nothing.
 */
import {
	PickTarget,
	RunActionKind,
	RunPhase,
	StepGroup,
	type PickRequest,
	type RecipeRunView
} from '#lib/core/crema-core.js';
import type { CremaApp } from '#lib/state/app.svelte.js';
import { bootedRecipeApp } from '#lib/state/app-boot.svelte.js';
import { getBeanStore } from '#lib/bean/store.svelte.js';
import { getProfileStore } from '#lib/profiles/index.js';
import { dismissToast, toast } from '#lib/components/shared/toast.svelte.js';
import { describeError } from '#lib/utils/error.js';
import { gateAnswer } from './pick-gate';
import { runArmedOrLive, runLive } from './recipe-run.svelte';
import { getBrewSelectionStore } from './selection.svelte.js';

const CANT_CHECK = "Couldn't check what's running";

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

/** A pick the gate decided: whether it was allowed, and when it has been made (or won't be). */
export interface RecipeBootPick {
	allowed: boolean;
	made: Promise<void>;
}

/**
 * Make the pick `request`, called `name`, with `make`, on the recipe boot.
 * Refused by the gate: what to finish, and nothing changes. `undefined` on
 * the facade, whose old rules the caller keeps.
 */
export function recipeBootPick(request: PickRequest, name: string, make: () => unknown): RecipeBootPick | undefined {
	const app = bootedRecipeApp();
	if (!app) return undefined;
	const gate = gateAnswer(app.pickVerdict(request));
	if (!gate.allowed) {
		toast.info(gate.message ?? CANT_CHECK);
		return { allowed: false, made: Promise.resolve() };
	}
	const live = app.localRecipeView;
	const view = runArmedOrLive(live) ? live : null;
	const recipe = request.target === PickTarget.Recipe;
	// The recipe already armed or running is picked: nothing to replace.
	if (recipe && view != null && view.recipeId === request.id) {
		app.recipeLeftRunId = null;
		return { allowed: true, made: settled(make) };
	}
	if (!gate.endsRun || view == null || left(app, view)) return { allowed: true, made: settled(make) };
	const made = async () => {
		const before = selection();
		await settled(make);
		if (recipe || selection().recipe == null) app.recipeLeftRunId = view.runId ?? null;
		offer(runLive(view) ? `Ended “${view.recipeName ?? ''}”` : `Picked “${name}”`, before, after(request, before));
	};
	if (!runLive(view)) return { allowed: true, made: made() };
	return { allowed: true, made: endRun(app, view).then((ended) => (ended ? made() : undefined)) };
}

async function settled(make: () => unknown): Promise<void> {
	await make();
}

/** `view` is the armed run a pick left. */
function left(app: CremaApp, view: RecipeRunView): boolean {
	return view.phase === RunPhase.Armed && view.runId === app.recipeLeftRunId;
}

function after(request: PickRequest, before: Selection): Selection {
	switch (request.target) {
		case PickTarget.Recipe:
			return { ...before, recipe: request.id };
		case PickTarget.Profile:
			return { ...before, recipe: null, profile: request.id };
		case PickTarget.LibraryLoad:
			return { ...before, profile: request.id };
		default:
			return { ...before, bag: request.id };
	}
}

/**
 * End the live run `view` on the step it shows, through that step's entry: a
 * machine step's End is the runner's (§3.10), as the runner's own End button
 * sends it. False, with the core's message, when it refused (the run moved on).
 */
async function endRun(app: CremaApp, view: RecipeRunView): Promise<boolean> {
	const runId = view.runId;
	if (!runId) return false;
	const step = view.steps.find((s) => s.id === view.current);
	const action = view.current ? { runId, action: RunActionKind.End, stepId: view.current } : { runId, action: RunActionKind.End };
	try {
		const refused = await (step?.group === StepGroup.Machine ? app.localRecipeMachineStepAction(action) : app.localRecipeHandAction(action));
		if (refused) toast.info(refused);
		return refused == null;
	} catch (e) {
		toast.error(`Couldn't end the recipe: ${describeError(e)}`);
		return false;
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
 * pick left it. Refused, with what to finish, while something is being made
 * or another recipe is in progress.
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
	if (runLive(app.localRecipeView)) {
		toast.info('Finish the current recipe first');
		return;
	}
	const now = selection();
	if (u.before.bag !== u.after.bag && now.bag === u.after.bag) getBeanStore().setActiveBean(u.before.bag);
	// After the bag, whose own profile may have come with it.
	if ((u.before.profile !== u.after.profile && now.profile === u.after.profile) || u.before.bag !== u.after.bag) {
		const profile = u.before.profile;
		if (profile && profile !== selection().profile) getProfileStore().setActive(profile);
	}
	if (u.before.recipe !== u.after.recipe && now.recipe === u.after.recipe) {
		app.recipeLeftRunId = null;
		if (u.before.recipe) getBrewSelectionStore().pickRecipe(u.before.recipe);
		else getBrewSelectionStore().clearRecipe();
	}
}
