import { afterEach, describe, expect, it, vi } from 'vitest';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import type { ScreenHoldInput } from '#lib/core/crema-core.js';
import { DisplayIdleClock, idleDisplay } from './display-idle.js';

const input: ScreenHoldInput = {
	settingOn: false, shotRunning: false, runHoldsScreen: false,
	firmwareFlashing: false, idleHoldsScreen: false
};

afterEach(() => vi.useRealTimers());

describe('display idle deadlines (#961)', () => {
	it('matches the shared conformance vectors', () => {
		const vectors = JSON.parse(readFileSync(resolve(process.cwd(), '../core/de1-domain/tests/fixtures/conformance/idle_display.json'), 'utf8')).cases;
		for (const v of vectors) {
			expect(idleDisplay(v.input.idleMs, v.input.screensaverAfterMin, v.input.screenOffAfterMin), v.name).toEqual(v.expected);
		}
	});

	it('expires from last activity, not a snapshot refresh or a settings render', () => {
		vi.useFakeTimers();
		let now = 0;
		const apply = vi.fn();
		const clock = new DisplayIdleClock(() => now, apply);
		clock.configure(input, 1, true);
		expect(apply).toHaveBeenLastCalledWith(true);
		now = 45000;
		vi.advanceTimersByTime(45000);
		clock.configure({ ...input }, 1, true);
		now = 59999;
		vi.advanceTimersByTime(14999);
		expect(apply).toHaveBeenLastCalledWith(true);
		now = 60000;
		vi.advanceTimersByTime(1);
		expect(apply).toHaveBeenLastCalledWith(false);
		clock.activity();
		expect(apply).toHaveBeenLastCalledWith(true);
		clock.configure(input, 1, false);
		expect(apply).toHaveBeenLastCalledWith(false);
		clock.configure(input, 1, true);
		expect(apply).toHaveBeenLastCalledWith(true);
		clock.dispose();
		expect(apply).toHaveBeenLastCalledWith(false);
	});

	it('a required hold survives the expiry but releases when that requirement ends', () => {
		vi.useFakeTimers();
		let now = 0;
		const apply = vi.fn();
		const clock = new DisplayIdleClock(() => now, apply);
		clock.configure({ ...input, firmwareFlashing: true }, 1, true);
		now = 60000;
		vi.advanceTimersByTime(60000);
		expect(apply).toHaveBeenLastCalledWith(true);
		clock.configure(input, 1, true);
		expect(apply).toHaveBeenLastCalledWith(false);
		clock.dispose();
	});
});
