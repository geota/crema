/**
 * An edit of a stored shot made while a recipe change waits to be written
 * (#1315): it shows at once, outlives a reload, and is written once the
 * change has landed. Through the real owner gate and history file.
 */
import { afterEach, beforeAll, beforeEach, expect, test, vi } from 'vitest';
import { watchRecipeChanges } from '#lib/history-db/recipe-capture.js';
import { Env, openTab, type Tab } from '#lib/history-db/test-kit.js';
import { freshFile, memoryDetails, memoryDisk } from '#lib/history-source/sqlite-kit.js';
import { advance, drive } from '#lib/state/local-recipe-kit.js';
import { initTestWasm } from '#lib/testing/test-init.js';
import { freshStorage } from './idb-test-kit.js';
import type { StoredShot } from './model.js';
import { HistoryStore } from './store.svelte.js';

beforeAll(initTestWasm);
beforeEach(() => vi.useFakeTimers());
afterEach(() => {
	watchRecipeChanges(null);
	vi.restoreAllMocks();
	vi.useRealTimers();
});

const T = 1_700_000_000_000;
const row = (id: string) =>
	({
		formatVersion: 3,
		id,
		profileName: 'Example profile',
		completedAt: T,
		metadata: { notes: 'Sweet', rating: 4, dose: 18, yieldOut: 36 },
		record: { duration: 29_400, samples: [] },
		tags: []
	}) as unknown as StoredShot;

interface Page {
	store: HistoryStore;
	tab: Tab;
	/** The page dies: nothing it does after reaches storage. */
	kill(): void;
}

async function setup() {
	const disk = memoryDisk();
	/** The recipe changes still to be written, as the owner reads them. */
	const inbox: string[] = [];
	const env = new Env({ engine: (ctx) => disk.engine(ctx), onKill: (ctx) => disk.kill(ctx), recipeInbox: async () => inbox });
	const file = freshFile();
	await drive(disk.plant(file));
	const details = memoryDetails();
	const full = { on: false };
	freshStorage();
	const open = async (): Promise<Page> => {
		let dead = false;
		const storage = {
			get length() { return localStorage.length; },
			key: (i: number) => localStorage.key(i),
			getItem: (k: string) => localStorage.getItem(k),
			setItem: (k: string, v: string) => {
				if (full.on) throw new DOMException('full', 'QuotaExceededError');
				if (!dead) localStorage.setItem(k, v);
			},
			removeItem: (k: string) => { if (!dead) localStorage.removeItem(k); }
		};
		const tab = openTab(env, {
			stage: 2,
			expect: { role: 'authority', file, generation: 0 },
			target: { pool: 'db', generation: 0, file, role: 'authority', create: false, journal: 'truncate' }
		}, { storage });
		const store = new HistoryStore({ stage2: async () => ({ client: tab.client, details, storage }) });
		await drive(store.whenReady());
		return { store, tab, kill: () => { dead = true; tab.close(); } };
	};
	const first = await open();
	await drive(first.tab.client.write({ kind: 'upsert', rows: ['shot:1', 'shot:2'].map((id) => ({ rowJson: JSON.stringify(row(id)) })) }));
	await advance(50);
	expect(first.store.get('shot:1')).toBeTruthy();
	const stored = async (p: Page, id = 'shot:1') =>
		JSON.parse((await drive(p.tab.client.read<{ rowJson: string }[]>('get', [id])))[0].rowJson) as StoredShot;
	return { inbox, open, first, stored, full };
}
const keys = () =>
	Array.from({ length: localStorage.length }, (_, i) => localStorage.key(i)!)
		.filter((k) => k.startsWith('crema.history.sqlite.'))
		.sort();

test('an edit behind a recipe change outlives a reload, still failing at the next start, and is written once it lands', async () => {
	const { inbox, open, first, stored } = await setup();
	inbox.push('entry');
	first.store.setNotes('shot:1', 'Sweet, a little thin');
	first.store.setRating('shot:1', 5);
	expect(first.store.get('shot:1')!.metadata.rating).toBe(5);
	await advance(1000);
	expect(keys()).toEqual(['crema.history.sqlite.edit.shot:1']);
	first.kill();

	const next = await open();
	expect(next.store.get('shot:1')!.metadata).toMatchObject({ notes: 'Sweet, a little thin', rating: 5 });
	await advance(90_000);
	expect((await stored(next)).metadata).toMatchObject({ notes: 'Sweet', rating: 4 });
	expect(next.store.unsavedShots).toEqual([]);
	expect(next.store.hasUnsaved).toBe(false);

	inbox.length = 0;
	await advance(40_000);
	expect((await stored(next)).metadata).toMatchObject({ notes: 'Sweet, a little thin', rating: 5 });
	expect(keys()).toEqual([]);
	next.kill();
});

