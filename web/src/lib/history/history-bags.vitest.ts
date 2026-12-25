/**
 * Bags' weights in history.db and their copy in the library (X70), for every
 * shot that isn't a recipe's: through the real client, owner and history file.
 * A recipe's are in `recipe-capture.vitest.ts`.
 */
import { afterEach, beforeAll, beforeEach, expect, test, vi } from 'vitest';
import { blankBean } from '#lib/bean/model.js';
import { BeanLibraryStore } from '#lib/bean/store.svelte.js';
import type { WaitingDebit } from '#lib/history-db/protocol.js';
import { pendingKey } from '#lib/history-db/pending.js';
import { Env, openTab, type Tab } from '#lib/history-db/test-kit.js';
import { freshFile, memoryDetails, memoryDisk } from '#lib/history-source/sqlite-kit.js';
import { SqliteSource } from '#lib/history-source/sqlite.js';
import { advance, drive } from '#lib/state/local-recipe-kit.js';
import { createRecipeInbox, createRecipeRefused } from '#lib/history-db/recipe-capture.js';
import { initTestWasm } from '#lib/testing/test-init.js';
import { CremaBridge } from '#lib/wasm/de1_wasm.js';
import { HistoryBags, bagsSettable, setBags } from './history-bags.js';
import { RecipeCaptureCoordinator } from './recipe-capture.js';
import { freshStorage } from './idb-test-kit.js';
import type { StoredShot } from './model.js';
import { saveShotEdits } from './shot-edits.js';
import { HistoryStore, type ManualBrewInput } from './store.svelte.js';
import { summarize } from './summary.js';

beforeAll(initTestWasm);
beforeEach(() => vi.useFakeTimers());
afterEach(() => {
	vi.restoreAllMocks();
	vi.useRealTimers();
});

const LIBRARY = 'crema.beans.v1';
const bean = (id: string, remaining: number) => ({ ...blankBean(id), name: `Bag ${id}`, bagSize: 100, remaining });
const shot = (id: string, dose: number | null = 18, bag = 'a') => ({
	formatVersion: 3,
	id,
	profileName: 'Example profile',
	completedAt: 1_700_000_000_000,
	metadata: { dose },
	bean: { beanId: bag, name: `Bag ${bag}`, tags: [] },
	record: { duration: 29_400, samples: [{ elapsed: 0, sample: { groupPressure: 9 } }] },
	tags: []
}) as unknown as StoredShot;
const NEW = { kind: 'new', doseG: null } as const;
const captured = (s: StoredShot) => s as unknown as Record<string, unknown>;

const BREW: ManualBrewInput = {
	method: 'v60', completedAt: 1_700_000_000_000, bean: shot('x').bean!, dose: 18, waterG: null, yieldOut: null,
	grinderSetting: null, brewTempC: null, durationMs: null, rating: null, notes: null, nextPlan: null
};

interface Page {
	store: HistoryStore;
	library: BeanLibraryStore;
	bags: HistoryBags;
	tab: Tab;
	/** The page dies: nothing it does after reaches storage. */
	kill(): void;
}

