/**
 * #310 W5: the history store on stage 2, after a real flip (SPEC §11 stage 2,
 * M9, S13, rule 3), over the real store in Node and `crema-history` in the
 * fake IndexedDB:
 *
 * - writes go only to `history.db` and `details`; `crema-history`'s `rows`
 *   and `meta` stay byte for byte through a simulated week;
 * - a delete keeps the details of a row an export walk holds;
 * - an older build's writes after the flip come in as late rows by the id
 *   rule, at the next stage-2 open (steps 8 and 9);
 * - P3's journal imports once; a shot captured while the flip runs lands in
 *   `history.db` in the same boot (M9);
 * - a stage-1 build after the flip never touches `crema-db`.
 */
import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { initTestWasm } from '#lib/testing/test-init.js';
import { FakeLocks } from '#lib/testing/fake-locks.js';
import { RESTORE_LOCK } from '#lib/restore/tab-safety.js';
import { realSamples, realShot } from '#lib/testing/real-shots.js';
import { summarize } from '#lib/history/summary.js';
import { freshStorage, writeOldCopy } from '#lib/history/idb-test-kit.js';
import { HistoryDb, META, ROWS, shotOfRow, type RowRecord } from '#lib/history/history-db.js';
import { HistoryStore, type HistoryStoreOptions, type Stage2, type Waiting } from '#lib/history/store.svelte.js';
import { HistoryDbTooNew, SqliteRows, STAGE_UNKNOWN, unavailableClient } from '#lib/history/sqlite-rows.js';
import { PENDING_KEY_PREFIX } from './names.js';
import { PENDING_KEY, addPending } from '#lib/history/pending.js';
import type { StoredShot } from '#lib/history/model.js';
import type { Bean } from '#lib/bean/model.js';
import { idbDetails } from '#lib/history-source/details.js';
import { historyWasmBuilt } from '#lib/history-source/sqlite-kit.js';
import { FakeRecords, openTab, STAGE1, type Env, type Tab } from './test-kit.js';
import { findHistory } from './authority.js';
import { flipDisk, flipEnv, stageDeps, type FlipDisk } from './flip-kit.js';
import { seedP3, p3Db, indexReady } from './w2-kit.js';
import { chooseStage, type StageChoice } from './stage.js';
import { canonical } from './flip.js';
import type { HistoryBags } from './protocol.js';
import { dbFileName, parseDoneRecord } from './marker.js';
import { MARKER_KEY } from './names.js';
import { HistoryOpening, type OpeningDeps } from '#lib/history/opening.svelte.js';
import type { HistoryBags as OpeningBags } from '#lib/history/history-bags.js';
import type { HistoryBoot } from './start.js';
import { RECIPE_CAPTURE_LOCK, type CaptureItem } from './recipe-capture.js';

const realIdb = (globalThis as { indexedDB?: unknown }).indexedDB;
beforeAll(async () => {
	await initTestWasm();
});
afterAll(() => {
	(globalThis as { indexedDB?: unknown }).indexedDB = realIdb;
});

let disk: FlipDisk;
let done: FakeRecords;
let env: Env;
let lastPage: string | null = null;
const tabs: Tab[] = [];
const openers: HistoryOpening[] = [];

beforeEach(() => {
	freshStorage();
	lastPage = null;
	disk = flipDisk();
	done = new FakeRecords();
	env = flipEnv(disk, done);
});
afterEach(async () => {
	for (const o of openers.splice(0)) o.stop();
	for (const t of tabs.splice(0)) {
		await t.client.stop().catch(() => {});
		t.close();
	}
});

const shots = (n: number, from = 0) => Array.from({ length: n }, (_, i) => realShot(from + i, realSamples(4, (from + i) % 60)));

/** A fresh page boot (the page before it reloaded). */
function boot(): Promise<StageChoice> {
	if (lastPage) env.kill(lastPage);
	const deps = stageDeps(env, done);
	lastPage = deps.page;
	return chooseStage(deps);
}

function tabOn(choice: Pick<StageChoice, 'stage' | 'expect' | 'target'>): Tab {
	const t = openTab(env, { stage: choice.stage, expect: choice.expect, target: choice.target });
	tabs.push(t);
	return t;
}

/** Stage 2's journal storage: the env's, as the client sees it. */
const journalStorage = () => ({
	get length() {
		return env.storage.length;
	},
	key: (i: number) => env.storage.key(i),
	getItem: (k: string) => env.storage.getItem(k),
	setItem: (k: string, v: string) => env.storage.setItem(k, v),
	removeItem: (k: string) => env.storage.removeItem(k)
});

const curves = () => idbDetails(new HistoryDb({ expectExisting: () => true }), { bump: false });
/** Where shots wait: stage 2's own places, from before the stage is known. */
const waitingPlaces = (): Waiting => ({ storage: journalStorage(), details: curves() });
const entryOf = (id: string) => env.storage.getItem(PENDING_KEY_PREFIX + id);

function stage2Of(t: Tab): Stage2 {
	return { client: t.client, details: idbDetails(new HistoryDb({ expectExisting: () => true }), { bump: false }), storage: journalStorage() };
}

/** A store on stage 2 over `t`'s client. */
async function storeOn(t: Tab, gate?: Promise<void>): Promise<HistoryStore> {
	const s = new HistoryStore({
		waiting: waitingPlaces(),
		stage2: async () => {
			await gate;
			return stage2Of(t);
		}
	});
	return s;
}

/** `crema-history`'s `rows` and `meta`, as text: the old copy's bytes. */
async function oldCopyBytes(): Promise<string> {
	const db = await new Promise<IDBDatabase>((resolve, reject) => {
		const r = indexedDB.open('crema-history');
		r.onsuccess = () => resolve(r.result);
		r.onerror = () => reject(r.error);
	});
	const all = async (name: string) =>
		new Promise<unknown>((resolve, reject) => {
			const tx = db.transaction(name, 'readonly');
			const st = tx.objectStore(name);
			const keys = st.getAllKeys();
			const vals = st.getAll();
			tx.oncomplete = () => resolve({ keys: keys.result, vals: vals.result });
			tx.onerror = () => reject(tx.error);
		});
	const out = canonical({ rows: await all(ROWS), meta: await all(META) });
	db.close();
	return out;
}

/** Every row of `history.db`, through `t`. */
async function dbRows(t: Tab): Promise<Map<string, RowRecord>> {
	const rows = new SqliteRows(t.client, idbDetails(new HistoryDb({ expectExisting: () => true }), { bump: false }));
	return new Map((await rows.allRows()).map((r) => [r.id, r]));
}

async function detailsOf(ids: string[]) {
	const db = p3Db();
	try {
		return await db.detailsOf(ids);
	} finally {
		db.close();
	}
}

/** Flipped, with a stage-2 tab whose owner answers. */
async function flipped(n: number, seed: StoredShot[] = shots(n)): Promise<{ choice: StageChoice; t: Tab }> {
	await seedP3(seed);
	const choice = await boot();
	expect(choice.stage).toBe(2);
	const t = tabOn(choice);
	await indexReady(t.client);
	return { choice, t };
}

/** As an older build writes `crema-history` after the flip. */
async function olderBuild(f: (db: HistoryDb) => Promise<unknown>): Promise<void> {
	const db = p3Db();
	try {
		await f(db);
	} finally {
		db.close();
	}
}

/** A reboot: the stage-2 tab closes, a fresh boot, a new tab whose owner runs the late rows. */
async function reboot(old: Tab): Promise<Tab> {
	await old.client.stop().catch(() => {});
	old.close();
	tabs.splice(tabs.indexOf(old), 1);
	const choice = await boot();
	expect(choice.stage).toBe(2);
	const t = tabOn(choice);
	await indexReady(t.client);
	return t;
}

