/**
 * Shared set-up for the local recipe app tests: a test-only OPFS journal,
 * synthetic scale and shot frames, and one controlled clock. Every timer,
 * `Date` and `performance.now()` is Vitest's fake (as in
 * `history-source/once.vitest.ts`): time moves only when a test drives it,
 * so a core input never carries a timestamp older than the core's clock.
 */
import { vi } from 'vitest';
import type { FakeLocks } from '#lib/history-db/test-kit.js';
import { RECIPE_CAPTURE_LOCK, RECIPE_JOURNAL_NAME, recipeInbox, type RecipeJournalItem } from '#lib/history-db/recipe-capture.js';
import type { RecipeCaptureCoordinator } from '#lib/history/recipe-capture.js';

/**
 * Real time for each test of a file that uses this kit, unless the test sets
 * its own. A test here runs the whole app and steps the fake clock a
 * millisecond at a time, each step a real event-loop turn: 1 to 3 s on a
 * quiet machine, 4 to 6 s on a loaded one, past Vitest's 5 s. {@link drive}
 * still fails on the test clock when nothing settles.
 */
vi.setConfig({ testTimeout: 60_000 });

/** Test-only OPFS atomic replacement, one text per file name (the recipe
 * journal and inbox); it outlives a module reload. */
export function journalFile(): void {
	const files = new Map<string, string>();
	Object.defineProperty(navigator, 'storage', { configurable: true, value: { getDirectory: async () => ({
		async getFileHandle(name: string, opts?: { create?: boolean }) {
			if (!files.has(name)) {
				if (!opts?.create) throw new DOMException('missing', 'NotFoundError');
				files.set(name, '');
			}
			return { getFile: async () => ({ text: async () => files.get(name) ?? '' }), createWritable: async () => {
				let staged = '';
				return { write: async (value: string) => { staged = value; }, close: async () => { files.set(name, staged); }, abort: async () => {} };
			} };
		},
		async removeEntry(name: string) { files.delete(name); }
	}) } });
}

/** The journal item an older version left; nothing writes it now. */
export async function plantJournal(item: RecipeJournalItem): Promise<void> {
	const file = await (await navigator.storage.getDirectory()).getFileHandle(RECIPE_JOURNAL_NAME, { create: true });
	const out = await file.createWritable();
	await out.write(JSON.stringify(item));
	await out.close();
}

/** Until all the app's recipe changes are written, and its ordinary writers go again. */
export async function saved(app: unknown): Promise<void> {
	const { localRecipe } = app as { localRecipe: RecipeCaptureCoordinator };
	for (let i = 0; i < 5_000; i++) {
		if (localRecipe.holdingIdle && !localRecipe.holdsChanges && !(await recipeInbox.entries()).length) return;
		await vi.advanceTimersByTimeAsync(1);
	}
	throw new Error('recipe changes never saved');
}

/** The same synthetic Bookoo frame the core's scale unit tests use. */
export function bookoo(g: number): Uint8Array {
	const c = Math.round(g * 100);
	const bytes = new Uint8Array(20);
	bytes.set([3, 0x0b, 0, 0, 0, 0, 0x2b, (c >> 16) & 0xff, (c >> 8) & 0xff, c & 0xff]);
	bytes[19] = bytes.slice(0, 19).reduce((a, b) => a ^ b, 0);
	return bytes;
}

/** One DE1 shot sample frame. */
export const SAMPLE = new Uint8Array([0x12, 0x34, 0x90, 0x00, 0x28, 0x00, 0x5C, 0x80, 0x00, 0x58, 0x00, 0x5A, 0x00, 0x5D, 0x00, 0x60, 0x40, 0x03, 0x96]);

export const RECIPE_FIXTURE = { v: 1, id: 'recipe:example', name: 'Example', createdAt: 1, updatedAt: 1, steps: [
	{ id: 's_setup001', kind: 'instruction', body: 'Prepare the cup' },
	{ id: 's_shot0001', kind: 'shot', profile: { type: 'profile', id: 'profile:example', name: 'Example' }, doseG: 18, yieldTarget: { mode: 'grams', value: 36 } }
] };