async function setup() {
	const disk = memoryDisk();
	/** Recipe changes another page left: while there is one, no ordinary write goes. */
	const inbox: string[] = [];
	const env = new Env({ engine: (ctx) => disk.engine(ctx), onKill: (ctx) => disk.kill(ctx), recipeInbox: async () => inbox });
	const file = freshFile();
	await drive(disk.plant(file));
	const details = memoryDetails();
	freshStorage();
	localStorage.setItem(LIBRARY, JSON.stringify({ schemaVersion: 1, beans: [bean('a', 100), bean('b', 50)], roasters: [] }));
	/** Keys that can't be written: a full localStorage. */
	const full = { of: (_key: string): boolean => false };
	/** After each write and removal a page makes in the journal. */
	const journal = { after: (_key: string) => {} };
	const set = localStorage.setItem.bind(localStorage);
	vi.spyOn(localStorage, 'setItem').mockImplementation((k, v) => {
		if (full.of(k)) throw new DOMException('full', 'QuotaExceededError');
		set(k, v);
	});
	const openStore = async () => {
		let dead = false;
		const storage = {
			get length() { return localStorage.length; },
			key: (i: number) => localStorage.key(i),
			getItem: (k: string) => localStorage.getItem(k),
			setItem: (k: string, v: string) => { if (!dead) { localStorage.setItem(k, v); journal.after(k); } },
			removeItem: (k: string) => { if (!dead) { localStorage.removeItem(k); journal.after(k); } }
		};
		const tab = openTab(env, {
			stage: 2,
			expect: { role: 'authority', file, generation: 0 },
			target: { pool: 'db', generation: 0, file, role: 'authority', create: false, journal: 'truncate' }
		}, { storage });
		const store = new HistoryStore({ stage2: async () => ({ client: tab.client, details, storage }) });
		await drive(store.whenReady());
		return { tab, store, die: () => { dead = true; } };
	};
	const open = async (waiting: WaitingDebit[] = [], reconcile = true): Promise<Page> => {
		const { tab, store, die } = await openStore();
		const library = new BeanLibraryStore();
		const bags = new HistoryBags(tab.client, library, async () => waiting);
		bags.onLog = () => {};
		if (reconcile) await drive(bags.reconcile());
		return { store, library, bags, tab, kill: () => { die(); bags.close(); tab.close(); } };
	};
	const held = async (p: { tab: Tab }, id = 'a') =>
		(await drive(p.tab.client.read<{ bags: { beanId: string; weight: { remaining: number } }[] } | null>('bags')))?.bags.find((b) => b.beanId === id)?.weight.remaining;
	const stored = async (p: { tab: Tab }, id: string) => {
		const [row] = await drive(p.tab.client.read<{ rowJson: string }[]>('get', [id]));
		return row ? JSON.parse(row.rowJson) as StoredShot : null;
	};
	const saved = (id = 'a') => (JSON.parse(localStorage.getItem(LIBRARY)!) as { beans: { id: string; remaining: number }[] }).beans.find((b) => b.id === id)?.remaining;
	/** The bag's weight everywhere it is: history.db, the page, and the library as saved. */
	const weights = async (p: Page, id = 'a') => [await held(p, id), p.library.getBean(id)?.remaining, saved(id)];
	return { env, inbox, details, open, openStore, held, stored, saved, weights, full, journal };
}

test('a brew and what it takes land together, and the library follows', async () => {
	const { open, weights, stored } = await setup();
	const p = await open();
	const emptied = vi.fn();
	p.store.onBagsEmptied = emptied;
	p.store.recordCaptured(captured(shot('shot:1')), NEW);
	await advance(200);
	expect(await weights(p)).toEqual([82, 82, 82]);
	expect(await stored(p, 'shot:1')).toMatchObject({ bagDebit: 18 });
	expect(await stored(p, 'shot:1')).not.toHaveProperty('debitNow');
	expect(emptied).not.toHaveBeenCalled();
	p.store.recordCaptured(captured(shot('shot:2', 90)), NEW);
	await advance(200);
	expect(await stored(p, 'shot:2')).toMatchObject({ bagDebit: 82 });
	expect(await weights(p)).toEqual([0, 0, 0]);
	expect(emptied).toHaveBeenCalledWith(['a']);
	p.kill();
});

test('a brew from before the two agree waits, and is charged once after', async () => {
	const { open, held, weights } = await setup();
	const p = await open([], false);
	p.store.recordCaptured(captured(shot('shot:1')), NEW);
	p.tab.client.addDebit({ shotId: 'shot:2', beanId: 'a', doseG: 10 }).catch(() => {});
	await advance(10);
	await drive(p.bags.reconcile());
	await advance(2_000);
	expect(await held(p)).toBe(72);
	expect(await weights(p)).toEqual([72, 72, 72]);
	p.kill();
});

test('a page killed as a brew ends finds it in the journal at the next start, and charges it once', async () => {
	const { open, weights, stored } = await setup();
	const p = await open();
	p.store.recordCaptured(captured(shot('shot:1')), NEW);
	expect(p.store.takesWaiting).toBe(true);
	await advance(0);
	p.kill();
	for (let i = 0; i < 2; i++) {
		const next = await open();
		await advance(2_000);
		const landed = await stored(next, 'shot:1');
		// Before anything was kept it is lost with its coffee, never one of them.
		expect(await weights(next)).toEqual(landed ? [82, 82, 82] : [100, 100, 100]);
		expect(next.store.takesWaiting).toBe(false);
		next.kill();
	}
});