describe.runIf(historyWasmBuilt)('the shot to match', () => {
	const own = (n: number, extra: Partial<StoredShot> = {}): StoredShot => ({ ...shots(1, n)[0], profileId: 'p1', ...extra });
	const bag = (id: string, name: string) => ({ beanId: id, name, roasterName: null, roastedOn: null, tags: [] }) as unknown as StoredShot['bean'];
	const live = (...names: [string, string][]) => ({ beans: names.map(([beanId, name]) => ({ beanId, name, roaster: null, tags: [] })), methods: [] });

	async function marked(seed: StoredShot[] = [own(1)], opts: HistoryStoreOptions = {}) {
		const { t } = await flipped(1, seed);
		const store = new HistoryStore({ waiting: waitingPlaces(), stage2: async () => stage2Of(t), ...opts });
		await store.whenReady();
		for (const s of seed) await store.markToMatch(s.id, true);
		const inStore = () => t.client.read<string[]>('matchMarks');
		const row = async (id: string) => (await dbRows(t)).get(id) as unknown as StoredShot;
		return { t, store, inStore, row };
	}

	it('stays pinned and marked through an edit from a copy of before', async () => {
		const mine = own(1);
		const { t, store, inStore, row } = await marked([mine]);
		await vi.waitFor(() => expect([...store.matchMarks]).toEqual([mine.id]));
		expect(store.get(mine.id)?.pinned).toBe(true);
		const old = JSON.stringify({ ...(await row(mine.id)), pinned: undefined, nextPlan: 'finer' });
		expect(await t.client.write({ kind: 'upsert', rows: [{ rowJson: old }] })).toMatchObject({ outcome: 'done' });
		await vi.waitFor(() => expect(store.get(mine.id)).toMatchObject({ pinned: true, nextPlan: 'finer' }));
		expect(await inStore()).toEqual([mine.id]);
		const pair = { profileId: 'p1', beanId: mine.bean?.beanId ?? undefined, beanName: mine.bean?.name, roasterName: mine.bean?.roasterName ?? undefined };
		expect(await t.client.read('shotsBehind', pair)).toMatchObject({ marked: { id: mine.id }, last: { id: mine.id } });

		await store.markToMatch(mine.id, false);
		await vi.waitFor(() => expect(store.matchMarks.size).toBe(0));
		expect((await row(mine.id)).pinned).toBe(true);
	});

	it.each([-1, 0, 1, 3, 20])('is unpinned for good, a note saved %i ms after too', async (ms) => {
		const mine = own(1);
		const { store, inStore, row } = await marked([mine]);
		const done = store.setPinned(mine.id, false);
		expect(store.get(mine.id)?.pinned).toBeUndefined();
		if (ms >= 0) await new Promise((r) => setTimeout(r, ms));
		store.setNotes(mine.id, 'Example note');
		expect(await done).toBe(true);
		await store.flushed();
		expect(await inStore()).toEqual([]);
		expect(await row(mine.id)).toMatchObject({ metadata: { notes: 'Example note' } });
		expect(await row(mine.id)).not.toHaveProperty('pinned');
		await new Promise((r) => setTimeout(r, 30));
		expect(store.get(mine.id)?.pinned).toBeUndefined();
		expect(store.matchMarks.size).toBe(0);
	});

	it('pinned again at once stays pinned', async () => {
		const mine = own(1);
		const { store, row } = await marked([mine]);
		store.setNotes(mine.id, 'Example note');
		const off = store.setPinned(mine.id, false);
		void store.setPinned(mine.id, true);
		await off;
		await store.flushed();
		expect((await row(mine.id)).pinned).toBe(true);
		expect(store.get(mine.id)?.pinned).toBe(true);
	});

	it('changes for nobody while a restore runs in any tab', async () => {
		const mine = own(1);
		const locks = new FakeLocks();
		const { store, inStore, row } = await marked([mine], { locks });
		let release!: () => void;
		const restore = locks.request(RESTORE_LOCK, { mode: 'exclusive' }, () => new Promise<void>((r) => (release = r)));
		expect(await store.setPinned(mine.id, false)).toBe(false);
		await expect(store.markToMatch(mine.id, false)).rejects.toThrow();
		await store.flushed();
		expect(store.get(mine.id)?.pinned).toBe(true);
		expect(await inStore()).toEqual([mine.id]);
		expect((await row(mine.id)).pinned).toBe(true);
		release();
		await restore;
		expect(await store.setPinned(mine.id, false)).toBe(true);
		expect(await inStore()).toEqual([]);
	});

	it('an unpin saves no row, and one that fails shows the row as it is stored then', async () => {
		const mine = own(1, { pinned: true });
		const locks = new FakeLocks();
		const { t } = await flipped(1, [mine]);
		const store = new HistoryStore({ waiting: waitingPlaces(), stage2: async () => stage2Of(t), locks });
		await store.whenReady();
		const write = vi.spyOn(t.client, 'write');
		const kinds = () => write.mock.calls.map(([w]) => w.kind);
		let release!: () => void;
		const restore = locks.request(RESTORE_LOCK, { mode: 'exclusive' }, () => new Promise<void>((r) => (release = r)));
		const off = store.setPinned(mine.id, false);
		expect(store.get(mine.id)?.pinned).toBeUndefined();
		expect(await off).toBe(false);
		await store.flushed();
		expect(store.get(mine.id)?.pinned).toBe(true);
		expect(kinds()).toEqual([]);
		release();
		await restore;
		expect(await store.setPinned(mine.id, false)).toBe(true);
		await store.flushed();
		expect(kinds()).not.toContain('upsert');
		expect(kinds()).toHaveLength(1);
		expect((await dbRows(t)).get(mine.id)).not.toHaveProperty('pinned');

		// A note waiting as an unpin fails still lands, and the pin with it.
		store.setPinned(mine.id, true);
		await store.flushed();
		const again = locks.request(RESTORE_LOCK, { mode: 'exclusive' }, () => new Promise<void>((r) => (release = r)));
		store.setNotes(mine.id, 'Example note');
		expect(await store.setPinned(mine.id, false)).toBe(false);
		await store.flushed();
		expect((await dbRows(t)).get(mine.id)).toMatchObject({ pinned: true, metadata: { notes: 'Example note' } });
		release();
		await again;
	});

	it('goes by the bag as it is named now, and of two coffees made one the newest', async () => {
		const a = own(1, { bean: bag('bag-a', 'Example') });
		const b = own(2, { bean: bag('bag-b', 'Other') });
		const { t, store } = await marked([a, b]);
		const behind = (name: string) => t.client.read('shotsBehind', { profileId: 'p1', beanId: 'bag-new', beanName: name });
		expect(await store.setLive(live(['bag-a', 'Renamed'], ['bag-b', 'Other']))).toBe(true);
		expect(await behind('Renamed')).toMatchObject({ marked: { id: a.id } });
		expect(await behind('Example')).toEqual({});

		const seq = await t.client.read('writeSeq');
		await store.setLive(live(['bag-a', 'Renamed'], ['bag-b', 'Other']));
		expect(await t.client.read('writeSeq'), 'sent once').toBe(seq);
		const newest = a.completedAt > b.completedAt ? a.id : b.id;
		await vi.waitFor(() => expect(store.matchMarks.size).toBe(2));
		expect(await store.setLive(live(['bag-a', 'Other'], ['bag-b', 'Other']))).toBe(true);
		await vi.waitFor(() => expect([...store.matchMarks]).toEqual([newest]));
	});

	it('the live bags on their way are no shot that waits, and ones that fail hold no save', async () => {
		const mine = own(1);
		const { t, store, row } = await marked([mine]);
		const sent = store.setLive(live(['bag-a', 'Example']));
		expect(t.client.writing).toBe(false);
		expect(store.takesWaiting).toBe(false);
		expect(await sent).toBe(true);

		const bad = store.setLive({ beans: 5 } as never);
		store.setNotes(mine.id, 'Example note');
		const from = Date.now();
		expect(await bad).toBe(false);
		await store.flushed();
		expect((await row(mine.id)).metadata.notes).toBe('Example note');
		expect(Date.now() - from).toBeLessThan(5000);
	}, 60_000);
});

