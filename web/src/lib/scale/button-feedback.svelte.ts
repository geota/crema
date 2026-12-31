/**
 * `button-feedback` — what the shell shows for a press of the scale's own
 * button (`scale-buttons.md` § Feedback, the ButtonToasts / ButtonFeedback
 * boards, #672):
 *
 * - **The pill** drops from the top with the core's sentence (`message`):
 *   2.5 s, or 6 s when it carries an action button; one at a time, the newest
 *   replaces the last. No message, no pill (a stored Nothing). "Show what a
 *   press did" off hides it, and so does the screensaver; the log, the rail
 *   pulse and the chart mark stay.
 * - **Set up**: the first unmapped press of each model offers it (remembered
 *   in this browser), opening Devices › Scale.
 * - **Wake**: "The DE1 is asleep" offers it.
 * - **The rail's scale dot** pulses on every press.
 * - **Press-to-find**: the pressed button's settings row lights up briefly.
 * - **The chart mark**: where a press stopped the shot.
 *
 * Runes in a module: one store, read through {@link getScaleButtonFeedback}.
 */

import {
	ButtonAction,
	ButtonKind,
	ScaleRole,
	type ButtonLayout,
	type ButtonOutcome
} from '#lib/core/crema-core.js';
import { scale_button_pill_ms } from '#lib/wasm/de1_wasm.js';
import { buttonName } from './button-actions.js';

/** How long a pill stays, ms: 2.5 s, or 6 s with an action button — the
 *  core's `button_pill_ms`, shared with Android. */
export function pillMs(withAction: boolean): number {
	return scale_button_pill_ms(withAction);
}
/** How long a pressed button's settings row stays lit. */
export const FIND_MS = 1_500;
/** Where the models already offered "Set up" are remembered (this browser only). */
export const NUDGED_KEY = 'crema.scaleButtons.nudged';

/** The pill's look: it did it, it could not, or the button isn't set up. */
export type PillTone = 'done' | 'refused' | 'unmapped';

/** One pill. */
export interface ButtonPill {
	/** Monotonic: a timer only clears its own pill. */
	readonly id: number;
	/** The core's sentence ("Tared", "The DE1 is asleep"). */
	readonly title: string;
	/** Which press it was ("square button", "O long press"). */
	readonly sub: string;
	readonly tone: PillTone;
	/** The pressed button's glyph. */
	readonly shape: 'circle' | 'square';
	/** "Set up" or "Wake". */
	readonly action?: { readonly label: string; readonly run: () => void };
	readonly durationMs: number;
}

/** The `ScaleButtonAction` event's content. */
export interface ButtonActionEvent {
	readonly button: number;
	readonly long: boolean;
	readonly action: ButtonAction;
	readonly outcome: ButtonOutcome;
	/** The core sends an absent sentence as `null`. */
	readonly message?: string | null;
}

/** What the shell knows when a press lands. */
export interface ButtonActionContext {
	/** The connected scale's model (`Scale::label()`), the map's key. */
	readonly model: string | null;
	/** The scale's button layout, for the button's name. */
	readonly layout: ButtonLayout | null | undefined;
	/** "Show what a press did". */
	readonly showPill: boolean;
	/** A shot is pouring: a stop by this press marks the chart. */
	readonly shotInProgress: boolean;
	/** The shot's elapsed time now, seconds (the chart's x). */
	readonly shotElapsedSec: number | null;
	/** Open Devices › Scale (the unmapped pill's "Set up"). */
	readonly onSetUp: () => void;
	/** Wake the DE1 (the "The DE1 is asleep" pill's button). */
	readonly onWake: () => void;
}

function readNudged(): Set<string> {
	try {
		const raw = globalThis.localStorage?.getItem(NUDGED_KEY);
		const parsed: unknown = raw ? JSON.parse(raw) : [];
		return new Set(Array.isArray(parsed) ? parsed.filter((m): m is string => typeof m === 'string') : []);
	} catch {
		return new Set();
	}
}

function writeNudged(models: Set<string>): void {
	try {
		globalThis.localStorage?.setItem(NUDGED_KEY, JSON.stringify([...models]));
	} catch {
		// Storage off or full: the nudge may show again, which is harmless.
	}
}

/** The press as the pill's second line says it. */
function pressText(layout: ButtonLayout | null | undefined, button: number, long: boolean): string {
	const name = buttonName(layout?.kind, button);
	const shown = layout?.kind === ButtonKind.OSquare ? name : name.toLowerCase();
	return long ? `${shown} long press` : `${shown} button`;
}