test('a brew kept in the journal while history is away is charged once, through restarts', async () => {
	const { openStore, open, weights, saved, stored } = await setup();
	(await open()).kill();
	// A page whose history can't be written.
	const away = await openStore();
	away.tab.close();
	const { appendPending, pendingTakes } = await import('#lib/history-db/pending.js');
	appendPending(localStorage, JSON.stringify({ ...shot('shot:1'), debitNow: NEW }));
	appendPending(localStorage, { shotId: 'shot:2', beanId: 'b', doseG: 10 });
	expect(pendingTakes(localStorage)).not.toEqual([]);
	expect(saved()).toBe(100);
	for (let i = 0; i < 2; i++) {
		const p = await open();
		await advance(2_000);
		expect(await weights(p)).toEqual([82, 82, 82]);
		expect(await weights(p, 'b')).toEqual([40, 40, 40]);
		expect(await stored(p, 'shot:1')).toMatchObject({ bagDebit: 18 });
		expect(pendingTakes(localStorage)).toEqual([]);
		p.kill();
	}
});

test('history opened again by a Worker that restarted: the page reconciles by itself', async () => {
	const { open, weights, env } = await setup();
	const p = await open();
	const before = vi.spyOn(p.bags, 'reconcile');
	env.workerOf(p.tab.ctx)!.crash();
	await advance(3_000);
	p.store.recordCaptured(captured(shot('shot:1')), NEW);
	await advance(5_000);
	expect(before).toHaveBeenCalled();
	expect(await weights(p)).toEqual([82, 82, 82]);
	p.kill();
});

test('with localStorage full a brew still lands and is charged once, and the next start shows it', async () => {
	const { open, held, saved, weights, full, stored } = await setup();
	const p = await open();
	full.of = () => true;
	p.store.recordCaptured(captured(shot('shot:1')), NEW);
	await advance(500);
	expect(await stored(p, 'shot:1')).toMatchObject({ bagDebit: 18 });
	expect(await held(p)).toBe(82);
	expect(p.library.getBean('a')?.remaining).toBe(82);
	expect(saved(), 'the copy could not be saved').toBe(100);
	p.kill();
	const again = await open();
	expect([await held(again), again.library.getBean('a')?.remaining, saved()]).toEqual([82, 82, 100]);
	again.kill();
	full.of = () => false;
	const healed = await open();
	expect(await weights(healed)).toEqual([82, 82, 82]);
	healed.kill();
});

test('a new dose and a new bag, saved together, move only the difference', async () => {
	const { open, weights, stored } = await setup();
	const p = await open();
	p.store.recordCaptured(captured(shot('shot:1')), NEW);
	await advance(200);
	const out = { mark: () => {}, visualizer: () => {}, decent: () => {}, bagEmptied: () => {} };
	saveShotEdits('shot:1', { dose: 20, bean: { bean: p.library.getBean('b')!, roaster: null } }, { history: p.store, beans: p.library }, out);
	await advance(500);
	expect(await weights(p)).toEqual([100, 100, 100]);
	expect(await weights(p, 'b')).toEqual([30, 30, 30]);
	expect(await stored(p, 'shot:1')).toMatchObject({ bagDebit: 20, metadata: { dose: 20 } });
	// A note moves nothing.
	p.store.setNotes('shot:1', 'Sweet');
	await advance(500);
	expect(await weights(p, 'b')).toEqual([30, 30, 30]);
	p.kill();
});

test('a shot deleted before it could be stored has still used its coffee, once', async () => {
	const { open, weights, stored } = await setup();
	const p = await open([], false);
	p.store.recordCaptured(captured(shot('shot:1')), NEW);
	await advance(10);
	p.store.delete('shot:1');
	await drive(p.bags.reconcile());
	await advance(2_000);
	expect(await stored(p, 'shot:1')).toBeNull();
	expect(await weights(p)).toEqual([82, 82, 82]);
	// Charged, then deleted: a late write of it, by now on another bag, moves neither.
	await drive(p.tab.client.write({ kind: 'upsert', rows: [{ rowJson: JSON.stringify({ ...shot('shot:1', 18, 'b'), debitNow: { kind: 'edit', doseG: null } }) }] }));
	await advance(500);
	expect(await weights(p)).toEqual([82, 82, 82]);
	expect(await weights(p, 'b')).toEqual([50, 50, 50]);
	p.kill();
});

