/**
 * #1015: the real write barrier under a backup. A recorded row reaches
 * `crema-history` a moment after its bag is debited, so the walk waits for a
 * row that is still being written.
 */
import { afterAll, beforeAll, beforeEach, expect, it, vi } from 'vitest';
import { getBeanStore } from '#lib/bean/index.js';
import { coerceBean } from '#lib/bean/model.js';
import { HistoryDb } from '#lib/history/history-db.js';
import { freshStorage } from '#lib/history/idb-test-kit.js';
import { getHistoryStore } from '#lib/history/index.js';
import { getHistorySource } from '#lib/history-source/source.js';
import { realSamples, realShot } from '#lib/testing/real-shots.js';
import { initTestWasm } from '#lib/testing/test-init.js';
import { buildBackupJsonl } from './index';

const realIdb = (globalThis as { indexedDB?: unknown }).indexedDB;
beforeAll(async () => {
	await initTestWasm();
});
afterAll(() => {
	vi.restoreAllMocks();
	(globalThis as { indexedDB?: unknown }).indexedDB = realIdb;
});
beforeEach(() => {
	freshStorage();
});

it('a backup made while a shot is being written waits for it', async () => {
	const beans = getBeanStore();
	beans.upsertBean({ ...coerceBean({ id: 'bean:example-bag', name: 'Example bag' })!, bagSize: 250, remaining: 100 });
	const history = getHistoryStore();
	await history.whenReady();

	const putShots = HistoryDb.prototype.putShots;
	let write = (): void => {};
	const held = new Promise<void>((resolve) => (write = resolve));
	let writing = false;
	let written = false;
	vi.spyOn(HistoryDb.prototype, 'putShots').mockImplementation(async function (this: HistoryDb, ...args) {
		writing = true;
		await held;
		const out = await putShots.apply(this, args);
		written = true;
		return out;
	});
	const source = getHistorySource();
	const exportShots = source.exportShots.bind(source);
	let writtenAtWalk: boolean | undefined;
	vi.spyOn(source, 'exportShots').mockImplementation(async () => {
		writtenAtWalk ??= written;
		return exportShots();
	});

	beans.debitBean('bean:example-bag', 18);
	history.insertPulled(realShot(1, realSamples(5, 1)));
	const building = buildBackupJsonl('test');
	await vi.waitFor(() => expect(writing).toBe(true));
	// Long enough for a backup that doesn't wait to have begun its walk.
	await new Promise((resolve) => setTimeout(resolve, 50));
	expect(writtenAtWalk, 'the walk has not begun').toBeUndefined();

	write();
	const built = await building;
	expect(writtenAtWalk).toBe(true);
	expect(built?.contents.shots).toBe(1);
});
