/**
 * `drive`, the local recipe tests' settle-on-the-test-clock helper: a wait
 * on real work (a module import, a file read, a wasm compile) neither moves
 * the test clock nor spends its budget, and a timed wait that never comes
 * still fails rather than hangs.
 */
import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { drive } from './local-recipe-kit';

// Taken before the fake clock is installed: stands in for real work.
const realSetTimeout = globalThis.setTimeout;
const realWork = (ms: number) => new Promise<string>((resolve) => realSetTimeout(() => resolve('done'), ms));

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

test('a real wait settles without spending the budget, the test clock where it was', async () => {
	const before = Date.now();
	// 300 real ms against a 100 ms budget: one-ms steps spin through that in a few real ms.
	expect(await drive(realWork(300), 100)).toBe('done');
	expect(Date.now()).toBe(before);
});

test('a timed wait settles on the test clock', async () => {
	const before = Date.now();
	expect(await drive(new Promise((resolve) => setTimeout(() => resolve('late'), 5_000)))).toBe('late');
	expect(Date.now() - before).toBe(5_000);
});

test('a timer that never fires in the budget fails rather than hangs', async () => {
	await expect(drive(new Promise((resolve) => setTimeout(resolve, 60_000)), 1_000)).rejects.toThrow('never settled');
});

test('a module load spends none of the budget, though a timer is pending', async () => {
	vi.resetModules();
	const pending = setInterval(() => {}, 60_000);
	try {
		const before = Date.now();
		await drive(import('./app.svelte.js'));
		expect(Date.now() - before).toBeLessThan(100);
	} finally { clearInterval(pending); }
}, 60_000);
