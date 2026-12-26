/** Opening the history again by itself (#1343): one operation, in order, on a timer. */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { HistoryDbClient } from '#lib/history-db/client.js';
import type { HistoryBoot } from '#lib/history-db/start.js';
import { recipeChangesWaiting, watchRecipeChanges } from '#lib/history-db/recipe-capture.js';
import { appBoot, resetAppBootForTest } from '#lib/state/app-boot.svelte.js';
import type { HistoryBags } from './history-bags.js';
import { HistoryOpening, OPEN_TRY_MS, RETRY_MS, recipesOffLine, type OpeningDeps } from './opening.svelte.js';

type Health = 'loading' | 'ok' | 'lost' | 'too_new' | 'unavailable';
class FakeClient {
	status = { health: 'loading' as Health, reason: '' };
	readonly #on = new Set<() => void>();
	left: string[] = [];
	acquire = vi.fn();
	constructor(readonly steps: string[]) {}
	onStatus = (f: () => void) => { this.#on.add(f); return () => this.#on.delete(f); };
	drain = vi.fn(async () => { this.steps.push('shots'); return { waiting: this.left } as never; });
	set(health: Health, reason = ''): void { this.status = { health, reason }; for (const f of this.#on) f(); }
}

let steps: string[];
let client: FakeClient;
let visible: boolean;
let bags: { reconcile: ReturnType<typeof vi.fn> };
const stage2 = () => ({ client: client as unknown as HistoryDbClient, choice: { stage: 2, reason: 'done' } }) as unknown as HistoryBoot;

function opening(over: Partial<OpeningDeps> = {}): HistoryOpening {
	const o: HistoryOpening = new HistoryOpening({
		boot: vi.fn(async () => stage2()),
		agree: vi.fn(async () => { steps.push('change'); }),
		// As the store: what waits first, then the rows.
		rows: vi.fn(async (next) => {
			const health = next?.client.status.health;
			if (health !== 'ok') return health === 'lost' ? 'lost' as const : 'unavailable' as const;
			try { await o.prepare(next!.client as HistoryDbClient); } catch { return 'unavailable' as const; }
			steps.push('rows');
			return 'ok' as const;
		}),
		pageBags: () => bags as unknown as HistoryBags,
		changeWaits: async () => false,
		visible: () => visible,
		serviceWorker: async () => true,
		...over
	});
	return o;
}

beforeEach(() => {
	vi.useFakeTimers();
	vi.spyOn(console, 'warn').mockImplementation(() => {});
	steps = [];
	client = new FakeClient(steps);
	visible = true;
	bags = { reconcile: vi.fn(async () => {}) };
});
afterEach(() => {
	vi.useRealTimers();
	watchRecipeChanges(null);
	resetAppBootForTest();
});

describe('opening the history', () => {
	it('writes the waiting change, then the waiting shots, then loads the rows', async () => {
		client.set('ok');
		const o = opening();
		expect(await o.try()).toBe(true);
		expect(steps).toEqual(['change', 'shots', 'rows']);
		expect(o.phase).toBe('open');
		await vi.advanceTimersByTimeAsync(600_000);
		expect(steps, 'not opened again').toHaveLength(3);
	});

	it('is one operation: a tap and the timer join the try that runs', async () => {
		const boot = vi.fn(async () => stage2());
		const o = opening({ boot });
		const first = o.try();
		o.resume();
		expect(o.try()).toBe(first);
		await vi.advanceTimersByTimeAsync(10);
		client.set('ok');
		expect(await first).toBe(true);
		expect(boot).toHaveBeenCalledOnce();
	});

	it('tries a held file again after 15 s, 30 s, then every minute, with the same Worker', async () => {
		client.set('unavailable', 'owner:held');
		const o = opening();
		const run = o.try();
		await vi.advanceTimersByTimeAsync(OPEN_TRY_MS);
		expect(await run).toBe(false);
		expect(o.phase).toBe('closed');
		// Each later try fails at once: the Worker answers.
		client.acquire.mockImplementation(() => setTimeout(() => client.set('unavailable', 'owner:held'), 0));
		for (const [i, wait] of [...RETRY_MS, RETRY_MS[2]].entries()) {
			await vi.advanceTimersByTimeAsync(wait - 500);
			expect(client.acquire).toHaveBeenCalledTimes(i);
			await vi.advanceTimersByTimeAsync(501);
			expect(client.acquire).toHaveBeenCalledTimes(i + 1);
		}
		client.acquire.mockImplementation(() => setTimeout(() => client.set('ok'), 0));
		await vi.advanceTimersByTimeAsync(RETRY_MS[2] + 10);
		expect(o.phase).toBe('open');
	});

	it('leaves the shots alone while the waiting change can’t be written, and counts as open only after both', async () => {
		client.set('ok');
		const agree = vi.fn(async (): Promise<void> => { throw new Error('Another local writer is active'); });
		const o = opening({ agree });
		expect(await o.try()).toBe(false);
		expect(steps).toEqual([]);
		agree.mockImplementation(async () => { steps.push('change'); });
		client.left = ['shot:example'];
		await vi.advanceTimersByTimeAsync(RETRY_MS[0]);
		expect(o.phase, 'a shot is left').toBe('closed');
		expect(steps).not.toContain('rows');
		client.left = [];
		await vi.advanceTimersByTimeAsync(RETRY_MS[1]);
		expect(o.phase).toBe('open');
	});

	it.each([['lost', 'lost'], ['too_new', 'newer']] as const)('a history that is %s is not tried by itself', async (health, phase) => {
		client.set(health);
		const o = opening();
		expect(await o.try()).toBe(false);
		await vi.advanceTimersByTimeAsync(600_000);
		expect(o.phase).toBe(phase);
		expect(client.acquire).not.toHaveBeenCalled();
	});

	it.each([[null], [['shot:example']]])('isn’t open while shots still wait: a drain that answers %j', async (left) => {
		client.set('ok');
		if (left) client.left = left;
		else client.drain.mockResolvedValue(null as never);
		const o = opening();
		expect(await o.try()).toBe(false);
		expect(o.phase).toBe('closed');
		expect(steps).not.toContain('rows');
	});

	it('looks for the file again where which one it is wasn’t known', async () => {
		client.set('ok');
		const boot = vi.fn(async (again: boolean) => again ? stage2() : ({ client: null, choice: { stage: 2, reason: 'done', unavailable: 'scan:timeout' } }) as unknown as HistoryBoot);
		const o = opening({ boot });
		expect(await o.try()).toBe(false);
		o.startWithout();
		await vi.advanceTimersByTimeAsync(RETRY_MS[0]);
		expect(boot.mock.calls).toEqual([[false], [true]]);
		expect(o.phase).toBe('open');
	});

	it('a page in the background waits to be in front', async () => {
		client.set('unavailable', 'owner:held');
		const o = opening();
		void o.try();
		await vi.advanceTimersByTimeAsync(OPEN_TRY_MS);
		visible = false;
		await vi.advanceTimersByTimeAsync(600_000);
		expect(client.acquire).not.toHaveBeenCalled();
		visible = true;
		o.resume();
		await vi.advanceTimersByTimeAsync(0);
		expect(client.acquire).toHaveBeenCalledOnce();
	});

	it('the app that started meanwhile has the bags the opening agrees on', async () => {
		let written!: () => void;
		const pageBags = vi.fn(() => bags as unknown as HistoryBags);
		const agree = vi.fn((_: HistoryDbClient, _bags: HistoryBags) => new Promise<void>((r) => { written = r; }));
		const o = opening({ agree, pageBags });
		client.set('ok');
		const run = o.try();
		await vi.advanceTimersByTimeAsync(0);
		o.startWithout();
		written();
		expect(await run).toBe(true);
		expect(pageBags).toHaveBeenCalledOnce();
		expect(agree.mock.calls[0][1]).toBe(bags);
	});

	it('leaves the waiting change to the recipe app where one runs: its lock is held for good', async () => {
		client.set('ok');
		const o = opening();
		await o.try();
		o.startWithRecipes();
		steps.length = 0;
		o.closed();
		expect(o.phase).toBe('closed');
		await vi.advanceTimersByTimeAsync(RETRY_MS[0]);
		expect(steps).toEqual(['shots', 'rows']);
		expect(o.phase).toBe('open');
	});

	it('a waiting change is said while the page has no recipe app', async () => {
		let waits = true;
		const o = opening({ changeWaits: async () => waits, agree: async () => { waits = false; } });
		o.startWithout();
		await vi.advanceTimersByTimeAsync(0);
		expect(recipeChangesWaiting()).toBe(true);
		client.set('ok');
		await o.try();
		expect(recipeChangesWaiting()).toBe(false);
	});

	it.each([
		['the first start had no service worker', 'waiting:noServiceWorker', true],
		['the older store was only being made', 'skipped:p3NotReady', true],
		['the move failed before', 'failed:quota', false],
		['another window is open', 'waiting:windows', false]
	])('on the older store, says when the next start moves: %s', async (_, reason, moves) => {
		let runs!: (on: boolean) => void;
		let stored!: (health: 'ok') => void;
		const o = opening({
			boot: async () => ({ client: {}, choice: { stage: 1, reason } }) as unknown as HistoryBoot,
			rows: () => new Promise((r) => { stored = r; }),
			serviceWorker: () => new Promise((r) => { runs = r; })
		});
		expect(await o.try()).toBe(false);
		expect(o.phase).toBe('notMoved');
		expect(o.recipesReady).toBe(false);
		if (moves) {
			stored('ok');
			await vi.advanceTimersByTimeAsync(0);
			expect(o.recipesReady, 'not before the service worker runs').toBe(false);
			runs(true);
		}
		expect(await o.nextStartMoves()).toBe(moves);
		expect(o.recipesReady).toBe(moves);
	});

	it('a lost history the person recovered is open, or tried again until it is', async () => {
		client.set('lost');
		const o = opening();
		await o.try();
		expect(o.phase).toBe('lost');
		o.recovered('unavailable');
		expect(o.phase).toBe('closed');
		client.set('ok');
		await vi.advanceTimersByTimeAsync(RETRY_MS[0]);
		expect(o.recipesReady).toBe(true);
		o.recovered('ok');
		expect(o.phase).toBe('open');
	});

	it('says why recipes are off, only in a page that started without them', () => {
		const at = (phase: HistoryOpening['phase'], recipesReady = false) => recipesOffLine({ phase, recipesReady });
		expect(at('closed')).toBeNull();
		appBoot.kind = 'facade';
		expect(at('closed')).toBe('Recipes can’t run until your shot history opens.');
		expect(at('lost')).toBe('Recipes can’t run until your shot history opens.');
		expect(at('notMoved')).toContain('is upgraded');
		expect(at('cantRun')).toContain('this browser');
		expect(at('open', true)).toContain('Reload Crema');
		expect(at('notMoved', true)).toContain('Reload Crema');
		appBoot.held = true;
		expect(at('closed')).toBeNull();
	});
});