describe.runIf(historyWasmBuilt)('the store on stage 2', () => {
	it('loads history.db, writes only history.db and details, and leaves the old copy byte for byte through a week', async () => {
		const { t } = await flipped(30);
		const before = await oldCopyBytes();
		const store = await storeOn(t);
		await store.ready;
		expect(store.health).toBe('ok');
		const ids = [...(await dbRows(t)).keys()];
		for (const id of ids) expect(store.get(id)).toBeDefined();
		// A simulated week: captures, edits, stars, pins, deletes.
		const captured: string[] = [];
		const deleted: string[] = [];
		for (let day = 0; day < 7; day++) {
			const shot = { ...realShot(500 + day, realSamples(40, day)), id: `week-${day}` };
			const got = store.recordCaptured(shot as unknown as Record<string, unknown>);
			expect(got).not.toBeNull();
			captured.push(shot.id);
			store.setNotes(ids[day], `day ${day}`);
			store.setRating(ids[day + 7], (day % 5) + 1);
			store.setPinned(ids[day + 14], day % 2 === 0);
			store.purgeTombstone(ids[day + 21]);
			deleted.push(ids[day + 21]);
			await store.flushed();
		}
		const rows = await dbRows(t);
		for (const id of captured) expect(rows.has(id), id).toBe(true);
		for (const id of deleted) expect(rows.has(id), id).toBe(false);
		for (let day = 0; day < 7; day++) expect(rows.get(ids[day])?.metadata.notes).toBe(`day ${day}`);
		// Curves in details, the deleted ones' gone.
		const d = await detailsOf([...captured, ...deleted]);
		for (const id of captured) expect(d.get(id)?.samples.length, id).toBe(40);
		for (const id of deleted) expect(d.has(id), id).toBe(false);
		// The old copy: not a byte.
		expect(await oldCopyBytes()).toBe(before);
		// A reboot: the same rows, and still the same old copy.
		const t2 = await reboot(t);
		const after = await dbRows(t2);
		expect([...after.keys()].sort()).toEqual([...rows.keys()].sort());
		expect(await oldCopyBytes()).toBe(before);
	});

	it('a delete while an export walk holds the row keeps its details until the release (S6)', async () => {
		const { t } = await flipped(6);
		const store = await storeOn(t);
		await store.ready;
		const id = [...(await dbRows(t)).keys()][0];
		const walk = await t.client.once<{ token: string }>('exportBegin');
		store.purgeTombstone(id);
		await store.flushed();
		expect(store.get(id)).toBeUndefined();
		expect((await detailsOf([id])).has(id)).toBe(true);
		await t.client.once('exportEnd', walk.token);
	});

	it('P3’s journal is read once as late rows, and never written (S13)', async () => {
		const { t } = await flipped(4);
		const p1 = { ...realShot(900), id: 'p3-journal-1' };
		const entry = [{ ...p1, record: { duration: p1.record.duration, samples: [] } }];
		localStorage.setItem(PENDING_KEY, JSON.stringify(entry));
		const text = localStorage.getItem(PENDING_KEY);
		const store = await storeOn(t);
		await store.ready;
		expect(store.get('p3-journal-1')).toBeDefined();
		expect((await dbRows(t)).has('p3-journal-1')).toBe(true);
		expect(localStorage.getItem(PENDING_KEY)).toBe(text);
		// Deleted here: the entry, still in P3's key, never brings it back.
		store.purgeTombstone('p3-journal-1');
		await store.flushed();
		const again = await storeOn(t);
		await again.ready;
		expect(again.get('p3-journal-1')).toBeUndefined();
		expect((await dbRows(t)).has('p3-journal-1')).toBe(false);
	});

	it('a shot captured while the flip runs lands in history.db, with its curve, in the same boot (M9)', async () => {
		await seedP3(shots(8));
		let open: () => void = () => {};
		const gate = new Promise<void>((r) => (open = r));
		let t: Tab | null = null;
		const store = new HistoryStore({
			waiting: waitingPlaces(),
			stage2: async () => {
				await gate;
				return t ? stage2Of(t) : null;
			}
		});
		// Captured before the stage is known: stage 2's journal holds its row at once.
		const shot = { ...realShot(77, realSamples(30, 3)), id: 'mid-flip' };
		expect(store.recordCaptured(shot as unknown as Record<string, unknown>)).not.toBeNull();
		expect(entryOf('mid-flip')).toContain('mid-flip');
		expect(localStorage.getItem(PENDING_KEY)).toBeNull();
		const choice = await boot();
		expect(choice.stage).toBe(2);
		t = tabOn(choice);
		await indexReady(t.client);
		open();
		await store.ready;
		await store.flushed();
		expect((await dbRows(t)).has('mid-flip')).toBe(true);
		expect((await detailsOf(['mid-flip'])).get('mid-flip')?.samples.length).toBe(30);
	});

	it('the pre-P3 late-row step goes on in history.db: its record there, the P3 store untouched (S13)', async () => {
		const seed = shots(6);
		const { t } = await flipped(6, seed);
		const before = await oldCopyBytes();
		// A pre-P3 build's tab wrote the old blob after the flip.
		await writeOldCopy([...seed, { ...realShot(700, realSamples(12, 4)), id: 'v2-late' }]);
		const store = await storeOn(t);
		await store.ready;
		await store.flushed();
		expect((await dbRows(t)).has('v2-late')).toBe(true);
		expect((await detailsOf(['v2-late'])).get('v2-late')?.samples.length).toBe(12);
		const record = JSON.parse(String(await t.client.read('metaValue', 'p3_migration')));
		expect(record.sourceIds).toContain('v2-late');
		expect(await oldCopyBytes()).toBe(before);
	});

	it('a shot captured while the flip runs, then the tab killed: the next boot holds it (M9)', async () => {
		await seedP3(shots(5));
		const never = new HistoryStore({ waiting: waitingPlaces(), stage2: () => new Promise<Stage2 | null>(() => {}) });
		const shot = { ...realShot(78, realSamples(10, 1)), id: 'killed-mid-flip' };
		expect(never.recordCaptured(shot as unknown as Record<string, unknown>)).not.toBeNull();
		expect(never.hasUnsaved).toBe(true);
		await expect.poll(() => never.hasUnsaved).toBe(false);
		// The tab dies with the flip half-way; the next boot flips and opens.
		const choice = await boot();
		const t = tabOn(choice);
		await indexReady(t.client);
		const store = await storeOn(t);
		await store.ready;
		expect(store.get('killed-mid-flip')).toBeDefined();
		expect((await dbRows(t)).has('killed-mid-flip')).toBe(true);
		// Its curve was kept too, before the tab went (#1343).
		expect((await detailsOf(['killed-mid-flip'])).get('killed-mid-flip')?.samples.length).toBe(10);
	});

	// ── Shots that wait keep everything (#1343) ────────────────────────────

	const bag = { beanId: 'bean:example', name: 'Example bag', tags: [] };
	const took = { kind: 'new' as const, doseG: 18 };
	const pull = (id: string, n = 9) => ({ ...realShot(920, realSamples(n, 1)), id, bean: bag }) as unknown as Record<string, unknown>;
	const held = async (t: Tab) => (await t.client.read<HistoryBags | null>('bags'))?.bags[0].weight.remaining;
	const agree = (t: Tab) => t.client.once('reconcileBags', { id: null, bags: [{ beanId: 'bean:example', weight: { remaining: 60, bagSize: 60 } }], waiting: [] });
	/** A page whose history can't be used. */
	const shutOut = async (details = curves()) => {
		const store = new HistoryStore({
			waiting: { storage: journalStorage(), details },
			stage2: async () => ({ client: unavailableClient('scan:ownerLock'), details, storage: journalStorage() })
		});
		await expect.poll(() => store.health).toBe('unavailable');
		return store;
	};

	it('a shot and an aborted one’s coffee from before the stage is known survive the page, and take from the bag once', async () => {
		const { t } = await flipped(3);
		await agree(t);
		const never = new HistoryStore({ waiting: waitingPlaces(), stage2: () => new Promise<Stage2 | null>(() => {}) });
		never.recordCaptured(pull('early'), took);
		never.addDebit({ shotId: 'early-aborted', beanId: 'bean:example', doseG: 10 });
		expect(entryOf('early-aborted')).toContain('bean:example');
		await expect.poll(() => never.hasUnsaved).toBe(false);
		const t2 = await reboot(t);
		await agree(t2);
		await expect.poll(() => held(t2)).toBe(32);
		const store = await storeOn(t2);
		await store.ready;
		expect((await dbRows(t2)).get('early')).toMatchObject({ bagDebit: 18 });
		expect((await detailsOf(['early'])).get('early')?.samples.length).toBe(9);
		await expect.poll(() => [entryOf('early'), entryOf('early-aborted')]).toEqual([null, null]);
	});

	it('a waiting shot is unsaved until its row and its curve are both kept', async () => {
		await seedP3(shots(2));
		const real = curves();
		let full = true;
		const store = await shutOut({ ...real, put: async (d, how) => { if (full) throw new DOMException('full', 'QuotaExceededError'); return real.put(d, how); } });
		store.recordCaptured(pull('waits'), took);
		expect(entryOf('waits')).not.toBeNull();
		await new Promise((r) => setTimeout(r, 50));
		expect(store.unsavedShots).toEqual(['waits']);
		expect(store.hasUnsaved).toBe(true);
		// Room again: the next save takes its curve too.
		full = false;
		store.setNotes('waits', 'Example note');
		await expect.poll(() => store.unsavedShots).toEqual([]);
		expect((await detailsOf(['waits'])).get('waits')?.samples.length).toBe(9);
		expect(entryOf('waits')).toContain('Example note');
	});

	it('a waiting shot whose row storage refuses stays unsaved', async () => {
		await seedP3(shots(2));
		const store = await shutOut();
		const set = env.storage.setItem.bind(env.storage);
		env.storage.setItem = () => { throw new DOMException('full', 'QuotaExceededError'); };
		store.recordCaptured(pull('no-room'), took);
		await new Promise((r) => setTimeout(r, 50));
		expect(store.unsavedShots).toEqual(['no-room']);
		env.storage.setItem = set;
		store.setNotes('no-room', 'Example note');
		await expect.poll(() => store.unsavedShots).toEqual([]);
	});

	it('an edit made while the first version is taken in goes over it, once, and the bag takes the difference', async () => {
		const { t } = await flipped(3);
		await agree(t);
		const store = await shutOut();
		store.recordCaptured(pull('edited'), took);
		await expect.poll(() => store.hasUnsaved).toBe(false);
		const first = JSON.parse(entryOf('edited')!) as { row: string };
		// The owner took the first version, and the entry went, before the edit.
		await t.client.write({ kind: 'upsert', rows: [{ rowJson: first.row }] });
		env.storage.removeItem(PENDING_KEY_PREFIX + 'edited');
		expect(await held(t)).toBe(42);
		store.saveShotEdits('edited', { notes: 'Example note', dose: 20 });
		const later = entryOf('edited')!;
		expect(JSON.parse(later)).toMatchObject({ rev: 2 });
		// The page goes; the next start takes the edit in.
		const t2 = await reboot(t);
		await agree(t2);
		await expect.poll(() => entryOf('edited')).toBeNull();
		expect((await dbRows(t2)).get('edited')).toMatchObject({ metadata: { notes: 'Example note', dose: 20 } });
		expect(await held(t2)).toBe(40);
		// A page that went before the entry did: it changes nothing, not even an edit made since.
		const now = await storeOn(t2);
		await now.ready;
		now.setNotes('edited', 'A later note');
		await now.flushed();
		env.storage.setItem(PENDING_KEY_PREFIX + 'edited', later);
		const t3 = await reboot(t2);
		await agree(t3);
		await expect.poll(() => entryOf('edited')).toBeNull();
		expect((await dbRows(t3)).get('edited')).toMatchObject({ metadata: { notes: 'A later note' } });
		expect(await held(t3)).toBe(40);
	});

	it('after a reload with the history still closed, waiting shots come back whole, can be edited, and land once', async () => {
		const { t } = await flipped(3);
		await agree(t);
		const first = await shutOut();
		first.recordCaptured(pull('kept'), took);
		first.recordCaptured(pull('kept-too', 7), took);
		await expect.poll(() => first.hasUnsaved).toBe(false);
		// Reloaded: the file is known now, but doesn't answer yet.
		let away = true;
		const client = new Proxy(t.client, {
			get(c, k) {
				if (k === 'status' && away) return { ...c.status, health: 'unavailable', reason: STAGE_UNKNOWN };
				const v = Reflect.get(c, k, c) as unknown;
				return typeof v === 'function' ? v.bind(c) : v;
			}
		});
		const store = new HistoryStore({ waiting: waitingPlaces(), stage2: async () => ({ ...stage2Of(t), client }) });
		const curve = (id: string) => (store as unknown as { shots: StoredShot[] }).shots.find((s) => s.id === id)?.record.samples.length;
		await expect.poll(() => [curve('kept'), curve('kept-too')]).toEqual([9, 7]);
		expect(store.health).toBe('unavailable');
		expect(store.unsavedShots).toEqual([]);
		store.setNotes('kept', 'Example note');
		await expect.poll(() => store.unsavedShots).toEqual([]);
		away = false;
		expect(await store.retryOpen()).toBe(true);
		await store.flushed();
		const rows = await dbRows(t);
		expect(rows.size).toBe(5);
		expect(rows.get('kept')).toMatchObject({ bagDebit: 18, metadata: { notes: 'Example note' } });
		expect(rows.get('kept-too')).toMatchObject({ bagDebit: 18 });
		expect(await held(t)).toBe(24);
		const found = await detailsOf(['kept', 'kept-too']);
		expect([found.get('kept')?.samples.length, found.get('kept-too')?.samples.length]).toEqual([9, 7]);
	});

	it('a waiting shot whose curve was never kept comes back with what its row says, and lands with it', async () => {
		const { t } = await flipped(3);
		await agree(t);
		const real = curves();
		const first = await shutOut({ ...real, put: async () => { throw new DOMException('full', 'QuotaExceededError'); } });
		first.recordCaptured(pull('no-curve'), took);
		const said = (JSON.parse((JSON.parse(entryOf('no-curve')!) as { row: string }).row) as RowRecord).summary;
		expect(said.sampleCount).toBe(9);
		const store = await shutOut();
		store.setNotes('no-curve', 'Example note');
		await expect.poll(() => entryOf('no-curve')).toContain('Example note');
		const t2 = await reboot(t);
		await agree(t2);
		await expect.poll(() => entryOf('no-curve')).toBeNull();
		expect((await dbRows(t2)).get('no-curve')).toMatchObject({ metadata: { notes: 'Example note' }, summary: { ...said, sampleCount: 0, brewSampleCount: 0 } });
	});

	it('edited after a reload, when its entry was taken in before the edit: the edit still goes over it', async () => {
		const { t } = await flipped(3);
		await agree(t);
		const first = await shutOut();
		first.recordCaptured(pull('reloaded'), took);
		await expect.poll(() => first.hasUnsaved).toBe(false);
		const store = await shutOut();
		await expect.poll(() => (store as unknown as { shots: StoredShot[] }).shots.length).toBe(1);
		const { row } = JSON.parse(entryOf('reloaded')!) as { row: string };
		await t.client.write({ kind: 'upsert', rows: [{ rowJson: row }] });
		env.storage.removeItem(PENDING_KEY_PREFIX + 'reloaded');
		store.saveShotEdits('reloaded', { dose: 20 });
		const t2 = await reboot(t);
		await agree(t2);
		await expect.poll(() => entryOf('reloaded')).toBeNull();
		expect((await dbRows(t2)).get('reloaded')).toMatchObject({ metadata: { dose: 20 } });
		expect(await held(t2)).toBe(40);
	});

	const exampleBean = { bean: { id: 'bean:example', name: 'Example bag', roasterId: null, tags: [] } as unknown as Bean, roaster: null };
	const logged = { method: 'v60', completedAt: 1_790_000_000_000, dose: 18 } as Parameters<HistoryStore['addManualBrew']>[0];

	it('a bag given to a waiting brew that had none is charged once, landed meanwhile or not', async () => {
		for (const landed of [false, true]) {
			freshStorage();
			disk = flipDisk();
			done = new FakeRecords();
			env = flipEnv(disk, done);
			lastPage = null;
			const { t } = await flipped(3);
			await agree(t);
			const store = await shutOut();
			const { id } = store.addManualBrew(logged);
			if (landed) {
				const { row } = JSON.parse(entryOf(id)!) as { row: string };
				await t.client.write({ kind: 'upsert', rows: [{ rowJson: row }] });
				env.storage.removeItem(PENDING_KEY_PREFIX + id);
			}
			store.saveShotEdits(id, { bean: exampleBean }, undefined, true);
			const t2 = await reboot(t);
			await agree(t2);
			await expect.poll(() => entryOf(id)).toBeNull();
			expect((await dbRows(t2)).get(id), `landed: ${landed}`).toMatchObject({ bagDebit: 18, bean: { beanId: 'bean:example' } });
			expect(await held(t2), `landed: ${landed}`).toBe(42);
		}
	});

	it('a bag given to a shot that a lost history held is no new charge', async () => {
		const { t } = await flipped(3);
		const store = await storeOn(t);
		await store.ready;
		const id = store.addManualBrew(logged).id;
		await store.flushed();
		const inner = store as unknown as { block(h: 'lost', e: string): void; forgetLostStore(): void; shots: StoredShot[] };
		inner.block('lost', 'gone');
		inner.forgetLostStore();
		store.saveShotEdits(id, { bean: exampleBean }, undefined, true);
		expect(inner.shots.find((s) => s.id === id)?.debitNow).toMatchObject({ kind: 'edit' });
	});

	it('the unsaved warning goes when a row storage refused is taken after all, its curve kept long since', async () => {
		await seedP3(shots(2));
		const store = await shutOut();
		store.recordCaptured(pull('again'), took);
		await expect.poll(() => store.unsavedShots).toEqual([]);
		const set = env.storage.setItem.bind(env.storage);
		env.storage.setItem = () => { throw new DOMException('full', 'QuotaExceededError'); };
		store.setNotes('again', 'Example note');
		expect(store.unsavedShots).toEqual(['again']);
		env.storage.setItem = set;
		store.setNotes('again', 'Another note');
		await expect.poll(() => store.unsavedShots).toEqual([]);
	});

	it('an edit made while the rows load is kept if the page goes before the next save', async () => {
		const { t } = await flipped(3);
		await agree(t);
		const first = await shutOut();
		first.recordCaptured(pull('loading'), took);
		await expect.poll(() => first.hasUnsaved).toBe(false);
		let edited = false;
		let client: Tab['client'] = t.client;
		let away = true;
		client = new Proxy(t.client, {
			get(c, k) {
				if (k === 'status' && away) return { ...c.status, health: 'unavailable', reason: STAGE_UNKNOWN };
				if (k === 'read') return async (name: string, arg?: unknown) => {
					const out = await c.read(name as 'get', arg);
					// The page goes for good right after this edit.
					if (name === 'metaValue' && arg === 'p3_migration' && !away && !edited) {
						edited = true;
						store.saveShotEdits('loading', { dose: 20 });
						await new Promise(() => {});
					}
					return out;
				};
				const v = Reflect.get(c, k, c) as unknown;
				return typeof v === 'function' ? v.bind(c) : v;
			}
		});
		const store: HistoryStore = new HistoryStore({ waiting: waitingPlaces(), stage2: async () => ({ ...stage2Of(t), client }) });
		await expect.poll(() => (store as unknown as { shots: StoredShot[] }).shots.length).toBe(1);
		const { row } = JSON.parse(entryOf('loading')!) as { row: string };
		await t.client.write({ kind: 'upsert', rows: [{ rowJson: row }] });
		env.storage.removeItem(PENDING_KEY_PREFIX + 'loading');
		away = false;
		void store.retryOpen();
		await expect.poll(() => edited).toBe(true);
		const t2 = await reboot(t);
		await agree(t2);
		await expect.poll(async () => (await dbRows(t2)).get('loading')?.metadata.dose).toBe(20);
		expect(await held(t2)).toBe(40);
	});

	it('a waiting shot deleted takes its row and curve with it, and leaves its coffee', async () => {
		await seedP3(shots(2));
		const store = await shutOut();
		store.recordCaptured(pull('goes'), took);
		await expect.poll(() => store.hasUnsaved).toBe(false);
		store.purgeTombstone('goes');
		await expect.poll(async () => (await detailsOf(['goes'])).has('goes')).toBe(false);
		expect(JSON.parse(entryOf('goes')!)).toMatchObject({ debit: { shotId: 'goes', doseG: 18 } });
		expect(store.unsavedShots).toEqual([]);
	});

	it('the shots that wait can be listed and read whole while the history can’t be used, and past ones aren’t missing', async () => {
		await seedP3(shots(2));
		const store = await shutOut();
		expect(store.waitingRows).toEqual([]);
		store.recordCaptured(pull('listed'), took);
		expect(store.waitingRows.map((s) => s.id)).toEqual(['listed']);
		expect(store.get('listed')?.id).toBe('listed');
		expect(store.get('past')).toBeUndefined();
		expect((await store.loadShot('listed'))?.record.samples.length).toBe(9);
	});

	it('the file found later: this page moves to it, its shot lands once and takes from the bag once', async () => {
		const { t } = await flipped(3);
		await agree(t);
		const store = await shutOut();
		store.recordCaptured(pull('found-later'), took);
		await expect.poll(() => store.hasUnsaved).toBe(false);
		expect(await store.openWith(stage2Of(t))).toBe('ok');
		await store.flushed();
		expect(store.health).toBe('ok');
		expect(store.waitingRows).toEqual([]);
		expect((await dbRows(t)).size).toBe(4);
		expect((await dbRows(t)).get('found-later')).toMatchObject({ bagDebit: 18 });
		expect(await held(t)).toBe(42);
		const t2 = await reboot(t);
		await agree(t2);
		expect((await dbRows(t2)).size).toBe(4);
		expect(await held(t2)).toBe(42);
	});

	it.each([['before', true], ['after', false]] as const)('a waiting shot deleted %s the history took it in stays deleted when the history opens', async (_, first) => {
		const { t } = await flipped(3);
		await agree(t);
		const store = await shutOut();
		store.recordCaptured(pull('deleted'), took);
		await expect.poll(() => store.hasUnsaved).toBe(false);
		const { row } = JSON.parse(entryOf('deleted')!) as { row: string };
		const take = async () => {
			await t.client.write({ kind: 'upsert', rows: [{ rowJson: row }] });
			env.storage.removeItem(PENDING_KEY_PREFIX + 'deleted');
		};
		if (!first) await take();
		store.purgeTombstone('deleted');
		if (first) await take();
		expect(await store.openWith(stage2Of(t))).toBe('ok');
		await store.flushed();
		expect(store.get('deleted')).toBeUndefined();
		expect((await dbRows(t)).has('deleted')).toBe(false);
		expect(await held(t), 'its coffee is used').toBe(42);
		const again = await storeOn(await reboot(t));
		await again.ready;
		expect(again.get('deleted')).toBeUndefined();
	});

	/** The app's store and the opener that opens it, over `t`'s client; `client` stands in for it. */
	const openerPage = (t: Tab, over: Partial<OpeningDeps> = {}, client: Tab['client'] = t.client) => {
		const store = new HistoryStore({ waiting: waitingPlaces(), opener: true, stage2: async () => null });
		const opener = new HistoryOpening({
			boot: async () => ({ client, choice: { stage: 2, reason: 'done' } }) as unknown as HistoryBoot,
			agree: async () => void (await agree(t)),
			rows: (next) => store.openWith(next && { ...stage2Of(t), client: next.client }),
			pageBags: () => ({}) as OpeningBags,
			changeWaits: async () => false,
			visible: () => false,
			...over
		});
		store.prepare = (c) => opener.prepare(c as Tab['client']);
		store.reopen = () => opener.try();
		store.onClosed = () => opener.closed();
		openers.push(opener);
		return { store, opener };
	};
	/** `t`'s client, with `drain` in its place. */
	const drainedBy = (t: Tab, drain: () => Promise<unknown>) => new Proxy(t.client, {
		get(c, k) {
			if (k === 'drain') return drain;
			const v = Reflect.get(c, k, c) as unknown;
			return typeof v === 'function' ? v.bind(c) : v;
		}
	});

	it('opener: while a recipe change can’t be written no past shot shows, and a shot pulled then outlives the page', async () => {
		const { t } = await flipped(3);
		const { store, opener } = openerPage(t, { agree: async () => { throw new Error('Another local writer is active'); } });
		expect(await opener.try()).toBe(false);
		expect([opener.phase, store.health, store.loaded]).toEqual(['closed', 'unavailable', false]);
		store.recordCaptured(pull('ordinary'), took);
		expect(entryOf('ordinary'), 'kept at once').not.toBeNull();
		await expect.poll(() => store.hasUnsaved).toBe(false);
		const t2 = await reboot(t);
		const next = openerPage(t2);
		expect(next.store.loaded, 'nothing shows before the opener is done').toBe(false);
		expect(await next.opener.try()).toBe(true);
		expect(next.store.get('ordinary')).toBeDefined();
		expect((await dbRows(t2)).size).toBe(4);
		expect((await detailsOf(['ordinary'])).get('ordinary')?.samples.length).toBe(9);
		expect(await held(t2)).toBe(42);
	});

	it.each([['once the drain took it in', true], ['before it', false]])('opener: a shot deleted during the drain, %s, stays deleted after a restart', async (_, landed) => {
		const { t } = await flipped(3);
		let store: HistoryStore | null = null;
		const deleted = new Promise<void>((done) => {
			const page = openerPage(t, {}, drainedBy(t, async () => {
				if (landed) await t.client.drain();
				else store!.recordCaptured(pull('deleted'), took);
				store!.purgeTombstone('deleted');
				done();
				// The page goes here.
				return new Promise(() => {});
			}));
			store = page.store;
			if (landed) store.recordCaptured(pull('deleted'), took);
			void page.opener.try();
		});
		await deleted;
		expect((await dbRows(t)).has('deleted')).toBe(landed);
		const t2 = await reboot(t);
		const next = openerPage(t2);
		expect(await next.opener.try()).toBe(true);
		expect(next.store.get('deleted')).toBeUndefined();
		expect((await dbRows(t2)).has('deleted')).toBe(false);
		expect(entryOf('deleted'), 'the store confirmed it').toBeNull();
		expect(await held(t2), 'its coffee is used, once').toBe(42);
	});

	it.each([['stays out', false], ['is back after an Undo', true]])('opener: a shot deleted while the rows load %s', async (_, undo) => {
		const { t } = await flipped(3);
		let page!: ReturnType<typeof openerPage>;
		let deletes = 0;
		const client: Tab['client'] = new Proxy(t.client, {
			get(c, k) {
				if (k === 'write') return (w: Parameters<typeof c.write>[0]) => {
					if (w.kind === 'delete') deletes++;
					return c.write(w);
				};
				if (k === 'read') return async (name: string, arg?: unknown) => {
					const out = await c.read(name as 'get', arg);
					// The last answer the load waits for.
					if (name === 'metaValue' && arg === 'p3_migration' && page.store.get('deleted')) {
						page.store.purgeTombstone('deleted');
						if (undo) page.store.recordCaptured(pull('deleted'), took);
					}
					return out;
				};
				const v = Reflect.get(c, k, c) as unknown;
				return typeof v === 'function' ? v.bind(c) : v;
			}
		});
		page = openerPage(t, {}, client);
		page.store.recordCaptured(pull('deleted'), took);
		expect(await page.opener.try()).toBe(true);
		expect(page.store.get('deleted') !== undefined, 'as the rows show').toBe(undo);
		await page.store.flushed();
		expect(deletes, 'an Undo leaves nothing to delete').toBe(undo ? 0 : 1);
		expect(page.store.get('deleted') !== undefined).toBe(undo);
		expect((await dbRows(t)).has('deleted')).toBe(undo);
		expect(entryOf('deleted')).toBeNull();
		expect(await held(t)).toBe(42);
	});

	it.each([['fails', null], ['leaves a shot waiting', { waiting: ['kept'] }]])('opener: a drain that %s leaves the history closed', async (_, answer) => {
		const { t } = await flipped(3);
		let left: unknown = answer;
		const { store, opener } = openerPage(t, {}, drainedBy(t, async () => (left === 'done' ? t.client.drain() : left)));
		store.recordCaptured(pull('kept'), took);
		expect(await opener.try()).toBe(false);
		expect([opener.phase, store.health, store.loaded]).toEqual(['closed', 'unavailable', false]);
		expect(store.get('kept')).toBeDefined();
		left = 'done';
		expect(await opener.try()).toBe(true);
		expect([opener.phase, store.health]).toEqual(['open', 'ok']);
		expect((await dbRows(t)).size).toBe(4);
		expect(await held(t)).toBe(42);
	});

	it('opener: a history first found lost on a retry offers its recovery, with the old copy', async () => {
		const { t } = await flipped(5);
		await t.client.stop();
		t.close();
		tabs.splice(tabs.indexOf(t), 1);
		disk.files.db.delete('history.db');
		const t2 = tabOn(await boot());
		await expect.poll(() => t2.client.status.health, { timeout: 20_000 }).toBe('lost');
		const { store, opener } = openerPage(t2, {
			boot: async (again) => (again
				? { client: t2.client, choice: { stage: 2, reason: 'done' } }
				: { client: null, choice: { stage: 2, reason: 'done', unavailable: 'scan:timeout' } }) as unknown as HistoryBoot
		});
		expect(await opener.try()).toBe(false);
		expect([opener.phase, store.health]).toEqual(['closed', 'unavailable']);
		expect(await opener.try()).toBe(false);
		expect([opener.phase, store.health]).toEqual(['lost', 'lost']);
		expect(store.oldCopy?.rows).toBe(5);
	}, 60_000);

	it('stage 1 after all: rows that waited move to P3’s store with their curves; what history.db is owed stays', async () => {
		await seedP3(shots(2));
		const before = new HistoryStore({ waiting: waitingPlaces(), stage2: () => new Promise<Stage2 | null>(() => {}) });
		before.recordCaptured(pull('from-before'));
		before.recordCaptured(pull('owes'), took);
		await expect.poll(() => before.hasUnsaved).toBe(false);
		let open: () => void = () => {};
		const gate = new Promise<void>((r) => (open = r));
		const store = new HistoryStore({ waiting: waitingPlaces(), stage2: async () => (await gate, null) });
		store.recordCaptured(pull('from-now', 6));
		open();
		await store.ready;
		await store.flushed();
		const found = await detailsOf(['from-before', 'from-now']);
		expect([found.get('from-before')?.samples.length, found.get('from-now')?.samples.length]).toEqual([9, 6]);
		expect(store.get('from-before')).toBeDefined();
		expect([entryOf('from-before'), entryOf('from-now')]).toEqual([null, null]);
		expect(entryOf('owes')).not.toBeNull();
	});

	it('the ready gate: not loaded until the stage is known; an owner that never answers is unavailable, never empty', async () => {
		const { t } = await flipped(3);
		let open: () => void = () => {};
		const gate = new Promise<void>((r) => (open = r));
		const store = new HistoryStore({ readyTimeoutMs: 50, stage2: async () => (await gate, stage2Of(t)) });
		expect(store.loaded).toBe(false);
		await expect(store.whenReady(30)).rejects.toThrow();
		expect(await store.readyWithin(30)).toBe(false);
		open();
		await store.ready;
		expect(store.loaded).toBe(true);
		// The owner gone for good: the next store is unavailable, and says so.
		t.freeze();
		const stuck = { ...stage2Of(t), client: { ...t.client, status: { ...t.client.status, health: 'unavailable' as const }, onStatus: () => () => {} } };
		const blocked = new HistoryStore({ stage2: async () => stuck as unknown as Stage2 });
		await expect(blocked.whenReady(20_000)).rejects.toThrow();
		expect(blocked.health).toBe('unavailable');
		t.thaw();
	}, 30_000);

	it('a boot that couldn’t tell the truth file: unavailable at once, a new shot journaled for the owner, nothing else written (REVIEW-473)', async () => {
		await seedP3(shots(3));
		const before = await oldCopyBytes();
		const store = new HistoryStore({
			stage2: async () => ({ client: unavailableClient('scan:ownerLock'), details: idbDetails(new HistoryDb({ expectExisting: () => true }), { bump: false }), storage: journalStorage() })
		});
		await expect.poll(() => store.health, { timeout: 2_000 }).toBe('unavailable');
		await expect(store.whenReady(100)).rejects.toThrow();
		const shot = { ...realShot(91, realSamples(8, 2)), id: 'while-unknown' };
		store.recordCaptured(shot as unknown as Record<string, unknown>);
		await store.flushed();
		expect(env.storage.getItem(PENDING_KEY_PREFIX + 'while-unknown')).toContain('while-unknown');
		// Never a fall back to the P3 store: not its rows, its meta, or its journal.
		expect(await oldCopyBytes()).toBe(before);
		expect(localStorage.getItem(PENDING_KEY)).toBeNull();
	});

	it('an owner that goes unavailable mid-session: read-only, shots to stage 2’s journal, never a P3 write', async () => {
		const { t } = await flipped(4);
		const store = await storeOn(t);
		await store.ready;
		const before = await oldCopyBytes();
		// Another build's tab takes the database: this tab's client refuses it (M1).
		t.freeze();
		const shot = { ...realShot(92, realSamples(8, 3)), id: 'owner-gone' };
		t.client.write = async () => {
			throw Object.assign(new Error('History is open in another window'), { code: 'readOnly' });
		};
		store.recordCaptured(shot as unknown as Record<string, unknown>);
		await store.flushed();
		expect(env.storage.getItem(PENDING_KEY_PREFIX + 'owner-gone')).toContain('owner-gone');
		expect(store.unsavedShots).toContain('owner-gone');
		expect(await oldCopyBytes()).toBe(before);
		expect(localStorage.getItem(PENDING_KEY)).toBeNull();
		t.thaw();
	});

	it('too new: the store is unavailable with "update the app", never lost', async () => {
		const fake = {
			status: { health: 'too_new', reason: 'owner:too_new:tooNew', message: null, owner: null, ownerHere: false },
			onStatus: () => () => {},
			read: async () => null,
			write: async () => ({ outcome: 'refused', reason: 'x' }),
			onChange: () => () => {},
			importLate: async () => ({ imported: [], known: [], duplicates: [] })
		};
		const rows = new SqliteRows(fake as never, idbDetails(new HistoryDb({ expectExisting: () => false })));
		await expect(rows.open(10)).rejects.toBeInstanceOf(HistoryDbTooNew);
	});
});

