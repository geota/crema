/**
 * #1375: after a recovery of a lost history, backup and restore in the same
 * page use the new file. The lost screen's own "Restore a backup", over the
 * real `start.ts`, history store and restore; only the Worker is the kit's.
 */
import { afterAll, beforeAll, expect, it, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { goto } from '$app/navigation';
import type { StageChoice } from '#lib/history-db/stage.js';

vi.mock('$app/navigation', () => ({ goto: vi.fn(() => Promise.resolve()) }));
vi.mock('#lib/components/shared/confirm-dialog.svelte.js', () => ({
	confirmDialog: vi.fn(async () => true),
	confirmAction: vi.fn(async () => true)
}));
/** A boot on stage 2 whose `history.db` is gone. */
vi.mock('#lib/history-db/stage.js', async (importOriginal) => ({
	...(await importOriginal<typeof import('#lib/history-db/stage.js')>()),
	chooseStage: async (): Promise<Partial<StageChoice>> => ({
		stage: 2,
		expect: { role: 'authority', file: 'history.db', generation: 0 },
		target: { pool: 'db', generation: 0, file: 'history.db', role: 'authority', create: false, journal: 'exclusiveWal' }
	})
}));

import { initTestWasm } from '#lib/testing/test-init.js';
import { freshStorage } from '#lib/history/idb-test-kit.js';
import { HistoryDb } from '#lib/history/history-db.js';
import { keepHistoryLive } from '#lib/history/live.svelte.js';
import { getHistoryStore } from '#lib/history/store.svelte.js';
import { buildBackupJsonl, restoreBackup } from '#lib/backup/index.js';
import { flipDisk, flipEnv } from '#lib/history-db/flip-kit.js';
import { FakeRecords } from '#lib/history-db/test-kit.js';
import { historyDb, historyStage } from '#lib/history-db/start.js';
import HistoryStorageStrip from '#lib/shell/HistoryStorageStrip.svelte';
import { historyWasmBuilt } from './sqlite-kit';
import { useStage2Seam } from './stage2';
import { journalFile } from '#lib/state/local-recipe-kit.js';
import { takeOrdinaryAdmission } from '#lib/state/boot-admission.js';
import { historyOpening } from '#lib/history/opening.svelte.js';

const fixture = readFileSync(resolve(process.cwd(), '../core/de1-domain/tests/fixtures/backup/web-backup.crema.jsonl'), 'utf8');
// The page reads what the Worker wrote: one OPFS root.
const records = new FakeRecords();
vi.mock('#lib/history-db/authority.js', async (importOriginal) => ({
	...(await importOriginal<typeof import('#lib/history-db/authority.js')>()),
	opfsRecords: () => records
}));
const isShot = (line: string) => line.includes('"kind":"shot"');
const realIdb = (globalThis as { indexedDB?: unknown }).indexedDB;
beforeAll(async () => {
	await initTestWasm();
});
afterAll(() => {
	vi.unstubAllGlobals();
	(globalThis as { indexedDB?: unknown }).indexedDB = realIdb;
});

it.runIf(historyWasmBuilt)('the lost screen’s Restore a backup restores into the new history without a reload', async () => {
	const env = flipEnv(flipDisk(), records);
	vi.stubGlobal('Worker', function () { return env.makeWorker('page'); });
	vi.stubGlobal('BroadcastChannel', function (name: string) { return env.bus.channel(name, 'page'); });
	Object.defineProperty(navigator, 'locks', { configurable: true, value: env.locks.forCtx('page') });
	freshStorage({ stage2: historyStage });
	journalFile();
	const made = new HistoryDb({ expectExisting: () => false });
	await made.open();
	made.close();

	void useStage2Seam();
	// As a page that starts without recipes does.
	await takeOrdinaryAdmission();
	historyOpening().startWithout();
	void historyOpening().try();
	const history = getHistoryStore();
	// As the layout does once the app is up.
	const stopLive = keepHistoryLive();
	await expect.poll(() => history.health, { timeout: 20_000 }).toBe('lost');
	const target = document.body.appendChild(document.createElement('div'));
	const strip = mount(HistoryStorageStrip, { target });
	try {
		flushSync();
		[...target.querySelectorAll('button')].find((b) => b.textContent?.includes('Restore a backup'))!.click();
		await expect.poll(() => vi.mocked(goto).mock.calls, { timeout: 20_000 }).toEqual([['/settings#sharing']]);

		const { outcome } = await restoreBackup(fixture, 'wipe');
		expect(outcome.kind).toBe('done');
		const shots = fixture.split('\n').filter(isShot).length;
		expect(shots).toBeGreaterThan(0);
		expect(await historyDb()!.read('count', {})).toBe(shots);
		expect((await buildBackupJsonl())!.jsonl.split('\n').filter(isShot)).toHaveLength(shots);
	} finally {
		await unmount(strip);
		stopLive();
		historyOpening().stop();
		await historyDb()?.stop();
	}
}, 60_000);
