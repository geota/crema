/**
 * #1015: a backup's bags and shots come from the same side of every shot. A
 * shot that finishes while the walk begins (its row and its bag's debit land
 * together) must not go out with its bag's balance from before it: a restore
 * would put that balance back, the dose counted twice over.
 */
import { afterEach, beforeAll, beforeEach, expect, it, vi } from 'vitest';
import { getBeanStore } from '#lib/bean/index.js';
import { coerceBean } from '#lib/bean/model.js';
import { getHistoryStore, type StoredShot } from '#lib/history/index.js';
import { getHistorySource } from '#lib/history-source/source.js';
import { initTestWasm } from '#lib/testing/test-init.js';
import { buildBackupJsonl } from './index';

beforeAll(async () => {
	await initTestWasm();
});

beforeEach(() => {
	localStorage.clear();
	getBeanStore().clearAll();
	getHistoryStore().clearAllShots();
});

afterEach(() => {
	vi.restoreAllMocks();
});

const BAG = 'bean:example-bag';

const shot = (id: string, bagDebit: number): StoredShot =>
	({
		formatVersion: 3,
		id,
		completedAt: 1_700_000_000_000,
		profileName: 'Example',
		metadata: {},
		record: { duration: 30_000, samples: [] },
		tags: [],
		bagDebit
	}) as unknown as StoredShot;

/** The bag's `remaining` as the backup wrote it. */
function backedUpRemaining(jsonl: string): number | undefined {
	for (const line of jsonl.split('\n')) {
		if (!line.includes(BAG)) continue;
		const found = JSON.stringify(JSON.parse(line)).match(/"remaining":(-?[0-9.]+)/);
		if (found) return Number(found[1]);
	}
	return undefined;
}

it('a shot that finishes as the walk begins goes out with its bag already debited', async () => {
	const beans = getBeanStore();
	beans.upsertBean({ ...coerceBean({ id: BAG, name: 'Example bag' })!, bagSize: 250, remaining: 100 });
	const source = getHistorySource();
	const exportShots = source.exportShots.bind(source);
	let finished = false;
	vi.spyOn(source, 'exportShots').mockImplementation(async () => {
		if (!finished) {
			// The shot completes after the bags were taken, before the walk's cut.
			finished = true;
			beans.debitBean(BAG, 18);
			getHistoryStore().insertPulled(shot('shot:example', 18));
		}
		return exportShots();
	});

	const built = await buildBackupJsonl('test');

	expect(built?.contents.shots).toBe(1);
	expect(backedUpRemaining(built!.jsonl)).toBe(82);
});

it('bags that keep changing as the walk begins refuse the backup rather than write it torn', async () => {
	const beans = getBeanStore();
	beans.upsertBean({ ...coerceBean({ id: BAG, name: 'Example bag' })!, bagSize: 250, remaining: 100 });
	const source = getHistorySource();
	const exportShots = source.exportShots.bind(source);
	let n = 0;
	vi.spyOn(source, 'exportShots').mockImplementation(async () => {
		beans.debitBean(BAG, 1);
		getHistoryStore().insertPulled(shot(`shot:example-${++n}`, 1));
		return exportShots();
	});

	await expect(buildBackupJsonl('test')).rejects.toThrow(/bags changed/);
});

it("bags edited without a balance changing, as a photo import does, don't refuse the backup", async () => {
	const beans = getBeanStore();
	beans.upsertBean({ ...coerceBean({ id: BAG, name: 'Example bag' })!, bagSize: 250, remaining: 100 });
	const source = getHistorySource();
	const exportShots = source.exportShots.bind(source);
	let n = 0;
	const walk = vi.spyOn(source, 'exportShots').mockImplementation(async () => {
		beans.updateBean(BAG, { notes: `edit ${++n}` });
		return exportShots();
	});

	const built = await buildBackupJsonl('test');

	expect(walk).toHaveBeenCalledOnce();
	expect(backedUpRemaining(built!.jsonl)).toBe(100);
});

it('the walk begins only once the rows recorded so far are written: none goes out debited but missing', async () => {
	// On stage 2 the walk reads `history.db`, which a recorded row reaches
	// only when its write lands; its bag's debit is already in the library.
	let land = (): void => {};
	vi.spyOn(getHistoryStore(), 'queuedWritesLanded').mockImplementation(() => new Promise<void>((resolve) => (land = resolve)));
	const walk = vi.spyOn(getHistorySource(), 'exportShots');

	const building = buildBackupJsonl('test');
	for (let i = 0; i < 10; i++) await Promise.resolve();
	expect(walk).not.toHaveBeenCalled();

	land();
	await building;
	expect(walk).toHaveBeenCalled();
});

it('a shot that finishes while the recorded rows are still being written is in the backup with its debit', async () => {
	const beans = getBeanStore();
	beans.upsertBean({ ...coerceBean({ id: BAG, name: 'Example bag' })!, bagSize: 250, remaining: 100 });
	const source = getHistorySource();
	const exportShots = source.exportShots.bind(source);
	// As on stage 2: the walk reads the store, which has a row only once the
	// write queued for it has landed.
	let landed = 0;
	const history = getHistoryStore();
	let waits = 0;
	vi.spyOn(history, 'queuedWritesLanded').mockImplementation(async () => {
		const rows = source.liveCount();
		// The shot completes during the first wait, which doesn't cover its row.
		if (waits++ === 0) {
			beans.debitBean(BAG, 18);
			history.insertPulled(shot('shot:example', 18));
		}
		landed = rows;
	});
	vi.spyOn(source, 'exportShots').mockImplementation(async () => {
		const all = await exportShots();
		const stored = landed;
		return {
			...all,
			total: stored,
			async *pass() {
				let n = 0;
				for await (const s of all.pass()) if (n++ < stored) yield s;
			}
		};
	});

	const built = await buildBackupJsonl('test');

	expect(built?.contents.shots).toBe(1);
	expect(backedUpRemaining(built!.jsonl)).toBe(82);
});

it('a backup says how many shots are still being saved, and stops (X70)', async () => {
	const beans = getBeanStore();
	const history = getHistoryStore();
	beans.upsertBean({ ...coerceBean({ id: BAG, name: 'Example bag' })!, bagSize: 250, remaining: 100 });
	beans.bagsAreHistorys();
	vi.spyOn(history, 'landTakes').mockResolvedValue(false);
	const waiting = vi.spyOn(history, 'waitingTakes', 'get');
	try {
		waiting.mockReturnValue(2);
		await expect(buildBackupJsonl()).rejects.toThrow('2 shots are still being saved and would be missing from the backup.');
		waiting.mockReturnValue(1);
		await expect(buildBackupJsonl()).rejects.toThrow('1 shot is still being saved');
		waiting.mockReturnValue(0);
		await expect(buildBackupJsonl()).rejects.toThrow('Still saving a shot.');
	} finally { beans.bagsAreOwn(); }
});
