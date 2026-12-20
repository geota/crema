/**
 * `#lib/steam/probe` — whether a milk probe may stop steam, and at what
 * temperature (#857, decision X57).
 *
 * Nobody is asked until a probe first reads. Until the answer is yes the core
 * gets no target, so the timer stops every steam; taking the yes back takes
 * the target away at once, also mid-steam.
 *
 * Device-local, like the probe's own pairing: the backup never carries a yes
 * to another device, and a factory reset clears it.
 */
import { MilkProbeStatus, MilkStopPath, ProbeSource, StartPolicy, type MilkProbeRecord, type MilkProbeView } from '#lib/core/crema-core.js';
import type { UiSnapshot } from '#lib/state/ui-state.svelte.js';

export const MILK_STOP_KEY = 'crema.milk-stop.v1';
/** "Stop at", °C: de1app's default, and the Finish a recipe's Steam step allows. */
export const STOP_AT_C = { start: 60, min: 40, max: 75, step: 1 } as const;

interface Answer {
	/** May a probe stop steam? Null: not asked yet. */
	stop: boolean | null;
	atC: number;
}

/** The stored answer. Anything that doesn't read as a clear yes isn't one. */
function read(): Answer {
	try {
		const raw = JSON.parse(localStorage.getItem(MILK_STOP_KEY) ?? 'null') as Partial<Answer> | null;
		const atC = raw?.atC;
		return {
			stop: typeof raw?.stop === 'boolean' ? raw.stop : null,
			atC: typeof atC === 'number' && atC >= STOP_AT_C.min && atC <= STOP_AT_C.max ? atC : STOP_AT_C.start
		};
	} catch {
		return { stop: null, atC: STOP_AT_C.start };
	}
}

/** What the store needs from the app. */
export interface MilkProbeHost {
	ui(): Pick<UiSnapshot, 'milkProbe' | 'de1State' | 'startPolicy'>;
	/** Give the core the target, °C; null: no probe stops a steam. */
	setTarget(targetC: number | null): void;
}

export class MilkProbeStore {
	#host = $state.raw<MilkProbeHost | null>(null);
	#answer = $state.raw<Answer>(read());

	get #raw(): MilkProbeView | null {
		return this.#host?.ui().milkProbe ?? null;
	}
	/** The probe, once it reads; null with none. */
	get view(): MilkProbeView | null {
		const raw = this.#raw;
		return raw === null || raw.status === MilkProbeStatus.NoProbe ? null : raw;
	}
	/** The last steam with a probe, also after the probe has gone. */
	get done(): MilkProbeRecord | null {
		return this.#raw?.done ?? null;
	}
	/** A probe reads and nobody has said whether it may stop steam. */
	get asks(): boolean {
		return this.view !== null && this.#answer.stop === null;
	}
	/** The person said yes. */
	get allowed(): boolean {
		return this.#answer.stop === true;
	}
	get stopAtC(): number {
		return this.#answer.atC;
	}
	/**
	 * This machine steams only from its group head, so Crema says when instead
	 * of stopping it. The Bengle's own probe stops a Bengle itself.
	 */
	get groupHead(): boolean {
		return this.#host?.ui().startPolicy === StartPolicy.GroupHeadOnly && this.view?.source !== ProbeSource.BengleWired;
	}
	/** Crema can only say "Stop now". */
	get cueOnly(): boolean {
		const { view } = this;
		return this.allowed && view !== null && (this.groupHead || (this.#host?.ui().de1State === 'ready' && view.path === MilkStopPath.ObserveOnly));
	}
	/** The Steam card's Stop at is in charge. */
	get on(): boolean {
		return this.allowed && this.view !== null && !this.cueOnly;
	}
	/** The next steam stops on the probe, as things stand: not a step for a time, nor a probe still hot. */
	get stopsNext(): boolean {
		const { view } = this;
		return view !== null && (view.path === MilkStopPath.App || view.path === MilkStopPath.Firmware) && view.status !== MilkProbeStatus.ProbeHot;
	}

	/** Bind it to the app's core and give that the answer: at boot, and after a panic reset. */
	bind(host: MilkProbeHost): void {
		this.#host = host;
		this.push();
	}

	/** Give the core the answer again. A DE1's connect may have reset it. */
	push(): void {
		this.#host?.setTarget(this.allowed ? this.stopAtC : null);
	}

	/** Yes or no. */
	allow(stop: boolean): void {
		this.#save({ ...this.#answer, stop });
	}

	setStopAt(atC: number): void {
		this.#save({ ...this.#answer, atC });
	}

	#save(answer: Answer): void {
		this.#answer = answer;
		try {
			localStorage.setItem(MILK_STOP_KEY, JSON.stringify(answer));
		} catch {
			// It holds until the page closes. An old yes must not come back then.
			try {
				localStorage.removeItem(MILK_STOP_KEY);
			} catch {
				// No storage at all: nothing was saved.
			}
		}
		this.push();
	}
}

/**
 * Made as the module loads, not on first use: made inside a component's
 * `$derived`, its state would never be tracked there, and a temperature would
 * stand still on the screen.
 */
const store = new MilkProbeStore();
/** The one store. */
export const getMilkProbeStore = (): MilkProbeStore => store;
