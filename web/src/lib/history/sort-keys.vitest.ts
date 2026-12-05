/**
 * History offers the core's six sort keys on web, as on Android (#641): each
 * core key maps to a page sort field, and the index query sends it back.
 */
import { beforeAll, describe, expect, it } from 'vitest';
import { initTestWasm } from '#lib/testing/test-init.js';
import { ListKind, sortKeys } from '#lib/bean/list-view.js';
import { fieldOfSortKey } from './index-query';
import { sortShots } from './list-filter';
import type { AnyShot } from './model';

beforeAll(async () => {
	await initTestWasm();
});

describe('History sort keys (#641)', () => {
	it('every core key has a page field, in the core order', () => {
		const keys = sortKeys(ListKind.Shots).keys.map((k) => k.key);
		expect(keys).toEqual(['date', 'rating', 'profile', 'bean', 'yield', 'time']);
		expect(keys.map(fieldOfSortKey)).toEqual(['completedAt', 'rating', 'profileName', 'beanName', 'yield', 'time']);
	});

	it('the in-memory sort orders by yield (settled, else final weight) and by time', () => {
		const shot = (id: string, at: number, yieldOut: number | null, finalWeight: number | null, duration: number) =>
			({
				id,
				completedAt: at,
				metadata: { yieldOut },
				summary: { finalWeight, peakWeight: null, peakPressure: 0, peakTemp: 0 },
				record: { duration }
			}) as unknown as AnyShot;
		const rows = [shot('a', 1, 36, 40, 30_000), shot('b', 2, null, 42, 25_000), shot('c', 3, null, null, 28_000)];
		expect(sortShots(rows, 'yield', 'desc').map((s) => s.id)).toEqual(['b', 'a', 'c']);
		expect(sortShots(rows, 'time', 'asc').map((s) => s.id)).toEqual(['b', 'c', 'a']);
	});
});
