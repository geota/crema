import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { IDBFactory } from 'fake-indexeddb';
import { CREMA_DATABASES, factoryResetLocalData } from './factory-reset';
import { getCaptureStore } from '#lib/capture/store.js';
import { putSeries } from '#lib/history/series-store.js';
import { createIndexedDbKeyProvider } from './secret-box';
import { onStopSaverWrites, resumeSaverWritesForTest, saverWritesStopped } from '#lib/saver/saver-writes.js';

/**
 * Review 05 P2-1: a factory reset must erase what the dialog and the privacy
 * page promise — every Crema IndexedDB database and every `crema.*` key in
 * both web storages — and a failed revoke must not stop the wipe. Runs the
 * real stores against an in-memory IndexedDB.
 */

const realIdb = (globalThis as { indexedDB?: IDBFactory }).indexedDB;
let idb: IDBFactory;

beforeEach(() => {
	idb = new IDBFactory();
	(globalThis as { indexedDB?: IDBFactory }).indexedDB = idb;
	localStorage.clear();
	sessionStorage.clear();
});
afterEach(() => {
	(globalThis as { indexedDB?: IDBFactory }).indexedDB = realIdb;
	resumeSaverWritesForTest();
});

async function cremaDatabases(): Promise<string[]> {
	return (await idb.databases())
		.map((d) => d.name ?? '')
		.filter((n) => n.startsWith('crema-'))
		.sort();
}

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