/** No write of this page goes, and no journal is read in: a shot is only in the journal. Until the returned call. */
function storeAway(p: Page, inbox: string[]): () => void {
	inbox.push('entry');
	const write = vi.spyOn(p.tab.client, 'write').mockRejectedValue(new Error('store down'));
	return () => {
		inbox.length = 0;
		write.mockRestore();
	};
}

test('a shot deleted while it is only in the journal has still used its coffee', async () => {
	const { open, weights, stored, inbox } = await setup();
	const p = await open();
	const back = storeAway(p, inbox);
	p.store.recordCaptured(captured(shot('shot:1')), NEW);
	await advance(500);
	p.store.delete('shot:1');
	await advance(500);
	expect(await stored(p, 'shot:1')).toBeNull();
	back();
	await advance(90_000);
	expect(await stored(p, 'shot:1')).toBeNull();
	expect(await weights(p)).toEqual([82, 82, 82]);
	p.kill();
});

test('a page killed as it deletes a shot that is only in the journal: its coffee is still used', async () => {
	const { open, weights, stored, inbox, journal } = await setup();
	const p = await open();
	const back = storeAway(p, inbox);
	p.store.recordCaptured(captured(shot('shot:1')), NEW);
	await advance(500);
	let steps = 0;
	journal.after = (key) => {
		if (key !== pendingKey('shot:1')) return;
		steps++;
		journal.after = () => {};
		p.kill();
	};
	p.store.delete('shot:1');
	expect(steps, 'killed in the middle of it').toBe(1);
	await advance(500);
	back();
	const next = await open();
	await advance(90_000);
	expect(await stored(next, 'shot:1')).toBeNull();
	expect(await weights(next)).toEqual([82, 82, 82]);
	next.kill();
});

test('a weight typed first after history let its file go is set', async () => {
	const { open, weights } = await setup();
	const p = await open();
	p.tab.client.release();
	await advance(1_000);
	p.tab.client.acquire();
	await advance(1_000);
	expect(await drive(setBags(p.library, () => [{ beanId: 'a', weight: { remaining: 60, bagSize: 100 } }], () => {
		p.library.saveEditedBean({ ...p.library.getBean('a')!, remaining: 60 }, true);
	}, p.store))).toBe('set');
	expect(await weights(p)).toEqual([60, 60, 60]);
	p.kill();
});

test('a dose changed before the shot has landed is the one it takes', async () => {
	const { open, weights, stored, inbox } = await setup();
	const p = await open();
	const back = storeAway(p, inbox);
	p.store.recordCaptured(captured(shot('shot:1')), NEW);
	await advance(500);
	saveShotEdits('shot:1', { dose: 20 }, { history: p.store, beans: p.library }, { mark: () => {}, visualizer: () => {}, decent: () => {}, bagEmptied: () => {} });
	await advance(500);
	expect(await stored(p, 'shot:1')).toBeNull();
	p.kill();
	back();
	const next = await open();
	await advance(2_000);
	expect(await stored(next, 'shot:1')).toMatchObject({ bagDebit: 20 });
	expect(await weights(next)).toEqual([80, 80, 80]);
	next.kill();
});

test('journaled shots found before the two agree: the ones that take wait there, the others land', async () => {
	const { open, held, weights, stored } = await setup();
	(await open()).kill();
	const { appendPending, pendingTakes } = await import('#lib/history-db/pending.js');
	appendPending(localStorage, JSON.stringify({ ...shot('shot:1'), debitNow: NEW }));
	appendPending(localStorage, JSON.stringify(shot('shot:2')));
	const p = await open([], false);
	await advance(2_000);
	expect(await stored(p, 'shot:1')).toBeNull();
	expect(await stored(p, 'shot:2')).toBeTruthy();
	expect(pendingTakes(localStorage)).not.toEqual([]);
	expect(await held(p)).toBe(100);
	await drive(p.bags.reconcile());
	await advance(2_000);
	expect(await stored(p, 'shot:1')).toMatchObject({ bagDebit: 18 });
	expect(pendingTakes(localStorage)).toEqual([]);
	expect(await weights(p)).toEqual([82, 82, 82]);
	p.kill();
});

