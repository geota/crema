/**
 * A pick's grinder settings, handed to the app (grind-by-weight GW3, #861).
 *
 * The picks resolve in plain modules with no app at hand: a bag's
 * (`#lib/bean/activate`) hands the core's `BagSelection.grinderApply` here, a
 * recipe's (`#lib/brew/load-verdict`) its id, and the app registers the sink
 * that passes them to the core's apply queue. With no app (tests, a page
 * without the orchestrator) nothing is sent.
 */
import type { GrinderApplyTarget, GrinderApplyView, PickOrigin } from '#lib/core/crema-core.js';

interface Sink {
	bag(target: GrinderApplyTarget): void;
	recipe(id: string, origin: PickOrigin): void;
}

let sink: Sink | null = null;

/** The app's sink, or `null` to stop sending. */
export function setGrinderApplySink(next: Sink | null): void {
	sink = next;
}

/** Send a bag pick's grinder settings, when it has any. */
export function requestGrinderApply(target: GrinderApplyTarget | null | undefined): void {
	if (target != null) sink?.bag(target);
}

/**
 * Recipe `id` was picked: the pick's one submission to the grinder, made for
 * every recipe pick, as it also cancels what the pick before left waiting.
 */
export function requestRecipeGrinder(id: string, origin: PickOrigin): void {
	sink?.recipe(id, origin);
}

/**
 * The pick an apply belongs to. A recipe's names its bag only when the bag
 * filled something in (`beanId` is `''` otherwise), and no grinder when none
 * was active.
 */
export type GrinderApplyOwner = Pick<GrinderApplyTarget, 'beanId' | 'recipeId'> & { grinderId: string | null };

/** What Brew has selected; `recipeId` is `null` in Espresso. */
export interface BrewPicks {
	beanId: string | null;
	grinderId: string | null;
	recipeId: string | null;
}

/** Whether Brew still has the pick `owner` selected. */
export function ownedByBrew(owner: GrinderApplyOwner, brew: BrewPicks): boolean {
	if (owner.grinderId !== brew.grinderId) return false;
	if (owner.recipeId == null) return owner.beanId === brew.beanId;
	return owner.recipeId === brew.recipeId && (owner.beanId === '' || owner.beanId === brew.beanId);
}

/** Brew's grind note for a bag pick's grinder apply: the core's words. A recipe
 *  pick's shows at the bottom of Brew instead (`recipe-apply-toast`). */
export interface GrinderApplyNote {
	/** Verbatim ("Motto 80 set to 1200 rpm", "Couldn't set Motto 80: …"). */
	readonly message: string;
	/** Writes are on their way, or wait for the grinder to be idle. */
	readonly pending: boolean;
	/** It stopped: shown as a warning. */
	readonly failed: boolean;
	/** Undo, when the core offers it (something was written, and this isn't an Undo). */
	readonly onUndo: (() => void) | null;
}

/**
 * The note while the apply belongs to what Brew has selected (`owner`, the
 * pick it was for). Another bag or grinder since: nothing (the core dropped
 * it and its Undo). `null` with no apply, or a recipe's.
 */
export function grinderApplyNote(
	view: GrinderApplyView | null,
	owner: GrinderApplyOwner | null,
	brew: BrewPicks,
	undo: () => void
): GrinderApplyNote | null {
	if (view === null || owner === null || view.message === '') return null;
	if (owner.recipeId != null || !ownedByBrew(owner, brew)) return null;
	return {
		message: view.message,
		pending: view.status.type === 'Pending',
		failed: view.status.type === 'Failed',
		onUndo: view.canUndo ? undo : null
	};
}
