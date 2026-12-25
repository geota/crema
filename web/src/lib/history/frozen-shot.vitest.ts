/**
 * Shots an older build kept when a restore had frozen their tab (v0.11.0 to
 * v0.13.0): the next start records each the normal way, row, series and
 * debit, once.
 */
import { beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { initTestWasm } from '#lib/testing/test-init.js';
import { coerceBean, getBeanStore } from '#lib/bean/index.js';
import { FROZEN_SHOTS_KEY, peekFrozenShots } from '#lib/restore/tab-safety.js';
import { getHistoryStore } from './store.svelte';
import { p3RowsOf } from '#lib/history/p3-rows.js';

vi.mock('#lib/bean/bag-empty-prompt.js', () => ({ promptBagEmpty: () => {} }));

const { commitFrozenShots } = await import('./shot-persistence');

/** `ids` as those builds kept them: 18 g each, from bag `a`. */
function kept(...ids: string[]): void {
	localStorage.setItem(FROZEN_SHOTS_KEY, JSON.stringify(ids.map((id) => ({
		captured: {
			formatVersion: 3,
			id,
			completedAt: 1_700_000_000_000,
			metadata: { dose: 18 },
			bean: { beanId: 'a', name: 'a' },
			record: { duration: 28_000, samples: [{ elapsed: 0, sample: { groupPressure: 9 } }] }
		},
		beanId: 'a',
		dose: 18,
		live: true
	}))));
}

beforeAll(async () => {
	await initTestWasm();
});

beforeEach(() => {
	localStorage.clear();
	getBeanStore().clearAll();
	getHistoryStore().clearAllShots();
	getBeanStore().upsertBean({ ...coerceBean({ id: 'a', name: 'a' })!, bagSize: 250, remaining: 100 });
});

describe('a shot an older build kept', () => {
	it('is recorded with its debit, once', async () => {
		kept('shot:frozen');
		await commitFrozenShots(null);
		expect(getHistoryStore().get('shot:frozen')?.bagDebit).toBe(18);
		expect(getBeanStore().getBean('a')?.remaining).toBe(82);
		await commitFrozenShots(null);
		expect(p3RowsOf(getHistoryStore()).live.filter((s) => s.id === 'shot:frozen')).toHaveLength(1);
	});

	it('waits while a recipe lease fences the library, then is recorded with its debit once (#1063 review 3)', async () => {
		kept('shot:frozen');
		const { enterLocalRecipeWriter } = await import('#lib/history-db/recipe-capture.js');
		const leave = enterLocalRecipeWriter();
		let replay: Promise<void>;
		try {
			replay = commitFrozenShots(null);
			for (let i = 0; i < 20; i++) await Promise.resolve();
			expect(getHistoryStore().get('shot:frozen'), 'no row without its debit').toBeUndefined();
			expect(getBeanStore().getBean('a')?.remaining).toBe(100);
			expect(peekFrozenShots().map((s) => s.captured.id)).toEqual(['shot:frozen']);
		} finally { leave(); }
		// Admitted again in the same session: the same replay saves it (#1063 review 2.3).
		await replay;
		expect(getHistoryStore().get('shot:frozen')?.bagDebit).toBe(18);
		expect(getBeanStore().getBean('a')?.remaining).toBe(82);
		expect(p3RowsOf(getHistoryStore()).live.filter((s) => s.id === 'shot:frozen')).toHaveLength(1);
	});

	it('where history holds the bags its row takes, and it is kept until that row is safe (X70)', async () => {
		kept('shot:frozen');
		const history = getHistoryStore();
		getBeanStore().bagsAreHistorys();
		const safe = vi.spyOn(history, 'isSafe').mockReturnValue(false);
		try {
			await commitFrozenShots(null);
			expect(history.get('shot:frozen')).toMatchObject({ debitNow: { kind: 'new', doseG: 18 } });
			expect(history.get('shot:frozen')?.bagDebit).toBeUndefined();
			expect(getBeanStore().getBean('a')?.remaining, 'history takes it').toBe(100);
			expect(peekFrozenShots()).toHaveLength(1);
			safe.mockReturnValue(true);
			await commitFrozenShots(null);
			expect(p3RowsOf(history).live.filter((s) => s.id === 'shot:frozen')).toHaveLength(1);
			expect(peekFrozenShots()).toEqual([]);
		} finally {
			safe.mockRestore();
			getBeanStore().bagsAreOwn();
		}
	});

	it('stays kept when recording it fails', async () => {
		kept('shot:fails');
		const spy = vi.spyOn(getHistoryStore(), 'recordCaptured').mockImplementation(() => {
			throw new Error('quota');
		});
		await expect(commitFrozenShots(null)).rejects.toThrow('quota');
		spy.mockRestore();
		expect(peekFrozenShots()).toHaveLength(1);
	});

	it('already in history is not recorded or debited twice', async () => {
		kept('shot:dup');
		const stash = localStorage.getItem(FROZEN_SHOTS_KEY)!;
		await commitFrozenShots(null);
		expect(getBeanStore().getBean('a')?.remaining).toBe(82);
		localStorage.setItem(FROZEN_SHOTS_KEY, stash);
		await commitFrozenShots(null);
		expect(p3RowsOf(getHistoryStore()).live.filter((s) => s.id === 'shot:dup')).toHaveLength(1);
		expect(getBeanStore().getBean('a')?.remaining).toBe(82);
		expect(peekFrozenShots()).toEqual([]);
	});

	it('survives a boot that stops part-way: recorded before it is removed', async () => {
		kept('shot:one', 'shot:two');
		expect(peekFrozenShots()).toHaveLength(2);
		const store = getHistoryStore();
		const record = store.recordCaptured.bind(store);
		const spy = vi.spyOn(store, 'recordCaptured').mockImplementation((captured) => {
			if (captured.id === 'shot:two') throw new Error('the tab closed');
			return record(captured);
		});
		await expect(commitFrozenShots(null)).rejects.toThrow('the tab closed');
		spy.mockRestore();
		// Nothing stashed is gone; the next boot finishes, once per shot.
		expect(peekFrozenShots().map((s) => s.captured.id)).toEqual(['shot:one', 'shot:two']);
		await commitFrozenShots(null);
		expect(store.get('shot:one')).toBeDefined();
		expect(store.get('shot:two')).toBeDefined();
		expect(getBeanStore().getBean('a')?.remaining).toBe(64);
		expect(peekFrozenShots()).toEqual([]);
	});
});
