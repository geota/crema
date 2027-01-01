/**
 * A Worker that dies after a write lands and before it says so: the next one
 * answers the same write `alreadyApplied` and posts no notice. The page must
 * take those rows before it writes one of them again. Through the real client,
 * owner and history file, with one page.
 */
import { afterEach, beforeAll, beforeEach, expect, test, vi } from 'vitest';
import { RECIPE_CAPTURE_LOCK } from '#lib/history-db/recipe-capture.js';
import { Env, openTab } from '#lib/history-db/test-kit.js';
import { freshFile, memoryDetails, memoryDisk } from '#lib/history-source/sqlite-kit.js';
import { advance, drive } from '#lib/state/local-recipe-kit.js';
import { initTestWasm } from '#lib/testing/test-init.js';
import { detailsOf, rowOf } from './history-db.js';
import { freshStorage } from './idb-test-kit.js';
import type { StoredShot } from './model.js';
import { HistoryStore } from './store.svelte.js';
import { summarize } from './summary.js';

beforeAll(initTestWasm);
beforeEach(() => vi.useFakeTimers());
afterEach(() => {
	vi.restoreAllMocks();
	vi.useRealTimers();
});

const shot = (id: string, notes = 'Sweet') =>
	({
		formatVersion: 3,
		id,
		profileName: 'Example profile',
		completedAt: 1_700_000_000_000,
		metadata: { notes, rating: 4, dose: 18, yieldOut: 36 },
		record: { duration: 29_400, samples: [{ elapsed: 0, sample: { groupPressure: 9 } }] },
		tags: []
	}) as unknown as StoredShot;
/** As a recipe's shot is stored: whole, its curve in the row. */
const inline = (id: string, notes?: string) => ({ rowJson: JSON.stringify(shot(id, notes)) });
const light = (id: string, notes?: string) => ({ rowJson: JSON.stringify(rowOf(shot(id, notes), summarize(shot(id, notes)))) });

const edits = () =>
	Array.from({ length: localStorage.length }, (_, i) => localStorage.key(i)!).filter((k) => k.startsWith('crema.history.sqlite.edit.'));

async function setup() {
	const disk = memoryDisk();
	const env = new Env({ engine: (ctx) => disk.engine(ctx), onKill: (ctx) => disk.kill(ctx) });
	const file = freshFile();
	await drive(disk.plant(file));
	const full = { on: false };
	const details = memoryDetails({ fault: (at) => full.on && at === 'details:put' });
	await details.put(['shot:1', 'shot:2', 'shot:3'].map((id) => detailsOf(shot(id))), 'keep');
	freshStorage();
	const tab = openTab(env, {
		stage: 2,
		expect: { role: 'authority', file, generation: 0 },
		target: { pool: 'db', generation: 0, file, role: 'authority', create: false, journal: 'truncate' }
	}, { storage: localStorage });
	await drive(tab.client.write({ kind: 'upsert', rows: [light('shot:1'), light('shot:2'), inline('shot:3')] }));
	const store = new HistoryStore({ stage2: async () => ({ client: tab.client, details, storage: localStorage }) });
	await drive(store.whenReady());
	await advance(500);
	/** The next write lands, and its Worker dies before it can say so. */
	const dieOnWrite = () => {
		const died = { yet: false };
		env.bus.route = (m) => {
			if ((m as { t?: string }).t !== 'change' || died.yet) return undefined;
			died.yet = true;
			env.workerOf(tab.ctx)!.crash();
			return 'drop';
		};
		return died;
	};
	const until = async (ok: () => boolean) => {
		for (let i = 0; i < 2000 && !ok(); i++) await advance(5);
		expect(ok()).toBe(true);
	};
	const row = async (id: string) => {
		const [r] = await drive(tab.client.read<{ rowJson: string }[]>('get', [id]));
		return r ? (JSON.parse(r.rowJson) as StoredShot) : null;
	};
	return { env, tab, store, details, full, dieOnWrite, until, row };
}

test.each(['shot:1', 'shot:3'])('a restore whose notice is lost shows, and an edit after it keeps what it restored (%s)', async (id) => {
	const { tab, store, dieOnWrite, row } = await setup();
	const died = dieOnWrite();
	const make = id === 'shot:3' ? inline : light;
	expect(await drive(tab.client.write({ kind: 'restore', rows: [make(id, 'From the backup')] }))).toMatchObject({ outcome: 'alreadyApplied' });
	expect(died.yet).toBe(true);
	await advance(5000);
	expect(store.get(id)!.metadata.notes).toBe('From the backup');
	store.setRating(id, 5);
	await advance(5000);
	expect((await row(id))!.metadata).toMatchObject({ notes: 'From the backup', rating: 5 });
	tab.close();
});

test.each(['shot:1', 'shot:3'])('an edit made before the new Worker’s rows are read carries no old field (%s)', async (id) => {
	const { tab, store, dieOnWrite, until, row } = await setup();
	dieOnWrite();
	const make = id === 'shot:3' ? inline : light;
	const write = tab.client.write({ kind: 'restore', rows: [make(id, 'From the backup')] });
	await until(() => !tab.client.status.ownerHere);
	store.setRating(id, 5);
	await drive(write);
	await advance(5000);
	expect(store.get(id)!.metadata).toMatchObject({ notes: 'From the backup', rating: 5 });
	expect((await row(id))!.metadata).toMatchObject({ notes: 'From the backup', rating: 5 });
	expect(store.hasUnsaved).toBe(false);
	tab.close();
});

