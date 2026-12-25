import type { IdleDisplayDecision, KeepScreenAwake, ScreenHoldInput } from '#lib/core/crema-core.js';
import { idleDisplayJson } from '#lib/wasm/de1_wasm.js';
import { holdsScreen, setScreenWakeLock } from './wake-lock.js';

/** The saver and the "Keep screen awake" hold count from the same monotonic
 *  last activity (X41). */
export function idleDisplay(idleMs: number, saverMin: number, keepAwake: KeepScreenAwake, saverShowing: boolean): IdleDisplayDecision {
	try {
		return JSON.parse(idleDisplayJson(JSON.stringify({
			idleMs: Math.max(0, Math.floor(idleMs)), screensaverAfterMin: saverMin, keepAwake, saverShowing
		}))) as IdleDisplayDecision;
	} catch {
		return { saverDue: false, idleHoldsScreen: false };
	}
}

/** How often a saver deadline that something busy holds back is retried
 *  (Android's `followIdleScreensaver`): the idle clock isn't restarted. */
export const SAVER_BUSY_RETRY_MS = 1_000;

/** The idle screensaver's part of the clock (SS3, #841). */
export interface SaverIdle {
	/** "Screensaver after", minutes; 0 is never. */
	readonly afterMin: number;
	/** The saver is on screen now, whatever showed it. */
	readonly showing: boolean;
	/** The deadline passed: show the saver unless something is busy. True
	 *  when it showed; false retries in {@link SAVER_BUSY_RETRY_MS}. */
	readonly due: () => boolean;
}

/** App-shell display clock. Not the DE1's sleep timer, and not a wall clock. */
export class DisplayIdleClock {
	private lastActivity: number;
	private timer: ReturnType<typeof setTimeout> | undefined;
	private visible = false;
	private input: ScreenHoldInput | null = null;
	private keepAwake: KeepScreenAwake | null = null;
	private saver: SaverIdle | null = null;

	constructor(private readonly now = () => performance.now(), private readonly apply = setScreenWakeLock) {
		this.lastActivity = now();
	}

	/** Only actual presence, navigation, or foreground entry resets the deadline. */
	activity(): void {
		this.lastActivity = this.now();
		this.refresh();
	}

	/** The milliseconds since the last activity. */
	idleMs(): number {
		return Math.max(0, this.now() - this.lastActivity);
	}

	configure(input: ScreenHoldInput | null, keepAwake: KeepScreenAwake | null, visible: boolean, saver: SaverIdle | null = null): void {
		if (visible && (!this.visible || input?.machineState !== this.input?.machineState || input?.shotRunning !== this.input?.shotRunning)) {
			// Only machine activity, not scheduled heating, telemetry or clock frames.
			const machineRunning = input && holdsScreen({ ...input, settingOn: true, runHoldsScreen: false, firmwareFlashing: false, idleHoldsScreen: false });
			if (!this.visible || machineRunning) this.lastActivity = this.now();
		}
		this.input = input;
		this.keepAwake = keepAwake;
		this.visible = visible;
		this.saver = saver;
		this.refresh();
	}

	private refresh(): void {
		clearTimeout(this.timer);
		if (!this.visible || !this.input || !this.keepAwake) {
			this.apply(false);
			return;
		}
		const saverMin = Math.max(0, this.saver?.afterMin ?? 0);
		const idle = this.idleMs();
		let showing = this.saver?.showing ?? false;
		let decision = idleDisplay(idle, saverMin, this.keepAwake, showing);
		let busy = false;
		if (decision.saverDue && this.saver && !showing) {
			if (this.saver.due()) {
				showing = true;
				// "Until the screensaver starts" lets go once it shows.
				decision = idleDisplay(idle, saverMin, this.keepAwake, true);
			} else {
				busy = true;
			}
		}
		this.apply(holdsScreen({ ...this.input, idleHoldsScreen: decision.idleHoldsScreen }));
		// Wake for the next of: a timed hold's end, the saver's deadline, or
		// a busy guard's retry. Browsers cap setTimeout at a signed 32-bit
		// millisecond delay; recompute from elapsed time after the wake,
		// never chain deadlines.
		const waits: number[] = [];
		if (decision.holdEndsInMs != null) waits.push(decision.holdEndsInMs);
		if (saverMin > 0 && !showing) waits.push(busy ? SAVER_BUSY_RETRY_MS : Math.max(1, saverMin * 60_000 - idle));
		if (waits.length > 0) this.timer = setTimeout(() => this.refresh(), Math.min(Math.min(...waits), 2147483647));
	}

	dispose(): void {
		this.configure(null, null, false);
	}
}
