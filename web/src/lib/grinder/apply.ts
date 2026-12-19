/**
 * A bag pick's grinder settings, handed to the app (grind-by-weight GW3).
 *
 * The pick (`#lib/bean/activate`) resolves in a plain module with no app at
 * hand: it hands the core's `BagSelection.grinderApply` here, and the app
 * registers the sink that passes it to the core's apply queue. With no app
 * (tests, a page without the orchestrator) nothing is sent.
 */
import type { GrinderApplyTarget, GrinderApplyView } from '#lib/core/crema-core.js';

type Sink = (target: GrinderApplyTarget) => void;

let sink: Sink | null = null;

/** The app's sink, or `null` to stop sending. */
export function setGrinderApplySink(next: Sink | null): void {
	sink = next;
}

/** Send a pick's grinder settings, when it has any. */
export function requestGrinderApply(target: GrinderApplyTarget | null | undefined): void {
	if (target != null) sink?.(target);
}

/** Brew's grind note for an automatic grinder apply: the core's words. */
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
 * The note while the apply belongs to what Brew has selected: its bag and
 * grinder (`target`, the pick it was for). Another bag or grinder since:
 * nothing (the core dropped it and its Undo). `null` with no apply.
 */
export function grinderApplyNote(
	view: GrinderApplyView | null,
	target: GrinderApplyTarget | null,
	active: { beanId: string | null; grinderId: string | null },
	undo: () => void
): GrinderApplyNote | null {
	if (view === null || target === null || view.message === '') return null;
	if (target.beanId !== active.beanId || target.grinderId !== active.grinderId) return null;
	return {
		message: view.message,
		pending: view.status.type === 'Pending',
		failed: view.status.type === 'Failed',
		onUndo: view.canUndo ? undo : null
	};
}