describe('factoryResetLocalData', () => {
	it('lists every database the app creates', () => {
		expect([...CREMA_DATABASES].sort()).toEqual([
			'crema-bean-images',
			'crema-captures',
			'crema-history',
			'crema-history-series',
			'crema-keys',
			'crema-saver'
		]);
	});

	it("takes a newer build's history database and snapshot, after a rollback (#310 P0)", async () => {
		await createDb('crema-history');
		const files = new Map<string, string>([
			['crema-history-snapshot', 'rows'],
			['crema-history-curves', 'curves'],
			// The local recipe capture's journal and inbox (#1033 D).
			['crema-recipe-capture.v1.json', 'journal'],
			['crema-recipe-inbox.v1.json', 'inbox'],
			['crema-recipe-refused.v1.json', 'refused'],
			// The screensaver's copies and decode cache (#841).
			['crema-saver', 'photos'],
			['other', 'kept']
		]);
		const root = {
			removeEntry: async (name: string, opts?: { recursive?: boolean }) => {
				expect(opts?.recursive, 'the snapshot is written in chunks').toBe(true);
				if (!files.delete(name)) throw new DOMException('gone', 'NotFoundError');
			}
		} as unknown as FileSystemDirectoryHandle;
		// A browser that can't list databases still loses the known one.
		const listless = Object.assign(Object.create(idb) as IDBFactory, { databases: undefined });
		const result = await factoryResetLocalData({ indexedDB: listless, privateFiles: async () => root });
		expect(await cremaDatabases()).toEqual([]);
		expect([...files.keys()]).toEqual(['other']);
		expect(result.databasesFailed).toEqual([]);
		const again = await factoryResetLocalData({ privateFiles: async () => root });
		expect(again.databasesFailed, 'no snapshot is not a failure').toEqual([]);
	});

	it('a saver write that never ends bounds the wait: the wipe goes on and the folder is reported', async () => {
		const off = onStopSaverWrites(() => new Promise<void>(() => {}));
		try {
			const files = new Set(['crema-saver', 'other']);
			const root = {
				removeEntry: async (name: string) => {
					if (!files.delete(name)) throw new DOMException('gone', 'NotFoundError');
				}
			} as unknown as FileSystemDirectoryHandle;
			const result = await factoryResetLocalData({ privateFiles: async () => root, deleteTimeoutMs: 20 });
			expect(saverWritesStopped(), 'later writes are refused at once').toBe(true);
			expect([...files], 'the folder is still removed').toEqual(['other']);
			expect(result.databasesFailed, 'run the reset again').toEqual(['crema-saver']);
		} finally {
			off();
		}
	});

	it('no recipe change is stored after the erase, and one still being stored is reported (X66)', async () => {
		const { recipeInbox, recipeRefused, resumeRecipeWritesForTest } = await import('#lib/history-db/recipe-capture.js');
		const head = (id: string) => ({ core: JSON.stringify({ kind: 'session', id }), fallbackDoseG: null, content: null });
		const files = new Set<string>();
		let end!: (e: Error) => void;
		const hung = new Promise<never>((_, reject) => { end = reject; });
		const root = {
			getFileHandle: async (name: string, o?: { create?: boolean }) => {
				if (!files.has(name) && !o?.create) throw new DOMException('missing', 'NotFoundError');
				files.add(name);
				return { getFile: async () => ({ text: async () => '' }), createWritable: () => hung };
			},
			removeEntry: async (name: string) => {
				if (!files.delete(name)) throw new DOMException('gone', 'NotFoundError');
			}
		};
		const had = Object.getOwnPropertyDescriptor(navigator, 'storage');
		Object.defineProperty(navigator, 'storage', { configurable: true, value: { getDirectory: async () => root } });
		let writing: Promise<void> | undefined;
		resumeRecipeWritesForTest(); // the resets above stopped them
		try {
			writing = recipeInbox.append(head('handoff:a')).catch(() => {});
			await vi.waitFor(() => expect(files.has('crema-recipe-inbox.v1.json')).toBe(true));
			const result = await factoryResetLocalData({ privateFiles: async () => root as unknown as FileSystemDirectoryHandle, deleteTimeoutMs: 20 });
			expect(result.databasesFailed).toEqual(['crema-recipe-inbox.v1.json']);
			expect([...files]).toEqual([]);
			await expect(recipeRefused.keep({ id: 'handoff:b', at: 1, reason: 'Example refusal', entry: {}, stateOnly: true })).rejects.toThrow('being erased');
			expect([...files]).toEqual([]);
		} finally {
			end(new Error('over'));
			await writing;
			resumeRecipeWritesForTest();
			if (had) Object.defineProperty(navigator, 'storage', had);
			else Reflect.deleteProperty(navigator, 'storage');
		}
	});

	it('a snapshot that stays is reported, like a database another tab holds', async () => {
		const root = {
			removeEntry: async () => {
				throw new DOMException('held', 'NoModificationAllowedError');
			}
		} as unknown as FileSystemDirectoryHandle;
		const result = await factoryResetLocalData({ privateFiles: async () => root });
		expect(result.databasesFailed).toEqual([
			'crema-history-snapshot',
			'crema-history-curves',
			'crema-recipe-capture.v1.json',
			'crema-recipe-inbox.v1.json',
			'crema-recipe-refused.v1.json',
			'crema-saver',
			'.crema-history-index',
			'.crema-history-db'
		]);
	});

	it('leaves no Crema IndexedDB database and no crema.* storage key behind', async () => {
		// Real stores write their data — the capture store keeps its connection
		// open (cached), which must not block the delete.
		await getCaptureStore().put('shot-1', []);
		await putSeries('shot-1', []);
		expect(await createIndexedDbKeyProvider(() => idb).getKey()).not.toBeNull();
		await createDb('crema-bean-images');
		await createDb('crema-some-future-store');
		await createDb('unrelated-db');
		localStorage.setItem('crema.settings.v1', '{}');
		localStorage.setItem('crema.decent.v1', '{"token":"sb1:x"}');
		localStorage.setItem('other.app', 'keep');
		localStorage.setItem('crema-frozen-shots', '[{"captured":{"id":"s"}}]');
		sessionStorage.setItem('crema.drive.token.v1', '{"accessToken":"ya29"}');
		sessionStorage.setItem('crema.visualizer.oauth.pkce.v1', 'verifier');
		expect((await cremaDatabases()).length).toBe(5);

		const result = await factoryResetLocalData({ deleteTimeoutMs: 2_000 });

		expect(await cremaDatabases()).toEqual([]);
		expect(result.databasesFailed).toEqual([]);
		expect((await idb.databases()).map((d) => d.name)).toEqual(['unrelated-db']);
		expect(Object.keys({ ...localStorage })).not.toContain('crema.settings.v1');
		expect(localStorage.getItem('crema.decent.v1')).toBeNull();
		expect(localStorage.getItem('other.app')).toBe('keep');
		expect(localStorage.getItem('crema-frozen-shots')).toBeNull();
		expect(sessionStorage.getItem('crema.drive.token.v1')).toBeNull();
		expect(sessionStorage.getItem('crema.visualizer.oauth.pkce.v1')).toBeNull();
		expect(result.storageKeysRemoved).toBe(4);
	});

	it('runs every revoke before wiping and wipes even when a revoke fails or hangs', async () => {
		localStorage.setItem('crema.visualizer.tokens.v1', '{}');
		await createDb('crema-keys');
		const seen: string[] = [];
		const result = await factoryResetLocalData({
			revokeTimeoutMs: 50,
			revoke: [
				async () => {
					// Revocation must still be able to read the tokens + key.
					seen.push(localStorage.getItem('crema.visualizer.tokens.v1') ?? 'gone');
					seen.push((await cremaDatabases()).join(','));
					throw new Error('network down');
				},
				() => new Promise<void>(() => {}) // never settles
			]
		});
		expect(seen).toEqual(['{}', 'crema-keys']);
		expect(result.revokeFailures).toBe(2);
		expect(localStorage.getItem('crema.visualizer.tokens.v1')).toBeNull();
		expect(await cremaDatabases()).toEqual([]);
	});

	it('reports a database another tab keeps open instead of hanging', async () => {
		const held = await new Promise<IDBDatabase>((resolve) => {
			const req = idb.open('crema-captures', 1);
			req.onupgradeneeded = () => req.result.createObjectStore('s');
			req.onsuccess = () => resolve(req.result); // no versionchange handler
		});
		const result = await factoryResetLocalData({ deleteTimeoutMs: 100 });
		expect(result.databasesFailed).toEqual(['crema-captures']);
		held.close();
	});

	// Final review 06 #12: writers are frozen after the revokes and before the
	// first delete, so the live app cannot recreate data mid-wipe.
	it('runs beforeWipe after every revoke and before any database is deleted', async () => {
		await createDb('crema-keys');
		const order: string[] = [];
		await factoryResetLocalData({
			revoke: [async () => void order.push('revoke')],
			beforeWipe: () => {
				order.push('freeze');
				void cremaDatabases().then((names) => order.push(`dbs:${names.join(',')}`));
			}
		});
		expect(order.slice(0, 2)).toEqual(['revoke', 'freeze']);
		expect(order).toContain('dbs:crema-keys');
	});

	// #310 W1, S10: the history store's owner closes, pauses and lets its pools
	// go inside beforeWipe, so the reset waits for it before removing anything.
	it('waits for an async beforeWipe before any database or private file goes', async () => {
		await createDb('crema-keys');
		const order: string[] = [];
		await factoryResetLocalData({
			beforeWipe: async () => {
				await new Promise((r) => setTimeout(r, 20));
				order.push('released');
			},
			privateFiles: async () => {
				order.push('files');
				return undefined;
			}
		});
		expect(order[0]).toBe('released');
		expect(order).toContain('files');
		expect(await cremaDatabases()).not.toContain('crema-keys');
	});
});