export class ScaleButtonFeedback {
	/** The pill on screen, or `null`. */
	pill = $state<ButtonPill | null>(null);
	/** Bumped on every press: the rail's scale dot pulses on a change. */
	pulse = $state(0);
	/** The button whose settings row is lit (press-to-find), or `null`. */
	found = $state<number | null>(null);
	/** Whose button {@link found} is. */
	foundOn = $state<ScaleRole>(ScaleRole.Cup);
	/** Where a press stopped the shot, seconds into it; `null` = no mark. */
	stopMarkSec = $state<number | null>(null);
	/**
	 * A screensaver covers the screen: a press shows no pill. The web has
	 * no screensaver yet (#616, D3); the web saver sets this.
	 */
	screensaverActive = $state(false);

	#nextId = 1;
	#pillTimer: ReturnType<typeof setTimeout> | null = null;
	#findTimer: ReturnType<typeof setTimeout> | null = null;

	/** A `ScaleButtonPressed` or `DoseScaleButtonPressed`: light the button's
	 *  row (press-to-find). */
	pressed(button: number, role: ScaleRole = ScaleRole.Cup): void {
		this.found = button;
		this.foundOn = role;
		if (this.#findTimer !== null) clearTimeout(this.#findTimer);
		this.#findTimer = setTimeout(() => {
			this.found = null;
			this.#findTimer = null;
		}, FIND_MS);
	}

	/** A `ScaleButtonAction`: pulse the dot, mark the chart, show the pill. */
	action(ev: ButtonActionEvent, ctx: ButtonActionContext): void {
		this.pulse += 1;
		const stopped =
			ev.outcome.kind === 'Done' &&
			(ev.action === ButtonAction.StartStopShot || ev.action === ButtonAction.StopRunning) &&
			ctx.shotInProgress;
		if (stopped && ctx.shotElapsedSec !== null) this.stopMarkSec = ctx.shotElapsedSec;
		const title = ev.message ?? null;
		if (title === null || title === '' || !ctx.showPill || this.screensaverActive) return;
		let action: ButtonPill['action'];
		if (ev.outcome.kind === 'Unmapped' && ctx.model !== null) {
			const nudged = readNudged();
			if (!nudged.has(ctx.model)) {
				nudged.add(ctx.model);
				writeNudged(nudged);
				action = { label: 'Set up', run: ctx.onSetUp };
			}
		} else if (ev.outcome.kind === 'Refused' && ev.outcome.details.reason.kind === 'Asleep') {
			action = { label: 'Wake', run: ctx.onWake };
		}
		this.show({
			title,
			sub: pressText(ctx.layout, ev.button, ev.long),
			tone: ev.outcome.kind === 'Done' ? 'done' : ev.outcome.kind === 'Refused' ? 'refused' : 'unmapped',
			shape: ev.button === 1 ? 'circle' : 'square',
			action
		});
	}

	/** A new shot: the last one's mark goes. */
	shotStarted(): void {
		this.stopMarkSec = null;
	}

	/** Close the pill (its timer, its action button). */
	dismiss(): void {
		this.pill = null;
		if (this.#pillTimer !== null) clearTimeout(this.#pillTimer);
		this.#pillTimer = null;
	}

	private show(p: Omit<ButtonPill, 'id' | 'durationMs'>): void {
		const durationMs = pillMs(p.action !== undefined && p.action !== null);
		const id = this.#nextId++;
		if (this.#pillTimer !== null) clearTimeout(this.#pillTimer);
		this.pill = { ...p, id, durationMs };
		this.#pillTimer = setTimeout(() => {
			if (this.pill?.id === id) this.pill = null;
			this.#pillTimer = null;
		}, durationMs);
	}

	/** Tests: back to a fresh store. */
	resetForTest(): void {
		this.dismiss();
		if (this.#findTimer !== null) clearTimeout(this.#findTimer);
		this.#findTimer = null;
		this.found = null;
		this.pulse = 0;
		this.stopMarkSec = null;
		this.screensaverActive = false;
	}
}

let store: ScaleButtonFeedback | null = null;

/** The app-wide scale-button feedback store. */
export function getScaleButtonFeedback(): ScaleButtonFeedback {
	store ??= new ScaleButtonFeedback();
	return store;
}
