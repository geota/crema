/**
 * The factory reset against the store registry: every store it says the reset
 * removes is gone after one, and every one it says the reset keeps stays.
 */
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { IDBFactory } from 'fake-indexeddb';
import { factoryResetLocalData } from '#lib/security/factory-reset.js';
import { resumeSaverWritesForTest } from '#lib/saver/saver-writes.js';
import { STORES, type StoreEntry } from './registry';

/** A name for `s`: its own, or one key or file under its prefix. */
const sample = (s: StoreEntry): string => (s.prefix ? `${s.name}placeholder` : s.name);

let idb: IDBFactory;

beforeEach(() => {
	idb = new IDBFactory();
	localStorage.clear();
	sessionStorage.clear();
});
afterEach(() => {
	resumeSaverWritesForTest();
});

async function createDb(name: string): Promise<void> {
	await new Promise<void>((resolve, reject) => {
		const req = idb.open(name, 1);
		req.onupgradeneeded = () => req.result.createObjectStore('s');
		req.onsuccess = () => {
			req.result.close();
			resolve();
		};
		req.onerror = () => reject(req.error);
	});
}

/** A private file system root holding `names`, listable. */
function privateRoot(names: Iterable<string>): { root: FileSystemDirectoryHandle; files: Set<string> } {
	const files = new Set(names);
	const root = {
		async *keys() {
			yield* [...files];
		},
		removeEntry: async (name: string) => {
			if (!files.delete(name)) throw new DOMException('gone', 'NotFoundError');
		}
	} as unknown as FileSystemDirectoryHandle;
	return { root, files };
}

/** Whether `s`'s sample is still on the device. */
async function present(s: StoreEntry, files: Set<string>): Promise<boolean> {
	switch (s.kind) {
		case 'localStorage':
			return localStorage.getItem(sample(s)) !== null;
		case 'sessionStorage':
			return sessionStorage.getItem(sample(s)) !== null;
		case 'indexedDB':
			return (await idb.databases()).some((d) => d.name === s.name);
		case 'privateFile':
			return files.has(sample(s));
	}
}

describe('the factory reset', () => {
	it('removes every registered store it removes, and keeps the ones it keeps', async () => {
		for (const s of STORES) {
			if (s.kind === 'localStorage') localStorage.setItem(sample(s), '"placeholder"');
			if (s.kind === 'sessionStorage') sessionStorage.setItem(sample(s), '"placeholder"');
			if (s.kind === 'indexedDB') await createDb(s.name);
		}
		const { root, files } = privateRoot(STORES.filter((s) => s.kind === 'privateFile').map(sample));
		for (const s of STORES) expect(await present(s, files), `seeded ${s.name}`).toBe(true);

		const result = await factoryResetLocalData({
			indexedDB: idb,
			localStorage,
			sessionStorage,
			privateFiles: async () => root
		});
		expect(result.databasesFailed).toEqual([]);
		for (const s of STORES) {
			const kept = typeof s.reset === 'object';
			expect(await present(s, files), `${s.kind} ${s.name}`).toBe(kept);
		}
	});

	it('removes every registered database where the browser cannot list them', async () => {
		for (const s of STORES) if (s.kind === 'indexedDB') await createDb(s.name);
		const listless = Object.assign(Object.create(idb) as IDBFactory, { databases: undefined });
		await factoryResetLocalData({ indexedDB: listless, privateFiles: async () => undefined });
		expect((await idb.databases()).map((d) => d.name)).toEqual([]);
	});
});