test('an aborted pull takes its coffee once, its Undo none', async () => {
	const { open, weights, stored } = await setup();
	const p = await open();
	p.store.addDebit({ shotId: 'shot:1', beanId: 'a', doseG: 18 });
	p.store.addDebit({ shotId: 'shot:1', beanId: 'a', doseG: 18 });
	await advance(200);
	expect(await weights(p)).toEqual([82, 82, 82]);
	p.store.recordCaptured(captured(shot('shot:1')), NEW);
	await advance(200);
	expect(await stored(p, 'shot:1')).toMatchObject({ bagDebit: 18 });
	expect(await weights(p)).toEqual([82, 82, 82]);
	p.kill();
});

test('a weight typed while a brew waits isn\'t set, and is once it has landed', async () => {
	const { open, weights, inbox } = await setup();
	const p = await open();
	const typed = () => setBags(p.library, () => [{ beanId: 'a', weight: { remaining: 60, bagSize: 100 } }], () => {
		p.library.saveEditedBean({ ...p.library.getBean('a')!, remaining: 60 }, true);
	}, p.store);
	inbox.push('entry');
	p.store.recordCaptured(captured(shot('shot:1')), NEW);
	expect(await drive(typed())).toBe('waiting');
	expect(await drive(bagsSettable(p.library, p.store))).toBe('waiting');
	expect(p.store.waitingTakes).toBe(1);
	expect(p.library.getBean('a')?.remaining).toBe(100);
	inbox.length = 0;
	await advance(60_000);
	expect(await weights(p)).toEqual([82, 82, 82]);
	expect(await drive(typed())).toBe('set');
	expect(await weights(p)).toEqual([60, 60, 60]);
	p.kill();
});

test('a restore sets every weight, and its rows take nothing', async () => {
	const { open, weights, details, stored } = await setup();
	const p = await open();
	p.store.recordCaptured(captured(shot('shot:1')), NEW);
	await advance(200);
	const backup = { ...shot('shot:2', 20), bagDebit: 20 };
	const beans = [bean('a', 70)];
	expect(await drive(setBags(p.library, () => [{ beanId: 'a', weight: { remaining: 70, bagSize: 100 } }], () => {
		p.library.restoreLibrary(beans, [], false);
	}, p.store, true))).toBe('set');
	const source = new SqliteSource({ db: p.tab.client, details, summarize });
	const plan = { add: ['shot:2'], overwrite: ['shot:1'], revive: [], fill: [], remove: [] };
	const older = { ...shot('shot:1', 30), bagDebit: 12 };
	await drive(source.restoreShots({ plan, backup: [backup, older], backupIds: new Set(['shot:1', 'shot:2']), replace: true } as never));
	await advance(500);
	expect(await stored(p, 'shot:2')).toMatchObject({ bagDebit: 20 });
	expect(await stored(p, 'shot:1'), 'whole, with what it took there').toMatchObject({ bagDebit: 12, metadata: { dose: 30 } });
	expect(await weights(p)).toEqual([70, 70, 70]);
	expect(await weights(p, 'b')).toEqual([undefined, undefined, undefined]);
	p.kill();
});

test('a backup has the weights its shots left', async () => {
	const { open, details } = await setup();
	const p = await open();
	p.store.recordCaptured(captured(shot('shot:1')), NEW);
	await advance(200);
	const out = await drive(new SqliteSource({ db: p.tab.client, details, summarize }).exportShots());
	p.store.recordCaptured(captured(shot('shot:2')), NEW);
	await advance(200);
	expect(out.total).toBe(1);
	expect((await drive(out.bags!()))?.find((b) => b.beanId === 'a')?.weight.remaining).toBe(82);
	await drive(out.close());
	p.kill();
});

test('a page that doesn\'t take in history debits its library, which is right from then on', async () => {
	const { open, weights } = await setup();
	const p = await open();
	p.store.recordCaptured(captured(shot('shot:1')), NEW);
	await advance(200);
	p.kill();
	const library = new BeanLibraryStore();
	library.toggleFavourite('a');
	expect(JSON.parse(localStorage.getItem(LIBRARY)!)).toHaveProperty('bagsId');
	library.debitBean('a', 10);
	expect(JSON.parse(localStorage.getItem(LIBRARY)!)).not.toHaveProperty('bagsId');
	const next = await open();
	expect(await weights(next)).toEqual([72, 72, 72]);
	next.kill();
});