describe.runIf(historyWasmBuilt)('older builds after the flip (SPEC §11 "Downgrade")', () => {
	it('defers owner startup late rows while a recipe writer or its durable journal fences mutations', async () => {
		let pending: CaptureItem | null = null;
		env = flipEnv(disk, done, { recipeJournal: async () => pending });
		const { t } = await flipped(3);
		await olderBuild((db) => db.putShots([{ shot: { ...realShot(300), id: 'deferred-late' }, details: true }], summarize));
		let next: Tab | null = null;
		const stamp = { authority: { generation: 0, epoch: 'example' }, lineage: 'example', revision: 1 };
		await env.locks.forCtx('recipe-test').request(RECIPE_CAPTURE_LOCK, { mode: 'exclusive' }, async () => {
			next = await reboot(t);
			expect((await dbRows(next)).has('deferred-late')).toBe(false);
			pending = { tab: 'recipe-test', seq: 1, atMs: 1000, capture: { checkpoint: { stamp, openRun: null, sessionJson: '{}' }, rows: [] } };
		});
		// A replacement owner can answer reads/recovery while the original
		// journal survives even though its exclusive holder has gone away.
		const owner = next!;
		expect((await dbRows(owner)).has('deferred-late')).toBe(false);
		expect(await owner.client.once('recipeCaptureCheckpoint')).toBeNull();
		pending = null;
		expect((await dbRows(owner)).has('deferred-late')).toBe(true);
		expect((await dbRows(owner)).size).toBe(4);
	});

	it('defers owner startup late rows while only the recipe inbox holds a completion (#1040 review 2)', async () => {
		let inbox: unknown[] = [];
		env = flipEnv(disk, done, { recipeInbox: async () => inbox });
		const { t } = await flipped(3);
		await olderBuild((db) => db.putShots([{ shot: { ...realShot(300), id: 'deferred-late' }, details: true }], summarize));
		let next: Tab | null = null;
		await env.locks.forCtx('recipe-test').request(RECIPE_CAPTURE_LOCK, { mode: 'exclusive' }, async () => {
			next = await reboot(t);
			expect((await dbRows(next)).has('deferred-late')).toBe(false);
			inbox = [{ id: 'shot:example' }];
		});
		const owner = next!;
		expect((await dbRows(owner)).has('deferred-late')).toBe(false);
		inbox = [];
		expect((await dbRows(owner)).has('deferred-late')).toBe(true);
	});

	it('their rows merge at the next open by the id rule; edits and deletes of migrated rows don’t come back', async () => {
		const seed = shots(10).map((s, i) => (i === 0 ? { ...s, visualizerId: 'viz-held' } : s));
		const { t } = await flipped(10, seed);
		const ids = seed.map((s) => s.id);
		// Deleted here after the flip.
		const store = await storeOn(t);
		await store.ready;
		store.purgeTombstone(ids[2]);
		await store.flushed();
		// An older build writes the old copy.
		await olderBuild(async (db) => {
			await db.putShots([{ shot: { ...realShot(300, realSamples(20, 1)), id: 'older-new' }, details: true }], summarize);
			const [r0] = (await db.rowsOf([ids[1]])).values();
			const { shot, summary } = shotOfRow(r0);
			await db.putShots([{ shot: { ...shot, metadata: { ...shot.metadata, notes: 'older build edit' } }, details: false, summary }], summarize);
			await db.delete([ids[3]]);
			await db.putShots([{ shot: { ...realShot(301), id: 'pulled-dup', visualizerId: 'viz-held' }, details: true }], summarize);
			const noCurve = { ...realShot(302, []), id: 'late-no-curve' };
			await db.putShots([{ shot: noCurve, details: false, summary: summarize(noCurve) }], summarize);
		});
		const t2 = await reboot(t);
		const rows = await dbRows(t2);
		expect(rows.has('older-new')).toBe(true);
		expect(rows.get(ids[1])?.metadata.notes).not.toBe('older build edit');
		expect(rows.has(ids[2])).toBe(false);
		// The older build deleted it, and its curve: back without one ("curve missing").
		expect(rows.has(ids[3])).toBe(true);
		expect((await detailsOf([ids[3]])).has(ids[3])).toBe(false);
		expect(rows.get(ids[3])?.summary.sampleCount).toBeGreaterThan(0);
		expect(rows.has('pulled-dup')).toBe(false);
		expect(rows.get('late-no-curve')?.summary.sampleCount).toBe(0);
		expect(await t2.client.read('lateIds')).toEqual(['late-no-curve']);
		// Once only: another open imports nothing new.
		const t3 = await reboot(t2);
		expect((await dbRows(t3)).size).toBe(rows.size);
		// The older build writes the series after the row (step 9).
		await olderBuild(async (db) => {
			await db.putShots([{ shot: { ...realShot(302, realSamples(25, 2)), id: 'late-no-curve' }, details: true }], summarize);
		});
		const t4 = await reboot(t3);
		expect((await dbRows(t4)).get('late-no-curve')?.summary.sampleCount).toBe(25);
		expect(await t4.client.read('lateIds')).toEqual([]);
	});

	it('a stage-1 build after the flip never installs crema-db and never opens history.db', async () => {
		const { t } = await flipped(5);
		await t.client.stop();
		t.close();
		tabs.splice(tabs.indexOf(t), 1);
		const from = disk.calls.length;
		const s1 = openTab(env, STAGE1);
		tabs.push(s1);
		await indexReady(s1.client);
		const mine = disk.calls.slice(from);
		expect(mine.some((c) => c.startsWith('index/'))).toBe(true);
		expect(mine.filter((c) => c.startsWith('db'))).toEqual([]);
	});
});