test('an edit on its way to be written when the Worker dies carries no old field', async () => {
	const { tab, store, dieOnWrite, row } = await setup();
	dieOnWrite();
	const write = tab.client.write({ kind: 'restore', rows: [inline('shot:3', 'From the backup')] });
	// A whole row's edit reads the row first: that read goes to the next Worker.
	store.setRating('shot:3', 5);
	await drive(write);
	await advance(10_000);
	expect((await row('shot:3'))!.metadata).toMatchObject({ notes: 'From the backup', rating: 5 });
	tab.close();
});

test('a new Worker’s own notice doesn’t hide the one that was lost', async () => {
	const { tab, store, dieOnWrite } = await setup();
	dieOnWrite();
	const lost = tab.client.write({ kind: 'restore', rows: [light('shot:1', 'From the backup')] });
	const next = tab.client.write({ kind: 'restore', rows: [light('shot:2', 'The next batch')] });
	await drive(Promise.all([lost, next]));
	await advance(5000);
	expect(['shot:1', 'shot:2'].map((id) => store.get(id)!.metadata.notes)).toEqual(['From the backup', 'The next batch']);
	tab.close();
});

test('a mark whose notice is lost shows', async () => {
	const { tab, store, dieOnWrite } = await setup();
	await drive(tab.client.write({ kind: 'upsert', rows: [{ rowJson: JSON.stringify({ ...shot('shot:3'), profileId: 'p1' }) }] }));
	const died = dieOnWrite();
	await drive(tab.client.write({ kind: 'markToMatch', shotId: 'shot:3', on: true }));
	expect(died.yet).toBe(true);
	await advance(5000);
	expect([...store.matchMarks]).toEqual(['shot:3']);
	expect(store.get('shot:3')!.pinned).toBe(true);
	tab.close();
});

test('a write of the page’s own that lands after it doesn’t hide it either', async () => {
	const { tab, store, dieOnWrite, row } = await setup();
	dieOnWrite();
	const lost = tab.client.write({ kind: 'restore', rows: [light('shot:1', 'From the backup')] });
	store.setRating('shot:2', 5);
	await drive(lost);
	await advance(5000);
	expect(store.get('shot:1')!.metadata.notes).toBe('From the backup');
	expect((await row('shot:2'))!.metadata.rating).toBe(5);
	tab.close();
});

test('a restore’s delete whose notice is lost stays deleted, even under an edit', async () => {
	const { tab, store, dieOnWrite, until, row } = await setup();
	dieOnWrite();
	const write = tab.client.write({ kind: 'delete', ids: ['shot:1', 'shot:2'] });
	await until(() => !tab.client.status.ownerHere);
	store.setRating('shot:1', 5);
	await drive(write);
	await advance(5000);
	expect(['shot:1', 'shot:2', 'shot:3'].map((id) => !!store.get(id))).toEqual([false, false, true]);
	expect([await row('shot:1'), await row('shot:2')]).toEqual([null, null]);
	expect(edits()).toEqual([]);
	tab.close();
});

test.each(['restore', 'delete'] as const)('a curve still to be saved doesn’t bring back what a lost %s changed', async (kind) => {
	const { tab, store, details, full, dieOnWrite, row } = await setup();
	full.on = true;
	store.recordCaptured(shot('shot:6') as unknown as Record<string, unknown>);
	await advance(500);
	expect(store.unsavedShots).toEqual(['shot:6']);
	expect((await row('shot:6'))!.metadata.notes).toBe('Sweet');
	const died = dieOnWrite();
	await drive(tab.client.write(kind === 'delete' ? { kind, ids: ['shot:6'] } : { kind, rows: [light('shot:6', 'From the backup')] }));
	expect(died.yet).toBe(true);
	full.on = false;
	await advance(5000);
	store.setRating('shot:6', 5);
	await advance(5000);
	if (kind === 'delete') expect([store.get('shot:6'), await row('shot:6')]).toEqual([undefined, null]);
	else {
		expect((await row('shot:6'))!.metadata).toMatchObject({ notes: 'From the backup', rating: 5 });
		expect(details.map.get('shot:6')!.samples).toHaveLength(1);
	}
	tab.close();
});

test('a row the core wrote, whose notice is lost, shows', async () => {
	const { env, tab, store, dieOnWrite } = await setup();
	void env.locks.forCtx(tab.ctx).request(RECIPE_CAPTURE_LOCK, { mode: 'exclusive' }, () => new Promise(() => {}));
	await advance(10);
	dieOnWrite();
	await expect(drive(tab.client.once('recipeUnownedRow', { rowJson: inline('shot:4').rowJson }))).rejects.toMatchObject({ code: 'ownerChanged' });
	await advance(5000);
	expect(store.get('shot:4')?.metadata.notes).toBe('Sweet');
	tab.close();
});

test('a new shot is written, curve and all, though the rows can’t be read again, and an old one’s edit waits', async () => {
	const { env, tab, store, details, row } = await setup();
	const read = tab.client.read.bind(tab.client);
	const failing = vi.spyOn(tab.client, 'read').mockImplementation(((name: never, arg: never) =>
		name === 'writeSeq' ? Promise.reject(new Error('busy')) : read(name, arg)) as never);
	env.workerOf(tab.ctx)!.crash();
	await advance(20);
	store.setRating('shot:1', 5);
	store.recordCaptured(shot('shot:5') as unknown as Record<string, unknown>);
	await advance(10_000);
	expect(await row('shot:5')).not.toBeNull();
	expect(details.map.get('shot:5')?.samples).toHaveLength(1);
	expect(store.unsavedShots).toEqual([]);
	expect((await row('shot:1'))!.metadata.rating).toBe(4);
	expect(edits()).toHaveLength(1);
	failing.mockRestore();
	await advance(60_000);
	expect((await row('shot:1'))!.metadata.rating).toBe(5);
	expect(store.hasUnsaved).toBe(false);
	tab.close();
});
