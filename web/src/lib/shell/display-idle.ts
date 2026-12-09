import type { IdleDisplayDecision, ScreenHoldInput } from '#lib/core/crema-core.js';
import { idleDisplayJson } from '#lib/wasm/de1_wasm.js';
import { holdsScreen, setScreenWakeLock } from './wake-lock.js';

/** Both display deadlines count from the same monotonic last activity. */
export function idleDisplay(idleMs: number, saverMin: number, offMin: number | null): IdleDisplayDecision {
	try {
		return JSON.parse(idleDisplayJson(JSON.stringify({
			idleMs: Math.max(0, Math.floor(idleMs)), screensaverAfterMin: saverMin, screenOffAfterMin: offMin
		}))) as IdleDisplayDecision;
	} catch {
		return { saverDue: false, idleHoldsScreen: false };
	}
}

/** App-shell display clock. Not the DE1's sleep timer, and not a wall clock. */
export class DisplayIdleClock {
	private lastActivity: number;
	private timer: ReturnType<typeof setTimeout> | undefined;
	private visible = false;
	private input: ScreenHoldInput | null = null;
	private offMin: number | null = null;

	constructor(private readonly now = () => performance.now(), private readonly apply = setScreenWakeLock) {
		this.lastActivity = now();
	}

	/** Only actual presence, navigation, or foreground entry resets the deadline. */
	activity(): void {
		this.lastActivity = this.now();
		this.refresh();
	}

	configure(input: ScreenHoldInput | null, offMin: number | null, visible: boolean): void {
		if (visible && (!this.visible || input?.machineState !== this.input?.machineState || input?.shotRunning !== this.input?.shotRunning)) {
			// Only machine activity, not scheduled heating, telemetry or clock frames.
			const machineRunning = input && holdsScreen({ ...input, settingOn: true, runHoldsScreen: false, firmwareFlashing: false, idleHoldsScreen: false });
			if (!this.visible || machineRunning) this.lastActivity = this.now();
		}
		this.input = input;
		this.offMin = offMin;
		this.visible = visible;
		this.refresh();
	}

	private refresh(): void {
		clearTimeout(this.timer);
		if (!this.visible || !this.input) {
			this.apply(false);
			return;
		}
		// Web's saver row is deferred until it exists; only the screen-off
		// deadline runs here. SS3 can add saver scheduling to the same clock.
		const decision = idleDisplay(this.now() - this.lastActivity, 0, this.offMin);
		this.apply(holdsScreen({ ...this.input, idleHoldsScreen: decision.idleHoldsScreen }));
		if (decision.screenOffInMs != null) {
			// Browsers cap setTimeout at a signed 32-bit millisecond delay.
			// Recompute from elapsed time after the wake, never chain deadlines.
			this.timer = setTimeout(() => this.refresh(), Math.min(decision.screenOffInMs, 2147483647));
		}
	}

	dispose(): void {
		this.configure(null, null, false);
	}
}
