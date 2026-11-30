import { describe, expect, it } from 'vitest';
import { canToggleDay, dayOn, toggleDay } from './schedule-days';

describe('schedule day chips', () => {
	it('every day is an empty list, and taking one off leaves six', () => {
		expect(dayOn([], 3)).toBe(true);
		expect(toggleDay([], 1)).toEqual([2, 3, 4, 5, 6, 7]);
		expect(toggleDay([2, 3, 4, 5, 6, 7], 1)).toEqual([]);
		expect(toggleDay([3], 1)).toEqual([1, 3]);
	});

	it('the last day left stays (taking it would mean every day)', () => {
		expect(canToggleDay([3], 3)).toBe(false);
		expect(toggleDay([3], 3)).toEqual([3]);
		expect(canToggleDay([3], 4)).toBe(true);
	});
});