/** This page's own recipe app has a change to write: the store doesn't even ask. */
const ownChange = () => watchRecipeChanges({ holdsChanges: true, waits: true });

test('on the recipe page it is kept before anything is sent, and written soon after the change is in', async () => {
	const { first, stored } = await setup();
	const write = vi.spyOn(first.tab.client, 'write');
	ownChange();
	first.store.setNotes('shot:1', 'Sweet, a little thin');
	expect(keys()).toEqual(['crema.history.sqlite.edit.shot:1']);
	await advance(5000);
	expect(write).not.toHaveBeenCalled();
	watchRecipeChanges(null);
	await advance(1500);
	expect((await stored(first)).metadata.notes).toBe('Sweet, a little thin');
	expect(keys()).toEqual([]);
	expect(first.store.hasUnsaved).toBe(false);
	first.kill();
});

test('what lands on the same shot meanwhile stays, on the open page and after a reload', async () => {
	const { open, first, stored } = await setup();
	const land = (p: Page, extra: object) => drive(p.tab.client.write({ kind: 'upsert', rows: [{ rowJson: JSON.stringify({ ...row('shot:1'), ...extra }) }] }));
	ownChange();
	first.store.setRating('shot:1', 5);
	await land(first, { recipeName: 'Flat white' });
	await advance(100);
	expect(first.store.get('shot:1')).toMatchObject({ recipeName: 'Flat white', metadata: { rating: 5 } });
	await land(first, { recipeName: 'Flat white', bagDebit: 18 });
	first.kill();

	watchRecipeChanges(null);
	const next = await open();
	await advance(1500);
	expect(await stored(next)).toMatchObject({ recipeName: 'Flat white', bagDebit: 18, metadata: { rating: 5 } });
	expect(keys()).toEqual([]);
	next.kill();
});

test('an edit the journal can’t take is said to be unsaved, until it is written', async () => {
	const { first, stored, full } = await setup();
	ownChange();
	full.on = true;
	first.store.setRating('shot:1', 5);
	expect(first.store.unsavedShots).toEqual(['shot:1']);
	expect(first.store.hasUnsaved).toBe(true);
	watchRecipeChanges(null);
	await advance(1500);
	expect((await stored(first)).metadata.rating).toBe(5);
	expect(first.store.unsavedShots).toEqual([]);
	expect(first.store.hasUnsaved).toBe(false);
	first.kill();
});

test('undoing the edit, or deleting the shot, takes its entry away', async () => {
	const { first } = await setup();
	ownChange();
	first.store.setRating('shot:1', 5);
	first.store.setRating('shot:2', 5);
	expect(keys()).toHaveLength(2);
	first.store.setRating('shot:1', 4);
	expect(keys()).toEqual(['crema.history.sqlite.edit.shot:2']);
	first.store.purgeTombstone('shot:2');
	expect(keys()).toEqual([]);
	first.kill();
});

test('an edit left by a page before is written even when its entry can’t be read again', async () => {
	const { inbox, open, first, stored } = await setup();
	inbox.push('entry');
	first.store.setNotes('shot:1', 'Sweet, a little thin');
	await advance(1000);
	first.kill();
	inbox.length = 0;
	const get = localStorage.getItem.bind(localStorage);
	let reads = 0;
	const unreadable = vi.spyOn(localStorage, 'getItem').mockImplementation((k) => {
		if (k.startsWith('crema.history.sqlite.edit.') && ++reads > 1) throw new DOMException('no', 'SecurityError');
		return get(k);
	});
	const next = await open();
	await advance(60_000);
	expect(next.store.get('shot:1')!.metadata.notes).toBe('Sweet, a little thin');
	expect((await stored(next)).metadata.notes).toBe('Sweet, a little thin');
	expect(reads).toBeGreaterThan(1);
	unreadable.mockRestore();
	next.kill();
});
