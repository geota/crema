/**
 * A recipe's Steam step as the Steam card sets it for this cup (#1207,
 * settings-layering §2.8). The recipe and the person's own steam time are
 * never written.
 */
import type { RecipeRunView, SteamStepView } from '#lib/core/crema-core.js';
import type { SteamSetTo } from '#lib/history/recipe-capture.js';
import type { SteamStepDetail } from './copy.js';

export interface CupSteam {
	recipeName: string;
	/** The step as the recipe has it. */
	detail: SteamStepDetail;
	/** The step in this cup. */
	step: SteamStepView;
	/** Set it for this cup; `null` goes back to the recipe's. */
	set(to: SteamSetTo | null): void;
}

/** The Steam step `run` has next, with `set` for that run and step; null without one. */
export function cupSteam(
	run: RecipeRunView | null,
	step: SteamStepView | null | undefined,
	set: (runId: string, stepId: string, to: SteamSetTo | null) => void
): CupSteam | null {
	const runId = run?.runId;
	const detail = step && run?.steps.find((s) => s.id === step.stepId)?.detail;
	if (!runId || !detail || detail.type !== 'steam') return null;
	return { recipeName: run.recipeName, detail: detail.content, step, set: (to) => set(runId, step.stepId, to) };
}