describe.runIf(historyWasmBuilt)('W5c: recovery files, the rows snapshot, pulled duplicates', () => {
	const STAGE2_OF = (g: number, folder = 0) => {
		const file = dbFileName(g);
		return {
			stage: 2 as const,
			expect: { role: 'authority' as const, file, generation: folder },
			target: { pool: 'db' as const, generation: folder, file, role: 'authority' as const, create: false, journal: 'exclusiveWal' as const }
		};
	};
	/** As `start.ts`'s `restageHistoryDb`: the file the records name, the marker, then a client of it. */
	function restageFrom(old: Tab, from = 0): () => Promise<Stage2 | null> {
		return async () => {
			const found = await findHistory(env.storage, done);
			if (found.kind !== 'history') throw new Error('no history');
			const { generation: g, poolGeneration } = found.id;
			if (g <= from) return null;
			env.storage.setItem(MARKER_KEY, JSON.stringify({ state: 'done', generation: g, poolGeneration, at: Date.now() }));
			await old.client.stop();
			const t = openTab(env, STAGE2_OF(g, poolGeneration));
			tabs.push(t);
			return { ...stage2Of(t), restage: restageFrom(t, g) };
		};
	}
	/** Flipped, then `history.db` gone: a stage-2 store that is `lost`. */
	async function lostStore(n = 5): Promise<{ store: HistoryStore; t: Tab }> {
		const { t } = await flipped(n);
		await t.client.snapshot();
		disk.files.db.delete('history.db');
		await t.client.stop();
		t.close();
		tabs.splice(tabs.indexOf(t), 1);
		const choice = await boot();
		const t2 = tabOn(choice);
		const store = new HistoryStore({ stage2: async () => ({ ...stage2Of(t2), restage: restageFrom(t2) }) });
		await expect.poll(() => store.health, { timeout: 20_000 }).toBe('lost');
		return { store, t: t2 };
	}
	const currentTab = () => tabs[tabs.length - 1];

	it('start empty: a new history-1.db, the damaged file left, and a reboot stays on it and empty (S9)', async () => {
		const { store } = await lostStore();
		const before = await oldCopyBytes();
		expect(await store.startEmpty()).toBe(true);
		expect(store.health).toBe('ok');
		expect(JSON.parse(env.storage.getItem(MARKER_KEY)!)).toMatchObject({ state: 'done', generation: 1 });
		expect(disk.files.db.has('history-1.db')).toBe(true);
		expect((await dbRows(currentTab())).size).toBe(0);
		// A reboot: the marker names history-1.db, and late rows import nothing.
		const t = await reboot(currentTab());
		expect(t.client.status.owner?.file).toBe('history-1.db');
		expect((await dbRows(t)).size).toBe(0);
		expect(await oldCopyBytes()).toBe(before);
	});

	describe('which file is right (#1343)', () => {
		const markerSays = (generation: number, poolGeneration = 0) =>
			env.storage.setItem(MARKER_KEY, JSON.stringify({ state: 'done', generation, poolGeneration, at: 1 }));
		const names = () => [...done.published].sort();

		it('a recovery whose marker was never saved is still the history at the next start', async () => {
			const { store } = await lostStore();
			expect(await store.startEmpty()).toBe(true);
			expect(names()).toEqual(['.crema-history-at-0-0', '.crema-history-at-0-1']);
			markerSays(0);
			const t = await reboot(currentTab());
			expect(t.client.status.owner?.file).toBe('history-1.db');
		}, 60_000);

		it('a recovery that can’t be published fails, isn’t the history, and can be tried again', async () => {
			const { store } = await lostStore();
			done.failNames = 1;
			await expect(store.startEmpty()).rejects.toThrow();
			expect(store.health).toBe('lost');
			// Its file is there and finished, but nothing names it.
			expect(disk.files.db.has('history-1.db')).toBe(true);
			expect(await findHistory(env.storage, done)).toMatchObject({ id: { generation: 0 } });
			expect(await store.startEmpty()).toBe(true);
			expect(await findHistory(env.storage, done)).toMatchObject({ id: { generation: 2 } });
			expect(currentTab().client.status.owner?.file).toBe('history-2.db');
		}, 60_000);

		it('a recovery whose answer was lost goes on with the file it published', async () => {
			const { store, t } = await lostStore();
			const recover = t.client.recover.bind(t.client);
			vi.spyOn(t.client, 'recover').mockImplementation(async (...a) => {
				await recover(...a);
				throw new Error('no answer');
			});
			expect(await store.startEmpty()).toBe(true);
			expect(currentTab().client.status.owner?.file).toBe('history-1.db');
		}, 60_000);

		it('no recovery while the records can’t be read', async () => {
			const { store } = await lostStore();
			done.unreadable = new DOMException('broken', 'InvalidStateError');
			await expect(store.startEmpty()).rejects.toThrow(/can't tell which file/);
			expect([...disk.files.db].filter((f) => /^history(-\d+)?\.db$/.test(f))).toEqual([]);
		}, 60_000);

		it('a lost numbered file that is gone from the pool: the recovery takes the number after it', async () => {
			const { store } = await lostStore();
			expect(await store.startEmpty()).toBe(true);
			const old = currentTab();
			await old.client.stop();
			old.close();
			tabs.splice(tabs.indexOf(old), 1);
			disk.files.db.delete('history-1.db');
			const t = tabOn(await boot());
			const again = new HistoryStore({ stage2: async () => ({ ...stage2Of(t), restage: restageFrom(t, 1) }) });
			await expect.poll(() => again.health, { timeout: 20_000 }).toBe('lost');
			expect(await again.startEmpty()).toBe(true);
			expect(currentTab().client.status.owner?.file).toBe('history-2.db');
		}, 60_000);

		it('a recovery inside a repaired folder opens again at each later start', async () => {
			const { t } = await flipped(5);
			await t.client.stop();
			t.close();
			tabs.splice(tabs.indexOf(t), 1);
			done.published.add('.crema-history-at-1-0');
			disk.files.db.delete('history.db');
			const choice = await boot();
			expect(choice.target.generation).toBe(1);
			const t2 = tabOn(choice);
			const store = new HistoryStore({ stage2: async () => ({ ...stage2Of(t2), restage: restageFrom(t2) }) });
			await expect.poll(() => store.health, { timeout: 20_000 }).toBe('lost');
			expect(await store.startEmpty()).toBe(true);
			expect(names()).toContain('.crema-history-at-1-1');
			for (let start = 0; start < 2; start++) {
				const now = await reboot(currentTab());
				expect(now.client.status).toMatchObject({ health: 'ok', owner: { file: 'history-1.db', generation: 1 } });
			}
		}, 60_000);

		it('opening a history that an older build left unnamed records it, and never writes over a newer record', async () => {
			const { t } = await flipped(3);
			done.published.clear();
			done.text = null;
			const t2 = await reboot(t);
			expect(names()).toEqual(['.crema-history-at-0-0']);
			expect(parseDoneRecord(done.text!)).toMatchObject({ generation: 0, poolGeneration: 0 });
			await t2.client.stop();
			done.published = new Set(['.crema-history-at-0-1']);
			const text = (done.text = JSON.stringify({ v: 1, state: 'done', generation: 1, poolGeneration: 0, at: 9 }));
			const stale = openTab(env, STAGE2_OF(0));
			tabs.push(stale);
			// Its file opens, but isn't the history any more: not served.
			await expect.poll(() => stale.client.status.reason, { timeout: 20_000 }).toBe('owner:unavailable:notHistory');
			expect(stale.client.status.health).toBe('unavailable');
			expect(names()).toEqual(['.crema-history-at-0-1']);
			expect(done.text).toBe(text);
		}, 60_000);

		it('a Worker that waited for the lock while another recovered lets the recovered file’s Worker have it', async () => {
			const { store } = await lostStore();
			const stale = openTab(env, STAGE2_OF(0));
			tabs.push(stale);
			// The old file opens again, with its old rows.
			disk.files.db.add('history.db');
			const served: string[] = [];
			stale.client.onStatus((s) => { if (s.ownerHere) served.push(s.health); });
			expect(await store.startEmpty()).toBe(true);
			await expect.poll(() => store.health, { timeout: 20_000 }).toBe('ok');
			expect(currentTab().client.status.owner?.file).toBe('history-1.db');
			expect(served).not.toContain('ok');
			expect(served).not.toContain('lost');
			expect(await findHistory(env.storage, done)).toMatchObject({ id: { generation: 1 } });
		}, 60_000);

		it('a Worker that finds a newer history only when it tries again steps aside too', async () => {
			const { store } = await lostStore();
			expect(await store.startEmpty()).toBe(true);
			const right = currentTab();
			await right.client.stop();
			done.badDone = new DOMException('broken', 'InvalidStateError');
			done.published.delete('.crema-history-at-0-1');
			const stale = openTab(env, STAGE2_OF(0));
			tabs.push(stale);
			await expect.poll(() => stale.client.status.reason, { timeout: 20_000 }).toBe('owner:unavailable:recordsUnread');
			done.badDone = null;
			const next = openTab(env, STAGE2_OF(1));
			tabs.push(next);
			stale.client.acquire();
			await indexReady(next.client);
			expect(next.client.status.owner?.file).toBe('history-1.db');
		}, 60_000);

		it('a Worker that can’t read the records once it has the lock serves nothing until it can', async () => {
			const { t } = await flipped(3);
			await t.client.stop();
			done.badDone = new DOMException('broken', 'InvalidStateError');
			const late = openTab(env, STAGE2_OF(0));
			tabs.push(late);
			await expect.poll(() => late.client.status.reason, { timeout: 20_000 }).toBe('owner:unavailable:recordsUnread');
			done.badDone = null;
			late.client.acquire();
			await indexReady(late.client);
			expect((await dbRows(late)).size).toBe(3);
		}, 60_000);
	});

	/** The curve of `id` as stored. */
	const curveOf = async (id: string) => (await detailsOf([id])).get(id)?.samples.length ?? null;

	it('a shot recorded while the history is lost keeps its curve when the new file takes its journaled row first', async () => {
		const { store } = await lostStore();
		store.recordCaptured({ ...realShot(910, realSamples(9, 1)), id: 'while-lost' } as unknown as Record<string, unknown>);
		expect(env.storage.keys().some((k) => k === `${PENDING_KEY_PREFIX}while-lost`)).toBe(true);
		expect(store.unsavedShots).toContain('while-lost');
		expect(await store.startEmpty()).toBe(true);
		await store.flushed();
		expect(await curveOf('while-lost')).toBe(9);
		expect(store.unsavedShots).toEqual([]);
	});

	it('a shot recorded while the history can’t be reached keeps its curve when Try again finds its row there already', async () => {
		const { t } = await flipped(3);
		const store = await storeOn(t);
		await store.ready;
		const held = async () => (await t.client.read<HistoryBags | null>('bags'))?.bags[0].weight.remaining;
		await t.client.once('reconcileBags', { id: null, bags: [{ beanId: 'bean:example', weight: { remaining: 60, bagSize: 60 } }], waiting: [] });
		const inner = store as unknown as { block(h: 'unavailable', e: string): void };
		inner.block('unavailable', 'no answer');
		const shot = { ...realShot(911, realSamples(9, 1)), id: 'while-away', bean: { beanId: 'bean:example', name: 'Example bag', tags: [] } };
		store.recordCaptured(shot as unknown as Record<string, unknown>, { kind: 'new', doseG: 18 });
		expect(store.unsavedShots).toContain('while-away');
		// The owner takes the journal before this tab asks for the rows.
		const key = `${PENDING_KEY_PREFIX}while-away`;
		const { row } = JSON.parse(env.storage.getItem(key)!) as { row: string };
		await t.client.write({ kind: 'upsert', rows: [{ rowJson: row }] });
		env.storage.removeItem(key);
		expect(await held()).toBe(42);
		store.setNotes('while-away', 'Example note');
		expect(await store.retryOpen()).toBe(true);
		await store.flushed();
		expect(await curveOf('while-away')).toBe(9);
		// Its coffee is taken once, and the row says so; the edit made since is kept.
		expect(await held()).toBe(42);
		expect((await dbRows(t)).get('while-away')).toMatchObject({ bagDebit: 18, metadata: { notes: 'Example note' } });
		expect(store.unsavedShots).toEqual([]);
	});

	it('the old copy: history-1.db holds the P3 store’s rows', async () => {
		const { store } = await lostStore(7);
		expect(store.oldCopy, 'offered').toMatchObject({ rows: 7 });
		expect(store.oldCopy!.at).toBeGreaterThan(0);
		expect(await store.recoverOldCopy()).toBe(true);
		expect((await dbRows(currentTab())).size).toBe(7);
		const t = await reboot(currentTab());
		expect((await dbRows(t)).size).toBe(7);
	});

	it('the rows snapshot: daily, skipped when nothing moved, one previous copy kept; a recovery from it is generation n', async () => {
		const { t } = await flipped(4);
		expect(await t.client.snapshot()).toEqual({ copied: true });
		expect(await t.client.snapshot()).toEqual({ copied: false });
		const store = await storeOn(t);
		await store.ready;
		store.recordCaptured({ ...realShot(600, realSamples(9, 1)), id: 'after-snap' } as unknown as Record<string, unknown>);
		await store.flushed();
		// The store takes the day's snapshot after its first write; the old one is kept.
		await expect.poll(() => disk.files.db.has('history-snapshot-prev.db'), { timeout: 5_000 }).toBe(true);
		expect(await t.client.snapshot()).toEqual({ copied: false });
		expect(disk.files.db.has('history-snapshot.db')).toBe(true);
		const info = await t.client.snapshotInfo();
		expect(info.map((s) => [s.name, s.rows])).toEqual([
			['history-snapshot.db', 5],
			['history-snapshot-prev.db', 4]
		]);
		// Lost, then the snapshot: history-1.db from it, its generation set.
		disk.files.db.delete('history.db');
		await store.flushed();
		await t.client.stop();
		t.close();
		tabs.splice(tabs.indexOf(t), 1);
		const t2 = tabOn(await boot());
		const lost = new HistoryStore({ stage2: async () => ({ ...stage2Of(t2), restage: restageFrom(t2) }) });
		await expect.poll(() => lost.health, { timeout: 20_000 }).toBe('lost');
		expect(await lost.recoverSnapshot('history-snapshot.db')).toBe(true);
		const now = currentTab();
		expect((await dbRows(now)).has('after-snap')).toBe(true);
		expect(((await now.client.read('info')) as { generation: number }).generation).toBe(1);
	}, 60_000);

	it('a recovery whose move failed after it was published goes on with that file at the next choice, and makes no second one', async () => {
		const { t } = await flipped(5);
		disk.files.db.delete('history.db');
		await t.client.stop();
		t.close();
		tabs.splice(tabs.indexOf(t), 1);
		const t2 = tabOn(await boot());
		let failures = 1;
		const restage = async (): Promise<Stage2 | null> => {
			if (failures-- > 0) {
				await t2.client.stop();
				throw new Error('no worker');
			}
			return restageFrom(t2)();
		};
		const store = new HistoryStore({ stage2: async () => ({ ...stage2Of(t2), restage }) });
		await expect.poll(() => store.health, { timeout: 20_000 }).toBe('lost');
		await expect(store.recoverOldCopy()).rejects.toThrow('no worker');
		expect(store.health).toBe('lost');
		expect(await store.startEmpty()).toBe(true);
		expect([...disk.files.db].filter((f) => /^history-\d+\.db$/.test(f))).toEqual(['history-1.db']);
		expect((await dbRows(currentTab())).size).toBe(5);
	}, 60_000);

	it('a noticed row that couldn’t be read is read again when the page comes back into view', async () => {
		const { t } = await flipped(3);
		const store = new HistoryStore({ visibility: true, stage2: async () => stage2Of(t) });
		await store.ready;
		const id = [...(await dbRows(t)).keys()][0];
		const rows = (store as unknown as { sqlite: SqliteRows }).sqlite;
		const fail = vi.spyOn(rows, 'rowsOf').mockRejectedValueOnce(new Error('busy'));
		// A row the core removes: only its notice says so.
		await t.client.write({ kind: 'delete', ids: [id] });
		await expect.poll(() => fail.mock.calls.length).toBe(1);
		await new Promise((r) => setTimeout(r, 20));
		expect(store.get(id)).toBeDefined();
		document.dispatchEvent(new Event('visibilitychange'));
		await expect.poll(() => store.get(id)).toBeUndefined();
	}, 60_000);

	it('the lost generation’s last daily copy is kept through later snapshots (REVIEW-476 N4)', async () => {
		const { t } = await flipped(6);
		expect(await t.client.snapshot()).toEqual({ copied: true });
		disk.files.db.delete('history.db');
		await t.client.stop();
		t.close();
		tabs.splice(tabs.indexOf(t), 1);
		const t2 = tabOn(await boot());
		const S = new HistoryStore({ stage2: async () => ({ ...stage2Of(t2), restage: restageFrom(t2) }) });
		await expect.poll(() => S.health, { timeout: 20_000 }).toBe('lost');
		expect(await S.startEmpty()).toBe(true);
		const now = tabs[tabs.length - 1];
		for (let day = 0; day < 3; day++) {
			S.recordCaptured({ ...realShot(800 + day, realSamples(9, 1)), id: `d${day}` } as unknown as Record<string, unknown>);
			await S.flushed();
			await now.client.snapshot();
		}
		const info = await now.client.snapshotInfo();
		expect(info.find((x) => x.name === 'history-snapshot-prev.db')?.rows).toBe(6);
		expect(info.find((x) => x.name === 'history-snapshot.db')?.rows).toBe(3);
	}, 60_000);

	it('start empty stays empty with an entry in P3’s journal key that stage 2 deleted (REVIEW-476 N1)', async () => {
		const { t } = await flipped(4);
		const p1 = { ...realShot(900), id: 'p3-journal-1' };
		localStorage.setItem(PENDING_KEY, JSON.stringify([{ ...p1, record: { duration: p1.record.duration, samples: [] } }]));
		const s0 = await storeOn(t);
		await s0.ready;
		s0.purgeTombstone('p3-journal-1');
		await s0.flushed();
		await t.client.stop();
		t.close();
		tabs.splice(tabs.indexOf(t), 1);
		disk.files.db.delete('history.db');
		const t2 = tabOn(await boot());
		const S = new HistoryStore({ stage2: async () => ({ ...stage2Of(t2), restage: restageFrom(t2) }) });
		await expect.poll(() => S.health, { timeout: 20_000 }).toBe('lost');
		expect(await S.startEmpty()).toBe(true);
		expect((await dbRows(tabs[tabs.length - 1])).size).toBe(0);
	}, 60_000);

	it('N8: an edit to a pulled copy before its first write keeps it as this tab’s own (REVIEW-476 N5)', async () => {
		const { t } = await flipped(3);
		const t2 = tabOn(STAGE2_OF(0));
		await indexReady(t2.client);
		const a = await storeOn(t);
		const b = await storeOn(t2);
		await Promise.all([a.ready, b.ready]);
		expect(b.insertPulled({ ...realShot(902, realSamples(6, 4)), id: 'pulled-10b', visualizerId: 'viz-10' } as StoredShot)).toBe(true);
		await b.flushed();
		expect(a.insertPulled({ ...realShot(902, realSamples(6, 4)), id: 'pulled-10', visualizerId: 'viz-10' } as StoredShot)).toBe(true);
		a.setNotes('pulled-10', 'my notes on the pulled shot');
		await a.flushed();
		const rows = await dbRows(t);
		expect(rows.get('pulled-10')?.metadata.notes).toBe('my notes on the pulled shot');
	}, 60_000);

	it('N8: two tabs pulling one Visualizer shot store it once, and the other tab drops its copy', async () => {
		const { t } = await flipped(3);
		const t2 = tabOn(STAGE2_OF(0));
		await indexReady(t2.client);
		const a = await storeOn(t);
		const b = await storeOn(t2);
		await Promise.all([a.ready, b.ready]);
		const pull = (id: string) => ({ ...realShot(800, realSamples(6, 2)), id, visualizerId: 'viz-remote-1' }) as StoredShot;
		expect(a.insertPulled(pull('pulled-a'))).toBe(true);
		await a.flushed();
		expect(b.insertPulled(pull('pulled-b'))).toBe(true);
		await b.flushed();
		const rows = await dbRows(t);
		const holders = [...rows.values()].filter((r) => r.visualizerId === 'viz-remote-1').map((r) => r.id);
		expect(holders).toEqual(['pulled-a']);
		expect(b.get('pulled-b')).toBeUndefined();
		expect((await detailsOf(['pulled-b'])).has('pulled-b')).toBe(false);
		await expect.poll(() => b.get('pulled-a')?.id, { timeout: 5_000 }).toBe('pulled-a');
	});
});

describe.runIf(historyWasmBuilt)('REVIEW-474: step 9 and the held journal never undo stage 2', () => {
	it('P1: a stage-2 edit of a late brew log (0 samples forever) survives the next open', async () => {
		const { t } = await flipped(4);
		await olderBuild(async (db) => {
			const brew = { ...realShot(310, []), id: 'older-brew', brewMethod: 'v60' } as StoredShot;
			await db.putShots([{ shot: brew, details: false, summary: summarize(brew) }], summarize);
		});
		const t2 = await reboot(t);
		// A brew log never has samples: it doesn't wait for any (B1).
		expect(await t2.client.read('lateIds')).toEqual([]);
		const store = await storeOn(t2);
		await store.ready;
		expect(store.get('older-brew')).toBeDefined();
		store.setNotes('older-brew', 'my stage-2 note');
		await store.flushed();
		expect((await dbRows(t2)).get('older-brew')?.metadata.notes).toBe('my stage-2 note');
		const t3 = await reboot(t2);
		expect(await t3.client.read('lateIds')).toEqual([]);
		expect((await dbRows(t3)).get('older-brew')?.metadata.notes).toBe('my stage-2 note');
	});

	it('P2: a late 0-sample row deleted on stage 2 stays deleted at the next open', async () => {
		const { t } = await flipped(4);
		await olderBuild(async (db) => {
			const s = { ...realShot(311, []), id: 'older-zero' };
			await db.putShots([{ shot: s, details: false, summary: summarize(s) }], summarize);
		});
		const t2 = await reboot(t);
		expect(await t2.client.read('lateIds')).toEqual(['older-zero']);
		const store = await storeOn(t2);
		await store.ready;
		store.purgeTombstone('older-zero');
		await store.flushed();
		expect((await dbRows(t2)).has('older-zero')).toBe(false);
		const t3 = await reboot(t2);
		expect((await dbRows(t3)).has('older-zero')).toBe(false);
	});

	it('P3: a stage-2 edit of a late row survives step 9 filling its series', async () => {
		const { t } = await flipped(4);
		await olderBuild(async (db) => {
			const s = { ...realShot(312, []), id: 'older-fill' };
			await db.putShots([{ shot: s, details: false, summary: summarize(s) }], summarize);
		});
		const t2 = await reboot(t);
		const store = await storeOn(t2);
		await store.ready;
		store.setNotes('older-fill', 'my stage-2 note');
		await store.flushed();
		await olderBuild(async (db) => {
			await db.putShots([{ shot: { ...realShot(312, realSamples(25, 2)), id: 'older-fill' }, details: true }], summarize);
		});
		const t3 = await reboot(t2);
		const row = (await dbRows(t3)).get('older-fill');
		expect(row?.summary.sampleCount).toBe(25);
		expect(row?.metadata.notes).toBe('my stage-2 note');
	});

	it('P4: a shot captured while the flip runs, then deleted in that session, stays deleted at the next open', async () => {
		await seedP3(shots(8));
		let open: () => void = () => {};
		const gate = new Promise<void>((r) => (open = r));
		let t: Tab | null = null;
		const store = new HistoryStore({
			stage2: async () => {
				await gate;
				return t ? stage2Of(t) : null;
			}
		});
		const shot = { ...realShot(77, realSamples(30, 3)), id: 'mid-flip' };
		expect(store.recordCaptured(shot as unknown as Record<string, unknown>)).not.toBeNull();
		// An older build noted it in P3's key.
		expect(addPending(shot as unknown as StoredShot)).toBe(true);
		const choice = await boot();
		t = tabOn(choice);
		await indexReady(t.client);
		open();
		await store.ready;
		await store.flushed();
		expect((await dbRows(t)).has('mid-flip')).toBe(true);
		store.purgeTombstone('mid-flip');
		await store.flushed();
		expect((await dbRows(t)).has('mid-flip')).toBe(false);
		// P3's key still holds it (never written on stage 2).
		expect(localStorage.getItem(PENDING_KEY) ?? '').toContain('mid-flip');
		const again = await storeOn(t);
		await again.ready;
		expect(again.get('mid-flip')).toBeUndefined();
		expect((await dbRows(t)).has('mid-flip')).toBe(false);
	});
});
