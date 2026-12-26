/**
 * A private-file read that never answers (#1343): each try to open the history
 * ends all the same, the next one looks again, and the late answer of an old
 * one starts nothing. On the real search (`start.ts`, `authority.ts`).
 */
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { bootHistoryDb, stopHistoryDb } from '#lib/history-db/start.js';
import { READ_MS } from '#lib/history-db/read-in-time.js';
import { FakeLocks } from '#lib/history-db/test-kit.js';
import { recipeCapturePending } from '#lib/history-db/recipe-capture.js';
import { HistoryOpening, OPEN_TRY_MS, RETRY_MS } from './opening.svelte.js';
import type { HistoryBags } from './history-bags.js';

const workers: { postMessage: ReturnType<typeof vi.fn>; terminate: () => void }[] = [];
const root = () => ({
	async *keys() { yield '.crema-history-at-0-0'; },
	getFileHandle: async () => { throw new DOMException('none', 'NotFoundError'); }
});

beforeEach(() => {
	// `start.ts` keeps its state for the page: each test is a page of its own.
	vi.resetModules();
	vi.useFakeTimers();
	vi.spyOn(console, 'warn').mockImplementation(() => {});
	vi.spyOn(console, 'info').mockImplementation(() => {});
	localStorage.clear();
	workers.length = 0;
	vi.stubGlobal('Worker', class { postMessage = vi.fn(); terminate = () => {}; constructor() { workers.push(this); } });
	vi.stubGlobal('BroadcastChannel', class { postMessage() {} close() {} });
	Object.defineProperty(navigator, 'locks', { configurable: true, value: new FakeLocks().forCtx('page') });
});
afterEach(() => {
	void stopHistoryDb();
	vi.useRealTimers();
	vi.unstubAllGlobals();
});

it('a search stuck on a storage read ends, and the next try finds the history, once', async () => {
	const late: ((root: unknown) => void)[] = [];
	const getDirectory = vi.fn(() => new Promise<unknown>((resolve) => { late.push(resolve); }));
	Object.defineProperty(navigator, 'storage', { configurable: true, value: { getDirectory } });
	const rows = vi.fn(async (next: { client: { status: { health: string } } } | null) => (next?.client.status.health === 'ok' ? 'ok' as const : 'unavailable' as const));
	const o = new HistoryOpening({ rows: rows as never, agree: async () => {}, pageBags: () => ({}) as HistoryBags });
	o.startWithout();

	const first = o.try();
	await vi.advanceTimersByTimeAsync(4 * READ_MS);
	expect(await Promise.race([first, Promise.resolve('stuck')])).toBe(false);
	expect(o.phase).toBe('closed');
	expect((await bootHistoryDb())?.client).toBeNull();
	expect(await Promise.race([recipeCapturePending(), vi.advanceTimersByTimeAsync(READ_MS).then(() => 'stuck')]), 'not known: it may wait').toBe(true);

	getDirectory.mockImplementation(async () => root());
	const stuck = late.splice(0);
	void o.try();
	await vi.advanceTimersByTimeAsync(0);
	const found = await bootHistoryDb();
	expect(found?.client).not.toBeNull();
	expect(found?.choice.target.file).toBe('history.db');
	// The old reads answer now.
	for (const answer of stuck) answer(root());
	await vi.advanceTimersByTimeAsync(10);
	expect(workers, 'one client was started').toHaveLength(1);
	await vi.advanceTimersByTimeAsync(OPEN_TRY_MS + RETRY_MS[0]);
	expect((await bootHistoryDb())?.client).toBe(found?.client);
	o.stop();
});

it('a page that shuts down during the search opens nothing once it answers', async () => {
	const { bootHistoryDb, stopHistoryDb } = await import('#lib/history-db/start.js');
	let answer!: (root: unknown) => void;
	const getDirectory = vi.fn(() => new Promise((resolve) => { answer = resolve; }));
	Object.defineProperty(navigator, 'storage', { configurable: true, value: { getDirectory } });
	const boot = bootHistoryDb();
	void stopHistoryDb();
	getDirectory.mockImplementation(async () => root());
	answer(root());
	await vi.advanceTimersByTimeAsync(READ_MS);
	const found = await boot;
	expect(found?.choice.reason, 'the search did find it').toBe('doneRecord');
	expect(found?.client).toBeNull();
	expect(workers).toHaveLength(0);
});

it('a scan whose Worker never answers ends, and the history is unavailable, not copied again', async () => {
	const { bootHistoryDb } = await import('#lib/history-db/start.js');
	const { HISTORY_SCAN_MS } = await import('#lib/history-db/stage.js');
	// A done-record cut short: some file is the history, but not which.
	const torn = { async *keys() {}, getFileHandle: async () => ({ getFile: async () => ({ text: async () => '{"sta' }) }) };
	Object.defineProperty(navigator, 'storage', { configurable: true, value: { getDirectory: async () => torn } });
	const boot = bootHistoryDb();
	await vi.advanceTimersByTimeAsync(HISTORY_SCAN_MS + 1);
	const got = await Promise.race([boot, Promise.resolve('stuck')]);
	expect(workers).toHaveLength(1);
	expect(got).toMatchObject({ client: null, choice: { unavailable: 'scan:failed' } });
});
