/**
 * Containers (#670) through every web library path: save → reload, edit and
 * delete, backup → restore (Replace and Merge), and the core's library.
 */
import { beforeAll, beforeEach, describe, expect, it } from 'vitest';
import { initTestWasm } from '#lib/testing/test-init.js';
import { buildBackupJsonl, webSingletons } from '#lib/backup/index.js';
import { planNow, prepareBackup, runRestore, type WebMode } from '#lib/restore/engine.js';
import { resetTabSafetyForTest } from '#lib/restore/tab-safety.js';
import { getBeanStore } from '#lib/bean/index.js';
import { closeContainers, ContainerShape, UsualScale, type Container } from './container';
import { BeanLibraryStore } from './store.svelte';

const LIBRARY_KEY = 'crema.beans.v1';
const library = getBeanStore();

beforeAll(async () => {
	await initTestWasm();
});

beforeEach(() => {
	library.clearAll();
	localStorage.clear();
	resetTabSafetyForTest();
});

function add(name: string, emptyG: number, shape = ContainerShape.Jug): Container {
	const out = library.addContainer({ name, emptyG, shape });
	if (out.kind !== 'saved') throw new Error(out.details);
	return out.details;
}

/** Restore `jsonl` as the user confirming the plan they were shown. */
async function restore(jsonl: string, mode: WebMode) {
	const prepared = prepareBackup(jsonl, 'b');
	const expected = await planNow(prepared, mode, false, undefined);
	return runRestore(prepared, mode, { expected }, {
		singletons: webSingletons().sink,
		locks: undefined,
		machineWaitMs: 200,
		progressMs: 5
	});
}

describe('the container library', () => {
	it('save → reload keeps a container, with its shape\'s usual scale', () => {
		const jug = add('Example jug', 226);
		const cup = add('Example dosing cup', 42.6, ContainerShape.DoseCup);
		expect([jug.usualScale, cup.usualScale]).toEqual([UsualScale.Cup, UsualScale.Dose]);
		expect(new BeanLibraryStore().containers).toEqual([jug, cup]);
	});

	it('a sheet with no name or no weight is refused, and nothing is stored', () => {
		expect(library.addContainer({ name: ' ', emptyG: 226, shape: ContainerShape.Jug }).kind).toBe('refused');
		expect(library.addContainer({ name: 'Example jug', emptyG: 0, shape: ContainerShape.Jug }).kind).toBe('refused');
		expect(library.allContainers).toEqual([]);
	});

	it('an edit keeps the id; a delete leaves a tombstone', () => {
		const jug = add('Example jug', 226);
		library.editContainer(jug.id, { name: 'Example big jug', emptyG: 288, shape: ContainerShape.Jug, capacityG: 600 });
		expect(library.containers).toMatchObject([{ id: jug.id, name: 'Example big jug', emptyG: 288, capacityG: 600 }]);
		library.deleteContainer(jug.id);
		expect(library.containers).toEqual([]);
		expect(new BeanLibraryStore().allContainers).toMatchObject([{ id: jug.id, deletedAt: expect.any(Number) }]);
		expect(library.editContainer(jug.id, { name: 'x', emptyG: 1, shape: ContainerShape.Jug })).toBeNull();
	});

	it('a library from before containers loads, and a row that can\'t be one is kept aside', () => {
		localStorage.setItem(LIBRARY_KEY, JSON.stringify({ schemaVersion: 1, beans: [], roasters: [] }));
		expect(new BeanLibraryStore().allContainers).toEqual([]);
		localStorage.setItem(
			LIBRARY_KEY,
			JSON.stringify({ schemaVersion: 1, beans: [], roasters: [], containers: [{ id: 'container:x', name: '' }] })
		);
		expect(new BeanLibraryStore().allContainers).toEqual([]);
		expect(localStorage.getItem(`${LIBRARY_KEY}.skipped`)).toContain('container:x');
	});

	it('two containers within tolerance are close; a deleted one isn\'t', () => {
		const a = add('Example cup A', 42.6, ContainerShape.DoseCup);
		const b = add('Example cup B', 43, ContainerShape.DoseCup);
		expect(closeContainers(a, library.allContainers)).toEqual([b]);
		library.deleteContainer(b.id);
		expect(closeContainers(a, library.allContainers)).toEqual([]);
	});
});

describe('containers in backups', () => {
	it('backup → Replace on an emptied device brings them back, tombstones too', async () => {
		const jug = add('Example jug', 226);
		const gone = add('Example mug', 310, ContainerShape.Mug);
		library.deleteContainer(gone.id);
		const before = [...library.allContainers];
		const { jsonl } = (await buildBackupJsonl())!;
		expect(JSON.parse(jsonl.split('\n')[0]).containerCount).toBe(2);
		library.clearAll();
		expect((await restore(jsonl, 'wipe')).kind).toBe('done');
		expect([...library.allContainers].sort((x, y) => x.id.localeCompare(y.id))).toEqual(
			before.sort((x, y) => x.id.localeCompare(y.id))
		);
		expect(library.containers.map((c) => c.id)).toEqual([jug.id]);
	});

	it('a Replace takes away a container the backup doesn\'t have', async () => {
		const jug = add('Example jug', 226);
		const { jsonl } = (await buildBackupJsonl())!;
		add('Example mug', 310, ContainerShape.Mug);
		expect((await restore(jsonl, 'wipe')).kind).toBe('done');
		expect(library.containers.map((c) => c.id)).toEqual([jug.id]);
	});

	it('a Merge keeps a container deleted here deleted', async () => {
		const jug = add('Example jug', 226);
		const { jsonl } = (await buildBackupJsonl())!;
		library.deleteContainer(jug.id);
		expect((await restore(jsonl, 'merge')).kind).toBe('done');
		expect(library.containers).toEqual([]);
		expect(library.allContainers).toHaveLength(1);
	});

	it('a Merge adds the backup\'s containers beside this device\'s', async () => {
		const jug = add('Example jug', 226);
		const { jsonl } = (await buildBackupJsonl())!;
		library.clearAll();
		const mug = add('Example mug', 310, ContainerShape.Mug);
		expect((await restore(jsonl, 'merge')).kind).toBe('done');
		expect(library.containers.map((c) => c.id).sort()).toEqual([jug.id, mug.id].sort());
	});
});
