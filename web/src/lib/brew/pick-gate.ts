/**
 * The pick gate on the recipe boot (recipes-unified §3.4): the core's
 * `pick`, which reads its own lock and run, decides every pick there. The old
 * facade keeps its rules (`brew_pick_lock`, `profile_load_verdict`), fed by
 * the shell, since its guided brews don't run on the core.
 *
 * Each function answers `undefined` on the facade, so the caller falls back
 * to the old rule. A core that can't answer refuses: nothing changes on a
 * guess.
 */
import {
	BrewPickLockReason,
	PickRefusal,
	PickTarget,
	RunActionKind,
	RunPhase,
	type BrewPickLock,
	type RecipeRunView,
	type PickRequest,
	type PickVerdict
} from '#lib/core/crema-core.js';
import { bootedRecipeApp } from '#lib/state/app-boot.svelte.js';
import { getBrewSelectionStore } from './selection.svelte';
import { runLive } from './recipe-run.svelte';
import { toast } from '#lib/components/shared/toast.svelte.js';
import { describeError } from '#lib/utils/error.js';

/** The gate's answer, as a shell acts on it. */
export interface GateAnswer {
	allowed: boolean;
	/** What to finish, when refused. */
	message: string | null;
	refusal: PickRefusal | null;
	/** The pick ends the armed or between-steps run (§3.4's table). */
	endsRun: boolean;
}

const CANT_CHECK = "Couldn't check what's running";

export function gateAnswer(verdict: PickVerdict | null): GateAnswer {
	if (verdict == null) return { allowed: false, message: CANT_CHECK, refusal: null, endsRun: false };
	if (verdict.kind === 'refused') {
		return { allowed: false, message: verdict.content.message, refusal: verdict.content.reason, endsRun: false };
	}
	return { allowed: true, message: null, refusal: null, endsRun: verdict.content.runEffect.kind === 'ended' };
}

/** The core's answer to `request` on the recipe boot; `undefined` on the facade. */
export function recipeBootGate(request: PickRequest): GateAnswer | undefined {
	const app = bootedRecipeApp();
	return app ? gateAnswer(app.pickVerdict(request)) : undefined;
}

/**
 * Brew's picker lock from the gate: while anything is being made, every row
 * is locked with what to finish (an armed run locks nothing). `undefined` on
 * the facade.
 */
export function recipeBootPickLock(): BrewPickLock | null | undefined {
	const a = recipeBootGate({ target: PickTarget.Recipe, id: '', origin: { kind: 'picker' } });
	if (a === undefined) return undefined;
	if (a.allowed) return null;
	return {
		reason: a.refusal === PickRefusal.Brew ? BrewPickLockReason.GuidedBrew : BrewPickLockReason.Shot,
		recipesLocked: true,
		note: a.message ?? CANT_CHECK
	};
}

/**
 * A physical flow (a shot, steam, hot water, flush) runs, by the core's
 * gate: the run's Pause and Skip wait for it (the core refuses them then).
 * False on the facade.
 */
export function recipeFlowRunning(): boolean {
	const a = recipeBootGate({ target: PickTarget.Recipe, id: '', origin: { kind: 'picker' } });
	return a !== undefined && !a.allowed && a.refusal != null && a.refusal !== PickRefusal.Brew;
}

/**
 * End the recipe boot's run because a pick replaces it (§3.4), through the
 * runner, so its capture is journaled. No Undo yet.
 */
/**
 * Make recipe `id` now, on the recipe boot (§5.1's Make it now, §5.2's
 * picker row): the core's gate decides; a pick it allows is Brew's
 * selection, armed by Brew once no run is live, so the next tap starts it.
 * A pick between steps ends that run first (§3.4). False, with what to
 * finish, when the gate refuses.
 */
export function makeRecipeNow(id: string): boolean {
	const gate = recipeBootGate({ target: PickTarget.Recipe, id, origin: { kind: 'picker' } });
	if (gate && !gate.allowed) {
		toast.info(gate.message ?? CANT_CHECK);
		return false;
	}
	// An armed run is replaced by the arm; only a live one is ended.
	if (gate?.endsRun && runLive(bootedRecipeApp()?.localRecipeView)) void endRunForPick();
	getBrewSelectionStore().makeItNow(id);
	return true;
}

/**
 * The recipe Brew should arm now for a pick made to make it ({@link
 * makeRecipeNow}), taken once: none while a run is live or the runner is
 * busy (it waits), none when the selection moved on, or when that recipe is
 * already the armed cup.
 */
export function takePendingArm(state: { live: boolean; busy: boolean; armed: RecipeRunView | null }): string | null {
	const selection = getBrewSelectionStore();
	const id = selection.armRequest;
	if (!id || state.live || state.busy) return null;
	selection.takeArmRequest();
	if (selection.recipe?.id !== id) return null;
	if (state.armed?.runId && state.armed.phase === RunPhase.Armed && state.armed.recipeId === id) return null;
	return id;
}

export async function endRunForPick(): Promise<void> {
	const app = bootedRecipeApp();
	const runId = app?.localRecipeView?.runId;
	if (!app || !runId) return;
	try {
		const refused = await app.localRecipeHandAction({ runId, action: RunActionKind.End });
		if (refused) toast.info(refused);
	} catch (e) {
		toast.error(`Couldn't end the recipe: ${describeError(e)}`);
	}
}
