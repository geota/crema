import { expect, it, vi } from 'vitest';
import { GraphBehind, type BehindShot, type BehindShots } from '#lib/core/crema-core.js';
import { initTestWasm } from '#lib/testing/test-init.js';
import { realSamples } from '#lib/testing/real-shots.js';
import { BehindFeed } from './behind.svelte';

const shot = (id: string, points: BehindShot['points'] = []) => ({ id, completedAt: 1, durationMs: 30_000, points }) as unknown as BehindShot;

function setup() {
	const at = { pair: '{"profileId":"p1"}' as string | null, busy: false, live: true, shots: { marked: shot('a'), last: shot('a') } as BehindShots };
	const core = { nextShotPair: vi.fn(() => at.pair), setShotsBehind: vi.fn(), graphBehind: vi.fn(() => shot('a')) };
	const store = { shotsBehind: vi.fn(async () => structuredClone(at.shots)), loadShot: vi.fn(async () => ({ record: { samples: realSamples(20, 1) } }) as never) };
	const feed = new BehindFeed({ core, busy: () => at.busy, store: () => store, liveSent: async () => at.live });
	return { at, core, store, feed };
}

it('reads a shot’s curve once, and gives the core both shots for the pair it asked about', async () => {
	await initTestWasm();
	const { core, store, feed } = setup();
	await feed.refresh();
	await feed.refresh();
	expect(store.loadShot).toHaveBeenCalledTimes(1);
	expect(core.setShotsBehind).toHaveBeenCalledTimes(2);
	const [pair, shots] = core.setShotsBehind.mock.calls[1];
	expect(pair).toBe('{"profileId":"p1"}');
	expect(shots.last.points.length).toBeGreaterThan(5);
	expect(shots.marked.points).toEqual(shots.last.points);
});

it('asks again only for another pair, and never while a shot runs', async () => {
	const { at, store, feed } = setup();
	at.shots = {};
	feed.check();
	feed.check();
	await feed.refresh();
	const reads = store.shotsBehind.mock.calls.length;
	feed.check();
	at.busy = true;
	at.pair = '{"profileId":"p2"}';
	feed.check();
	await feed.refresh();
	expect(store.shotsBehind).toHaveBeenCalledTimes(reads);
	at.busy = false;
	feed.check();
	await feed.refresh();
	expect(store.shotsBehind).toHaveBeenLastCalledWith({ profileId: 'p2' });
	at.pair = null;
	feed.check();
	const before = store.shotsBehind.mock.calls.length;
	await feed.refresh();
	expect(store.shotsBehind).toHaveBeenCalledTimes(before);
});

it('draws nothing when it can’t be read, and nothing at all for Nothing', async () => {
	const { at, core, store, feed } = setup();
	const warn = vi.spyOn(console, 'warn').mockImplementation(() => {});
	store.shotsBehind.mockRejectedValueOnce(new Error('closed'));
	await feed.refresh();
	expect(warn).toHaveBeenCalledTimes(1);
	at.live = false;
	await feed.refresh();
	expect(core.setShotsBehind).not.toHaveBeenCalled();
	expect(feed.drawn(GraphBehind.Off, true)).toBeNull();
	expect(core.graphBehind).not.toHaveBeenCalled();
	core.graphBehind.mockImplementation(() => {
		throw new Error('reset');
	});
	expect(feed.drawn(GraphBehind.Last, true)).toBeNull();
});