test('a new bag and a deleted one reach history before a brew', async () => {
	const { open, weights, held } = await setup();
	const p = await open();
	p.library.upsertBean(bean('c', 40));
	p.store.recordCaptured(captured(shot('shot:1', 18, 'c')), NEW);
	await advance(200);
	expect(await weights(p, 'c')).toEqual([22, 22, 22]);
	p.library.deleteBean('c');
	await advance(200);
	expect(await held(p, 'c')).toBeUndefined();
	p.library.upsertBean(bean('c', 90));
	await advance(200);
	expect(await weights(p, 'c')).toEqual([90, 90, 90]);
	p.kill();
});

test('what an older version left written but not paid is charged at the first start, once', async () => {
	const { open, weights } = await setup();
	const waiting: WaitingDebit[] = [
		{ shotId: 'shot:1', beanId: 'a', before: 118, grams: 18, written: true },
		{ shotId: 'shot:2', beanId: 'a', before: 100, grams: 15, written: true }
	];
	const p = await open(waiting);
	expect(await weights(p)).toEqual([85, 85, 85]);
	p.kill();
	const next = await open(waiting);
	expect(await weights(next)).toEqual([85, 85, 85]);
	next.kill();
});

test('a brew logged by hand outlives a page that goes right after Save, and takes its dose once', async () => {
	const { open, weights, stored } = await setup();
	const p = await open();
	const { id } = p.store.addManualBrew(BREW, true);
	p.store.setNotes(id, 'Sweet');
	expect(p.store.waitingTakes).toBe(1);
	p.kill();
	for (let i = 0; i < 2; i++) {
		const next = await open();
		await advance(2_000);
		expect(await stored(next, id)).toMatchObject({ bagDebit: 18, brewMethod: 'v60', metadata: { notes: 'Sweet' } });
		expect(await weights(next)).toEqual([82, 82, 82]);
		expect(localStorage.getItem(pendingKey(id))).toBeNull();
		next.kill();
	}
});

test('a brew logged by hand that lands leaves nothing in the journal, nor does one deleted at once', async () => {
	const { open, weights, stored } = await setup();
	const p = await open();
	const brew = () => p.store.addManualBrew(BREW, true).id;
	const kept = brew();
	await advance(500);
	expect(localStorage.getItem(pendingKey(kept))).toBeNull();
	p.store.setNotes(kept, 'Sweet');
	expect(localStorage.getItem(pendingKey(kept)), 'stored: its edits are not journaled as a new row').toBeNull();
	const gone = brew();
	p.store.delete(gone);
	await advance(2_000);
	expect(localStorage.getItem(pendingKey(gone))).toBeNull();
	expect(await stored(p, gone)).toBeNull();
	expect(await weights(p)).toEqual([64, 64, 64]);
	p.kill();
});

// Last: from here the page's ordinary writers need the coordinator's admission.
test('a brew kept in the journal lands at a recipe app\'s start, by itself', async () => {
	const { open, openStore, env, held, stored } = await setup();
	(await open()).kill();
	const { appendPending } = await import('#lib/history-db/pending.js');
	appendPending(localStorage, JSON.stringify({ ...shot('shot:1'), debitNow: NEW }));
	const { tab, store, die } = await openStore();
	vi.stubGlobal('navigator', Object.create(navigator, { locks: { value: env.locks.forCtx(tab.ctx) } }));
	const nothing = { read: async () => null, write: async () => {} };
	let inbox: string | null = null;
	const recipe = new RecipeCaptureCoordinator(
		new CremaBridge(), tab.client, new BeanLibraryStore(),
		createRecipeInbox({ read: async () => inbox, write: async (text) => { inbox = text; } }),
		createRecipeRefused(nothing), { read: async () => null, remove: async () => {} }
	);
	try {
		await drive(recipe.open({ monoMs: Math.floor(performance.now()), wallMs: Date.now() }, () => {}));
		await advance(3_000);
		expect(await stored({ tab }, 'shot:1')).toMatchObject({ bagDebit: 18 });
		expect(await held({ tab })).toBe(82);
		expect(store.takesWaiting).toBe(false);
	} finally {
		await drive(recipe.close());
		vi.unstubAllGlobals();
		die();
		tab.close();
	}
});
