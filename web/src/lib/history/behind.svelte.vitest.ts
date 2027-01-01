import { expect, it, vi } from 'vitest';
import { GraphBehind, type BehindShot, type BehindShots } from '#lib/core/crema-core.js';
import type { ChangeSet } from '#lib/history-db/protocol.js';
import { initTestWasm } from '#lib/testing/test-init.js';
import { realSamples } from '#lib/testing/real-shots.js';
import { BehindFeed } from './behind.svelte';

const shot = (id: string, points: BehindShot['points'] = []) => ({ id, completedAt: 1, durationMs: 30_000, points }) as unknown as BehindShot;

function setup() {
	const at = { pair: '{"profileId":"p1"}' as string | null, busy: false, live: true, shots: { marked: shot('a'), last: shot('a') } as BehindShots };
	const core = { nextShotPair: vi.fn(() => at.pair), setShotsBehind: vi.fn(), shotsBehindChanged: vi.fn((_c: ChangeSet | null) => true), graphBehind: vi.fn(() => shot('a')) };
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

it('lets the core drop what a change made wrong at once, and drops an answer asked for before it', async () => {
	const { at, core, store, feed } = setup();
	const answers: ((s: BehindShots) => void)[] = [];
	store.shotsBehind.mockImplementation(() => new Promise((r) => answers.push(r)));
	const points = [{ tMs: 0, pressure: 1, flow: 1 }] as BehindShot['points'];
	const done = feed.refresh();
	await vi.waitFor(() => expect(answers).toHaveLength(1));
	const mark = { seq: 2, upserted: ['b'], deleted: [], kinds: { marks: true, facet: true } };
	feed.changed(mark);
	expect(core.shotsBehindChanged).toHaveBeenCalledWith(mark);
	answers[0]({ marked: shot('a', points) });
	await vi.waitFor(() => expect(answers).toHaveLength(2));
	expect(core.setShotsBehind).not.toHaveBeenCalled();
	answers[1]({ marked: shot('b', points) });
	await done;
	expect(core.setShotsBehind.mock.calls.map((c) => c[1].marked.id)).toEqual(['b']);

	// While a shot runs the core still hears of it; a read a shot or a replay overtook says nothing.
	const late = feed.refresh();
	await vi.waitFor(() => expect(answers).toHaveLength(3));
	at.busy = true;
	feed.changed(null);
	expect(core.shotsBehindChanged).toHaveBeenLastCalledWith(null);
	answers[2]({ marked: shot('b', points) });
	await late;
	expect(core.setShotsBehind).toHaveBeenCalledTimes(1);
});
