/** "Not part of a recipe" and its Undo (#1225), through the real history file. */
import { beforeAll, expect, test, vi } from 'vitest';
import { Env, openTab } from '#lib/history-db/test-kit.js';
import { initTestWasm } from '#lib/testing/test-init.js';
import { freshStorage } from './idb-test-kit.js';
import { freshFile, memoryDetails, memoryDisk } from '#lib/history-source/sqlite-kit.js';
import type { RunRecordJson } from '#lib/brew/recipe-doc.js';
import type { StoredShot } from './model.js';
import { runSection } from './run-detail.js';
import { p3RowsOf } from './p3-rows.js';
import { HistoryStore } from './store.svelte.js';

beforeAll(initTestWasm);

const T = 1_700_000_000_000;
const SHOT = 'shot:1';
const RUN = 'run:1';
const run = {
	id: RUN,
	recipeId: 'recipe:example',
	recipeName: 'Flat white',
	recipe: {
		v: 1, id: 'recipe:example', name: 'Flat white', createdAt: T, updatedAt: T,
		steps: [{ id: 's_shot0001', kind: 'shot', profile: { type: 'profile', id: 'p-1', name: 'Example profile' } }, { id: 's_steam001', kind: 'steam', milkG: 130 }]
	},
	startedAt: T,
	endedAt: T + 190_000,
	updatedAt: T + 190_000,
	status: 'complete',
	endReason: 'done',
	parts: [
		{ kind: 'shot', stepId: 's_shot0001', status: 'done', shotId: SHOT },
		{ kind: 'steam', stepId: 's_steam001', status: 'done', weighedG: 130, ranS: 33 }
	]
} as unknown as RunRecordJson;
const row = {
	formatVersion: 3,
	id: SHOT,
	profileName: 'Example profile',
	completedAt: T + 60_000,
	metadata: { notes: 'Sweet', rating: 4, dose: 18, yieldOut: 36 },
	record: { duration: 29_400, samples: [] },
	recipeName: 'Flat white',
	run: { runId: RUN, stepId: 's_shot0001', stepNo: 1, stepCount: 2 },
	tags: []
} as unknown as StoredShot;

async function setup() {
	const disk = memoryDisk();
	const env = new Env({ engine: (ctx) => disk.engine(ctx), onKill: (ctx) => disk.kill(ctx) });
	const file = freshFile();
	await disk.plant(file);
	const tab = openTab(env, {
		stage: 2,
		expect: { role: 'authority', file, generation: 0 },
		target: { pool: 'db', generation: 0, file, role: 'authority', create: false, journal: 'truncate' }
	});
	freshStorage({ stage2: async () => ({ client: tab.client, details: memoryDetails(), storage: localStorage }) });
	await tab.client.write({ kind: 'mergeRuns', records: [JSON.stringify(run)] });
	await tab.client.write({ kind: 'upsert', rows: [{ rowJson: JSON.stringify(row) }] });
	const store = new HistoryStore();
	await store.whenReady();
	return { store, client: tab.client };
}
const stored = async (client: Awaited<ReturnType<typeof setup>>['client'], id: string) =>
	JSON.parse((await client.read<{ rowJson: string }[]>('get', [id]))[0].rowJson) as StoredShot;
const out = { kind: 'detachFromRun', shotId: SHOT } as const;
const back = { kind: 'reattachToRun', runId: RUN, shotId: SHOT } as const;

test('the shot leaves its recipe and the rest of the run stays listed; Undo puts both back', async () => {
	const { store, client } = await setup();
	const said = runSection((await store.loadRun(RUN))!, (id) => store.get(id), null)!.parts[0].takeOut;
	expect(said).toBe('Removed from Flat white · the steam stays in the run');

	// The page reads its runs again on the client's notice.
	const heard: string[] = [];
	client.onChange((c) => heard.push(...c.upserted));
	await store.editRun(out);
	await vi.waitFor(() => expect(heard).toContain(SHOT));
	const shot = store.get(SHOT)!;
	expect([shot.run, shot.recipeName, shot.profileName]).toEqual([undefined, undefined, 'Example profile']);
	expect(shot.metadata).toMatchObject({ notes: 'Sweet', rating: 4 });
	const left = p3RowsOf(store).live.filter((s) => s.runOnly);
	expect(left.map((s) => s.run?.runId)).toEqual([RUN]);
	// Nothing of the run offers to take out a shot that is out.
	const view = runSection((await store.loadRun(RUN))!, (id) => store.get(id), null)!;
	expect(view.parts.map((p) => p.takeOut ?? null)).toEqual([null, null]);

	await store.editRun(back);
	expect(store.get(SHOT)).toMatchObject({ run: row.run, recipeName: 'Flat white' });
	expect(p3RowsOf(store).live.map((s) => s.id)).toEqual([SHOT]);
	expect(await store.loadRun(RUN)).toMatchObject({ status: 'complete', parts: run.parts });
});

test('an edit made just before, or while the shot is out, is kept', async () => {
	const { store, client } = await setup();
	store.setNotes(SHOT, 'Sweet, a little thin');
	await store.editRun(out);
	expect(await stored(client, SHOT)).toMatchObject({ metadata: { notes: 'Sweet, a little thin' } });
	store.setRating(SHOT, 5);
	await store.editRun(back);
	expect(store.get(SHOT)).toMatchObject({ run: row.run, metadata: { notes: 'Sweet, a little thin', rating: 5 } });
	expect(await stored(client, SHOT)).toMatchObject({ run: row.run, metadata: { rating: 5 } });
});

test('a refused change throws and changes neither the shot nor the run', async () => {
	const { store, client } = await setup();
	await expect(store.editRun(back)).rejects.toMatchObject({ code: 'refused' });
	expect(await store.loadRun(RUN)).toEqual(run);
	await store.editRun(out);
	await expect(store.editRun(out)).rejects.toMatchObject({ code: 'refused' });
	const [shot, record] = [await stored(client, SHOT), await store.loadRun(RUN)];
	store.delete(SHOT);
	await expect(store.editRun(back)).rejects.toMatchObject({ code: 'refused' });
	expect(await store.loadRun(RUN)).toEqual(record);
	expect(shot.run).toBeUndefined();
});

test('never during a restore', async () => {
	const { store } = await setup();
	const resume = store.pauseDeletes();
	await expect(store.editRun(out)).rejects.toThrow('can’t be changed now');
	expect(store.get(SHOT)!.run).toEqual(row.run);
	resume();
	await store.editRun(out);
	expect(store.get(SHOT)!.run).toBeUndefined();
});
