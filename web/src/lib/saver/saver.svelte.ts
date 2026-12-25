/**
 * Whether the web screensaver shows (SS3, #841): the shell's half of
 * Android's `PresenceController` saver code. The rules are the core's
 * (`SaverPresence`, `saver_busy`); this holds the one visible flag and feeds
 * the core the app's own sleep, idle-sleep and scheduled-wake marks.
 *
 * Display only. Nothing here sends a machine command: a tap returns whether
 * the core says the DE1 should wake, and the shell's tap handler sends it.
 * Leaving the tab or the app never reaches {@link ScreensaverState.tap}, so it
 * never wakes the machine (#1077).
 */
import { SaverChange, type MachineState, type SaverBusyInput } from '#lib/core/crema-core.js';
import { SaverPresence } from '#lib/wasm/de1_wasm.js';

/** What a tap needs to know about the machine, read at the tap. */
export interface SaverTapContext {
	/** "Wake machine with screensaver". */
	readonly wakeWithSaver: boolean;
	/** The DE1 link is up. */
	readonly de1Ready: boolean;
	readonly machineState: string | null;
}

/** The marks and decisions the saver needs from the core. A seam for tests. */
export interface SaverRules {
	appSleepRequested(nowMs: number): void;
	idleSleepSent(nowMs: number): void;
	scheduleWoke(nowMs: number): void;
	machineState(prev: string | null, next: string, nowMs: number, flashHolds: boolean, runHolds: boolean, saverShowing: boolean): string;
	tapWakes(wakeWithSaver: boolean, de1Ready: boolean, state: string | null): boolean;
}

export class ScreensaverState {
	/** On screen now. */
	visible = $state(false);
	/** `performance.now()` when it showed, for the corner swap and rotation. */
	shownAt = $state<number | null>(null);
	#rules: SaverRules | null = null;

	constructor(
		private readonly now: () => number = () => performance.now(),
		private readonly makeRules: () => SaverRules = () => new SaverPresence() as unknown as SaverRules
	) {}

	/** The core's marks, made on first use (the wasm loads after this module). */
	#core(): SaverRules | null {
		if (this.#rules) return this.#rules;
		try {
			this.#rules = this.makeRules();
		} catch {
			return null;
		}
		return this.#rules;
	}

	/** Show it (the idle deadline passed and nothing is busy, or the machine
	 *  went to sleep on its own). */
	show(): void {
		if (this.visible) return;
		this.visible = true;
		this.shownAt = this.now();
	}

	/** Hide it without waking anything. */
	hide(): void {
		this.visible = false;
		this.shownAt = null;
	}

	/** The app asked the DE1 to sleep (the power button, the schedule). */
	appSleepRequested(): void {
		this.#core()?.appSleepRequested(this.now());
	}

	/** The app's idle timer sent Sleep. */
	idleSleepSent(): void {
		this.#core()?.idleSleepSent(this.now());
	}

	/** The schedule woke the DE1. */
	scheduleWoke(): void {
		this.#core()?.scheduleWoke(this.now());
	}

	/**
	 * A machine state report: `prev` is the state shown until now (null after
	 * connect). Raises the saver on a sleep nobody in the app asked for, never
	 * during a recipe run ({@link runHoldsSaver}), and
	 * hides it when someone wakes the machine or a shot or flow begins.
	 * Returns what changed.
	 */
	machineState(prev: string | null, next: string, flashHolds: boolean, runHolds: boolean): SaverChange {
		const core = this.#core();
		if (!core) return SaverChange.Keep;
		const change = core.machineState(prev, next, this.now(), flashHolds, runHolds, this.visible) as SaverChange;
		if (change === SaverChange.Raise) this.show();
		else if (change === SaverChange.Dismiss) this.hide();
		return change;
	}

	/**
	 * A tap on the saver: it goes. True when the DE1 should wake too, which
	 * the core allows only for a sleep the app's own idle timer sent, with
	 * "Wake machine with screensaver" on and the link up.
	 */
	tap(ctx: SaverTapContext): boolean {
		if (!this.visible) return false;
		this.hide();
		return this.#core()?.tapWakes(ctx.wakeWithSaver, ctx.de1Ready, ctx.machineState) ?? false;
	}
}

/** The machine readouts a tap and the busy guard read. */
export interface SaverMachine {
	readonly de1State: string;
	readonly machineStateName: MachineState | null;
	readonly shotInProgress: boolean;
	readonly profileUploadProgress: unknown;
}

/**
 * A tap on the saver, from the shell: the saver goes, and `wake` runs only
 * when the core allows it (the idle timer's own sleep, "Wake machine with
 * screensaver" on, the link up; #1077). `wake` is the saver's only machine
 * command. Returns whether it ran.
 */
export function tapSaver(saver: ScreensaverState, wakeWithSaver: boolean, machine: SaverMachine | null, wake: () => void): boolean {
	const wakes = saver.tap({
		wakeWithSaver,
		de1Ready: machine?.de1State === 'ready',
		machineState: machine?.machineStateName ?? null
	});
	if (wakes) wake();
	return wakes;
}

/**
 * A recipe run in progress keeps the saver away: `RunHolds.saver` (hand-only
 * runs included; armed doesn't count), or a live guided brew on the old facade.
 */
export function runHoldsSaver(recipeHoldsSaver: boolean, guidedPhase: string): boolean {
	return recipeHoldsSaver || guidedPhase === 'running' || guidedPhase === 'paused';
}

/**
 * What the idle saver's busy guard reads: a recipe run's `RunHolds.saver`
 * (hand-only runs included; an armed recipe doesn't hold it, Q1), a live
 * guided brew on the old facade, a flash, a shot, an upload, a running mode.
 */
export function saverBusyInput(
	machine: SaverMachine,
	recipeHoldsSaver: boolean,
	guidedPhase: string,
	flashHolds: boolean
): SaverBusyInput {
	return {
		flashHolds,
		shotRunning: machine.shotInProgress,
		profileUploading: machine.profileUploadProgress != null,
		runHoldsSaver: runHoldsSaver(recipeHoldsSaver, guidedPhase),
		machineState: machine.machineStateName ?? undefined
	};
}

let saver: ScreensaverState | null = null;

/** The one saver for this tab. */
export function getScreensaver(): ScreensaverState {
	saver ??= new ScreensaverState();
	return saver;
}

/** Test seam: a fresh saver next time. */
export function resetScreensaverForTest(): void {
	saver = null;
}
