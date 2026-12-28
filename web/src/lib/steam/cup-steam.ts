/**
 * A recipe's Steam step as the Steam card sets it for this cup (#1207,
 * settings-layering §2.8). The recipe and the person's own steam time are
 * never written.
 */
import type { CupMilkItem, RecipeRunView, SteamStepTime, SteamStepView, StepView } from '#lib/core/crema-core.js';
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

/** What tells the core a Steam step is the picked recipe's, before Start arms a run of it (#1494). */
export const NOT_ARMED = '';

/** The picked recipe's next Steam step before Start, as this cup would have it. */
export interface WaitingSteam {
	recipeName: string;
	/** The step as the recipe has it. */
	own: SteamStepDetail;
	/** The same with what is set for this cup. */
	cup: SteamStepDetail;
	stepId: string;
	set: boolean;
}

/** `ready`'s first Steam step, beside the recipe's `own` steps and what the cup says is set; null without one. */
export function waitingSteam(ready: Pick<RecipeRunView, 'recipeName' | 'steps'> | null, own: readonly StepView[], items: readonly CupMilkItem[] | undefined): WaitingSteam | null {
	const step = ready?.steps.find((s) => s.detail?.type === 'steam');
	const was = own.find((s) => s.id === step?.id)?.detail;
	if (!ready || step?.detail?.type !== 'steam' || was?.type !== 'steam') return null;
	return { recipeName: ready.recipeName, own: was.content, cup: step.detail.content, stepId: step.id, set: items?.some((i) => i.stepId === step.id) ?? false };
}

/** {@link WaitingSteam} as the Steam card takes it. `time`: what the step would steam for, once the core has said. */
export function waitingCupSteam(w: WaitingSteam, time: SteamStepTime | null, set: (runId: string, stepId: string, to: SteamSetTo | null) => void): CupSteam {
	const setS = w.set && w.cup.steamS !== w.own.steamS ? w.cup.steamS : undefined;
	const setMilkG = w.set && setS === undefined ? w.cup.milkG : undefined;
	const step = { stepId: w.stepId, setMilkG, setS, time: { ...(time ?? {}), ...(setS === undefined ? {} : { seconds: setS }) } as SteamStepTime, onDe1: false };
	return { recipeName: w.recipeName, detail: w.own, step, set: (to) => set(NOT_ARMED, w.stepId, to) };
}
