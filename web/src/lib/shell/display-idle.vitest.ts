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
