/** A recipe run's record, read back through the real history file (#863). */
import { expect, test } from 'vitest';
import { Env, openTab } from '#lib/history-db/test-kit.js';
import { freshStorage } from './idb-test-kit.js';
import { freshFile, memoryDetails, memoryDisk } from '#lib/history-source/sqlite-kit.js';
import { getHistoryStore } from './store.svelte.js';

test('loadRun reads a stored run whole, and null for one that is not there', async () => {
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
	const run = { id: 'run:1', recipeId: 'recipe:example', updatedAt: 1, parts: [{ shotId: 'shot:1' }], later: { kept: true } };
	await tab.client.write({ kind: 'mergeRuns', records: [JSON.stringify(run), '{"id":"run:odd","updatedAt":1}'] });
	const store = getHistoryStore();
	await store.whenReady();
	expect(await store.loadRun('run:1')).toEqual(run);
	expect(await store.loadRun('run:odd')).toBeNull();
	expect(await store.loadRun('run:none')).toBeNull();
	expect(await store.loadRuns(['run:none', 'run:odd', 'run:1'])).toEqual([run]);
});
