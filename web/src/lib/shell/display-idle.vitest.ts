import { afterEach, describe, expect, it, vi } from 'vitest';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { KeepAwakeMode, type KeepScreenAwake, type ScreenHoldInput } from '#lib/core/crema-core.js';
import { DisplayIdleClock, idleDisplay } from './display-idle.js';

const input: ScreenHoldInput = {
	settingOn: false, shotRunning: false, runHoldsScreen: false,
	firmwareFlashing: false, idleHoldsScreen: false
};

const oneMinute: KeepScreenAwake = { mode: KeepAwakeMode.Minutes, minutes: 1 };

afterEach(() => vi.useRealTimers());

describe('Keep screen awake (#961, X41)', () => {
	it('matches the shared conformance vectors', () => {
		const vectors = JSON.parse(readFileSync(resolve(process.cwd(), '../core/de1-domain/tests/fixtures/conformance/idle_display.json'), 'utf8')).cases;
		for (const v of vectors) {
			expect(idleDisplay(v.input.idleMs, v.input.screensaverAfterMin, v.input.keepAwake, v.input.saverShowing), v.name).toEqual(v.expected);
		}
	});

	it('expires from last activity, not a snapshot refresh or a settings render', () => {
		vi.useFakeTimers();
		let now = 0;
		const apply = vi.fn();
		const clock = new DisplayIdleClock(() => now, apply);
		clock.configure(input, oneMinute, true);
		expect(apply).toHaveBeenLastCalledWith(true);
		now = 45000;
		vi.advanceTimersByTime(45000);
		clock.configure({ ...input }, oneMinute, true);
		now = 59999;
		vi.advanceTimersByTime(14999);
		expect(apply).toHaveBeenLastCalledWith(true);
		now = 60000;
		vi.advanceTimersByTime(1);
		expect(apply).toHaveBeenLastCalledWith(false);
		clock.activity();
		expect(apply).toHaveBeenLastCalledWith(true);
		clock.configure(input, oneMinute, false);
		expect(apply).toHaveBeenLastCalledWith(false);
		clock.configure(input, oneMinute, true);
		expect(apply).toHaveBeenLastCalledWith(true);
		clock.dispose();
		expect(apply).toHaveBeenLastCalledWith(false);
	});

	it('a required hold survives the expiry but releases when that requirement ends', () => {
		vi.useFakeTimers();
		let now = 0;
		const apply = vi.fn();
		const clock = new DisplayIdleClock(() => now, apply);
		clock.configure({ ...input, firmwareFlashing: true }, oneMinute, true);
		now = 60000;
		vi.advanceTimersByTime(60000);
		expect(apply).toHaveBeenLastCalledWith(true);
		clock.configure(input, oneMinute, true);
		expect(apply).toHaveBeenLastCalledWith(false);
		clock.dispose();
	});

	it('always holds while visible and the device setting never does', () => {
		vi.useFakeTimers();
		let now = 0;
		const apply = vi.fn();
		const clock = new DisplayIdleClock(() => now, apply);
		clock.configure(input, { mode: KeepAwakeMode.Always, minutes: 1 }, true);
		now = 10 * 60 * 60000;
		vi.advanceTimersByTime(now);
		expect(apply).toHaveBeenLastCalledWith(true);
		clock.configure(input, { mode: KeepAwakeMode.Device, minutes: 1 }, true);
		expect(apply).toHaveBeenLastCalledWith(false);
		clock.configure({ ...input, firmwareFlashing: true }, { mode: KeepAwakeMode.Device, minutes: 1 }, true);
		expect(apply).toHaveBeenLastCalledWith(true);
		clock.dispose();
		expect(apply).toHaveBeenLastCalledWith(false);
	});
});

describe('the idle screensaver (SS3, #841)', () => {
	const device: KeepScreenAwake = { mode: KeepAwakeMode.Device, minutes: 30 };

	it('shows at its deadline from the last activity, not before', () => {
		vi.useFakeTimers();
		let now = 0;
		let showing = false;
		const due = vi.fn(() => {
			showing = true;
			return true;
		});
		const clock = new DisplayIdleClock(() => now, vi.fn());
		const saver = () => ({ afterMin: 1, showing, due });
		clock.configure(input, device, true, saver());
		now = 59_999;
		vi.advanceTimersByTime(59_999);
		expect(due).not.toHaveBeenCalled();
		now = 60_000;
		vi.advanceTimersByTime(1);
		expect(due).toHaveBeenCalledTimes(1);
		expect(showing).toBe(true);
		clock.dispose();
	});

	it('a touch restarts the deadline; Never never shows it', () => {
		vi.useFakeTimers();
		let now = 0;
		const due = vi.fn(() => true);
		const clock = new DisplayIdleClock(() => now, vi.fn());
		clock.configure(input, device, true, { afterMin: 1, showing: false, due });
		now = 50_000;
		vi.advanceTimersByTime(50_000);
		clock.activity();
		now = 100_000;
		vi.advanceTimersByTime(50_000);
		expect(due).not.toHaveBeenCalled();
		now = 110_000;
		vi.advanceTimersByTime(10_000);
		expect(due).toHaveBeenCalledTimes(1);
		const never = vi.fn(() => true);
		clock.configure(input, device, true, { afterMin: 0, showing: false, due: never });
		now += 10 * 60 * 60_000;
		vi.advanceTimersByTime(10 * 60 * 60_000);
		expect(never).not.toHaveBeenCalled();
		clock.dispose();
	});

	it('a busy guard (a recipe run) holds it off and is retried, not restarted', () => {
		vi.useFakeTimers();
		let now = 0;
		let busy = true;
		let showing = false;
		const due = vi.fn(() => {
			if (busy) return false;
			showing = true;
			return true;
		});
		const clock = new DisplayIdleClock(() => now, vi.fn());
		clock.configure(input, device, true, { afterMin: 1, showing: false, get due() { return due; } });
		now = 60_000;
		vi.advanceTimersByTime(60_000);
		expect(due).toHaveBeenCalledTimes(1);
		expect(showing).toBe(false);
		now = 65_000;
		vi.advanceTimersByTime(5_000);
		expect(showing).toBe(false);
		// The run ends: the saver shows on the next retry, not a fresh minute later.
		busy = false;
		now = 66_000;
		vi.advanceTimersByTime(1_000);
		expect(showing).toBe(true);
		clock.dispose();
	});

	it('"Until the screensaver starts" holds until it shows, then lets go', () => {
		vi.useFakeTimers();
		let now = 0;
		const apply = vi.fn();
		const clock = new DisplayIdleClock(() => now, apply);
		const until: KeepScreenAwake = { mode: KeepAwakeMode.UntilSaver, minutes: 30 };
		clock.configure(input, until, true, { afterMin: 1, showing: false, due: () => true });
		expect(apply).toHaveBeenLastCalledWith(true);
		now = 60_000;
		vi.advanceTimersByTime(60_000);
		expect(apply).toHaveBeenLastCalledWith(false);
		clock.dispose();
	});

	it('a hidden tab neither holds nor shows it', () => {
		vi.useFakeTimers();
		let now = 0;
		const due = vi.fn(() => true);
		const clock = new DisplayIdleClock(() => now, vi.fn());
		clock.configure(input, device, false, { afterMin: 1, showing: false, due });
		now = 10 * 60_000;
		vi.advanceTimersByTime(10 * 60_000);
		expect(due).not.toHaveBeenCalled();
		clock.dispose();
	});
});