/**
 * Whether Vitest is fetching a module for this test file. Only the fetch
 * counts, not the module's own run, which may wait for the clock (`+layout.ts`
 * does); `vi.dynamicImportSettled()` waits for both. The set is Vitest's own,
 * so without it this throws rather than let `drive` go back to guessing.
 */
function modulesLoading(): boolean {
	const worker = (globalThis as { __vitest_worker__?: { resolvingModules?: Set<string> } }).__vitest_worker__;
	if (!worker?.resolvingModules) throw new Error('Vitest no longer says which modules it is fetching: fix modulesLoading()');
	return worker.resolvingModules.size > 0;
}

/**
 * Settle `p` on the controlled clock: 0 ms steps first (the fake Worker and
 * channel hops are zero-delay timers), then 1 ms steps for the timed waits.
 * Fails rather than hangs when `ms` of test-clock time pass unsettled.
 *
 * The clock moves only while a fake timer is pending. With none, nothing on
 * the test clock can settle `p`: it waits on real work (a module import, a
 * file read, the history wasm's compile), which takes real time however far
 * the fake clock runs. Each step is one real event-loop turn, so stepping the
 * clock through such a wait spent the budget at the loop's speed, tens of
 * steps per real millisecond: a wasm load slowed past ~100 ms on a busy CI
 * runner failed with `never settled` (#1084, #1089). A real wait is bounded
 * by the test's own timeout instead.
 *
 * A module still being fetched holds the clock too, whatever timers are
 * pending: an open tab always has one, and `+layout.ts` spent the whole budget
 * before it had loaded (#1471's CI).
 */
export async function drive<T>(p: Promise<T>, ms = 30_000): Promise<T> {
	let out: { v?: T; e?: unknown; done: boolean } = { done: false };
	p.then((v) => (out = { v, done: true }), (e) => (out = { e, done: true }));
	for (let i = 0; i < 50 && !out.done; i++) await vi.advanceTimersByTimeAsync(0);
	let spent = 0;
	while (!out.done) {
		if (vi.getTimerCount() === 0 || modulesLoading()) {
			// One real turn for the real work, the clock where it is.
			await vi.advanceTimersByTimeAsync(0);
			continue;
		}
		if (spent >= ms) throw new Error(`never settled in ${ms} ms of test-clock time`);
		await vi.advanceTimersByTimeAsync(1);
		spent++;
	}
	if (out.e !== undefined) throw out.e;
	return out.v as T;
}

/** Advance the one clock by `ms` and return the new `performance.now()`. */
export async function advance(ms: number): Promise<number> {
	await vi.advanceTimersByTimeAsync(ms);
	return performance.now();
}

/**
 * Count the history owner's refused ordinary writes (`recipeBusy`: its shared
 * writer gate was unavailable because a recipe change was being written). Install
 * before the tab opens; a deterministic test expects none.
 */
export function countRecipeBusy(locks: FakeLocks): { count: number } {
	const counter = { count: 0 };
	const forCtx = locks.forCtx.bind(locks);
	locks.forCtx = (ctx) => {
		const inner = forCtx(ctx);
		return { ...inner, request: (name, options, callback) => inner.request(name, options, (lock) => {
			if (lock === null && name === RECIPE_CAPTURE_LOCK && options.mode === 'shared' && ctx.includes('/w')) counter.count++;
			return callback(lock);
		}) };
	};
	return counter;
}

/**
 * The page's 250 ms hand-step ticker, replaced by explicit
 * `core.onTick(performance.now())` calls at chosen points: no tick holds
 * the writer lock while a test's ordinary history write is in flight.
 */
export function explicitTicks(app: unknown): void {
	const internals = app as { startBrewTick(): void; stopBrewTick(): void };
	internals.stopBrewTick();
	internals.startBrewTick = () => {};
}
