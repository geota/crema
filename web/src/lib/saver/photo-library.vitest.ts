/**
 * The web saver's photo library (SS3, #841): the live folder's listing and
 * permission states, the copied folder's import into the private file
 * system, the decode cache, the session's new/unavailable marks, and Forget.
 * The folder, the private file system and the decoder are fakes in memory.
 */
import { afterEach, describe, expect, it } from 'vitest';
import { IDBFactory } from 'fake-indexeddb';
import {
	SaverPhotoLibrary,
	idbHandleStore,
	isSaverImage,
	saverImageSize,
	SAVER_UNSUPPORTED_COPY,
	type SaverHandleStore,
	type SaverPhotoLibraryDeps
} from './photo-library.svelte';
import type { SaverFolderState } from './photo-types';
import { saverPhotoCap } from './rules';
import { resumeSaverWritesForTest, saverWritesStopped, stopSaverWrites } from './saver-writes';
import { freezeCremaWrites, resetCoordinatorForTest } from '#lib/security/reset-coordinator.js';

const CAP = saverPhotoCap();

// ── A file system in memory: a live folder and the private file system ──

const notFound = () => new DOMException('none', 'NotFoundError');

class FakeFile {
	readonly kind = 'file';
	constructor(
		readonly name: string,
		public data: string,
		public lastModified: number
	) {}
	async getFile(): Promise<File> {
		return new File([this.data], this.name, { lastModified: this.lastModified });
	}
	async createWritable() {
		const parts: string[] = [];
		return {
			write: async (d: Blob | string) => {
				parts.push(typeof d === 'string' ? d : await d.text());
			},
			close: async () => {
				this.data = parts.join('');
			},
			abort: async () => {}
		};
	}
}

class FakeDir {
	readonly kind = 'directory';
	readonly entries = new Map<string, FakeDir | FakeFile>();
	permission: PermissionState = 'granted';
	grantOnRequest = true;
	requests = 0;
	gone = false;
	constructor(readonly name: string) {}
	async getDirectoryHandle(name: string, opts?: { create?: boolean }): Promise<FakeDir> {
		let d = this.entries.get(name);
		if (!d) {
			if (!opts?.create) throw notFound();
			d = new FakeDir(name);
			this.entries.set(name, d);
		}
		if (!(d instanceof FakeDir)) throw new DOMException('file', 'TypeMismatchError');
		return d;
	}
	async getFileHandle(name: string, opts?: { create?: boolean }): Promise<FakeFile> {
		if (this.gone) throw notFound();
		let f = this.entries.get(name);
		if (!f) {
			if (!opts?.create) throw notFound();
			f = new FakeFile(name, '', 1);
			this.entries.set(name, f);
		}
		if (!(f instanceof FakeFile)) throw new DOMException('dir', 'TypeMismatchError');
		return f;
	}
	async removeEntry(name: string): Promise<void> {
		if (!this.entries.delete(name)) throw notFound();
	}
	async *values(): AsyncIterable<FakeDir | FakeFile> {
		if (this.gone) throw notFound();
		yield* [...this.entries.values()];
	}
	async queryPermission(): Promise<PermissionState> {
		return this.permission;
	}
	async requestPermission(): Promise<PermissionState> {
		this.requests++;
		if (this.grantOnRequest) this.permission = 'granted';
		return this.permission;
	}
	async isSameEntry(other: unknown): Promise<boolean> {
		return other === this;
	}
	file(name: string): FakeFile | undefined {
		const f = this.entries.get(name);
		return f instanceof FakeFile ? f : undefined;
	}
	dir(name: string): FakeDir | undefined {
		const d = this.entries.get(name);
		return d instanceof FakeDir ? d : undefined;
	}
	add(name: string, lastModified: number, data = `pixels of ${name}`): void {
		this.entries.set(name, new FakeFile(name, data, lastModified));
	}
}

const asHandle = (d: FakeDir) => d as unknown as FileSystemDirectoryHandle;

function memoryHandles(initial?: FakeDir): SaverHandleStore & { current: FakeDir | undefined } {
	const store = {
		current: initial,
		get: async () => (store.current ? asHandle(store.current) : undefined),
		set: async (h: FileSystemDirectoryHandle) => {
			store.current = h as unknown as FakeDir;
		},
		clear: async () => {
			store.current = undefined;
		}
	};
	return store;
}

/** A decoder that "downscales" by tagging the bytes with the edge. */
function fakeDecoder() {
	const calls: { text: string; edge: number }[] = [];
	const decode = async (blob: Blob, edge: number): Promise<Blob | null> => {
		const text = await blob.text();
		calls.push({ text, edge });
		if (text.includes('broken')) return null;
		return new Blob([`${edge}:${text}`], { type: 'image/webp' });
	};
	return { calls, decode };
}

function setup(over: SaverPhotoLibraryDeps & { folder?: FakeDir } = {}) {
	const opfs = new FakeDir('');
	const folder = over.folder ?? new FakeDir('Pictures/Crema');
	const handles = memoryHandles();
	const decoder = fakeDecoder();
	let clock = 1_000;
	const picks: unknown[] = [];
	const deps: SaverPhotoLibraryDeps = {
		handles,
		privateFiles: async () => asHandle(opfs),
		showDirectoryPicker: async (o) => {
			picks.push(o);
			return asHandle(folder);
		},
		decode: decoder.decode,
		persist: null,
		now: () => clock++,
		canWriteFiles: true,
		...over
	};
	return { opfs, folder, handles, decoder, picks, deps, lib: new SaverPhotoLibrary(deps) };
}

function ready(state: SaverFolderState) {
	if (state.kind !== 'ready') throw new Error(`not ready: ${state.kind}`);
	return state;
}

function picked(name: string, lastModified: number, rel = `Pictures/${name}`, data = `pixels of ${name}`): File {
	const f = new File([data], name, { lastModified, type: name.endsWith('.txt') ? 'text/plain' : '' });
	Object.defineProperty(f, 'webkitRelativePath', { value: rel });
	return f;
}

// ── Helpers ──

describe('helpers', () => {
	it('never upscales and keeps the long edge within the screen and 2560 px', () => {
		expect(saverImageSize(8000, 6000, 1920)).toEqual([1920, 1440]);
		expect(saverImageSize(3000, 4000, 5000)).toEqual([1920, 2560]);
		expect(saverImageSize(800, 600, 1920)).toEqual([800, 600]);
	});

	it('takes the five image types, and HEIC only where it decodes', () => {
		for (const n of ['a.jpg', 'a.JPEG', 'a.png', 'a.webp', 'a.gif', 'a.avif']) expect(isSaverImage(n, '', false)).toBe(true);
		expect(isSaverImage('a.heic', '', false)).toBe(false);
		expect(isSaverImage('a.heic', '', true)).toBe(true);
		expect(isSaverImage('notes.txt', 'text/plain', true)).toBe(false);
	});
});

// ── Live folder ──

describe('a live folder', () => {
	it('lists top-level images newest first, at most 500, with the total', async () => {
		const { lib, folder, handles } = setup();
		for (let i = 0; i < CAP + 3; i++) folder.add(`photo-${String(i).padStart(3, '0')}.jpg`, 10_000 + i);
		folder.add('notes.txt', 99_999);
		folder.add('photo-new.heic', 99_999);
		const sub = new FakeDir('older');
		sub.add('photo-deep.jpg', 99_999);
		folder.entries.set('older', sub);
		handles.current = folder;

		await lib.load();
		const state = ready(lib.folder);
		expect(state).toMatchObject({ name: 'Pictures/Crema', live: true, total: CAP + 3 });
		expect(state.photos).toHaveLength(CAP);
		expect(state.photos[0].name).toBe('photo-502.jpg');
		expect(state.photos.at(-1)?.name).toBe('photo-003.jpg');
		expect(state.photos.map((p) => p.lastModified)).toEqual([...state.photos.map((p) => p.lastModified)].sort((a, b) => b - a));
	});

	it('Choose folder opens the picker for pictures, read only, and keeps the handle', async () => {
		const { lib, folder, handles, picks } = setup();
		folder.add('photo-01.jpg', 5);
		await lib.load();
		expect(lib.folder.kind).toBe('none');
		expect(lib.mode).toBe('live');
		expect(await lib.chooseFolder()).toBe(true);
		expect(picks).toEqual([{ mode: 'read', id: 'crema-saver', startIn: 'pictures' }]);
		expect(handles.current).toBe(folder);
		expect(ready(lib.folder).photos.map((p) => p.name)).toEqual(['photo-01.jpg']);
	});

	it('a cancelled picker keeps the folder', async () => {
		const { lib, folder, handles } = setup({
			showDirectoryPicker: async () => {
				throw new DOMException('cancelled', 'AbortError');
			}
		});
		folder.add('photo-01.jpg', 5);
		handles.current = folder;
		await lib.load();
		expect(await lib.chooseFolder()).toBe(false);
		expect(ready(lib.folder).name).toBe('Pictures/Crema');
	});

	it('a lapsed permission needs a click on Allow, then lists the folder', async () => {
		const { lib, folder, handles } = setup();
		folder.add('photo-01.jpg', 5);
		folder.permission = 'prompt';
		handles.current = folder;
		await lib.load();
		expect(lib.folder).toEqual({ kind: 'needsPermission', name: 'Pictures/Crema' });
		// The saver's refresh never asks.
		await lib.refresh();
		expect(folder.requests).toBe(0);
		expect(lib.folder.kind).toBe('needsPermission');
		expect(await lib.allow()).toBe(true);
		expect(folder.requests).toBe(1);
		expect(ready(lib.folder).photos).toHaveLength(1);
		// Not new: the folder was there before the browser asked again.
		expect(lib.newPhotos.size).toBe(0);
	});

	it('a refused permission stays waiting', async () => {
		const { lib, folder, handles } = setup();
		folder.permission = 'prompt';
		folder.grantOnRequest = false;
		handles.current = folder;
		await lib.load();
		expect(await lib.allow()).toBe(false);
		expect(lib.folder.kind).toBe('needsPermission');
	});

	it('a moved or deleted folder is missing', async () => {
		const { lib, folder, handles } = setup();
		folder.add('photo-01.jpg', 5);
		handles.current = folder;
		await lib.load();
		expect(lib.folder.kind).toBe('ready');
		folder.gone = true;
		await lib.checkNow();
		expect(lib.folder).toEqual({ kind: 'missing', name: 'Pictures/Crema' });
	});

	it('an empty folder is ready with no photos', async () => {
		const { lib, folder, handles } = setup();
		handles.current = folder;
		await lib.load();
		expect(ready(lib.folder)).toMatchObject({ photos: [], total: 0 });
	});
});

// ── Cache ──

describe('the decode cache', () => {
	it('decodes once per version: a hit until the file changes', async () => {
		const { lib, folder, handles, decoder, opfs } = setup();
		folder.add('photo-01.jpg', 5);
		handles.current = folder;
		await lib.load();
		const [photo] = ready(lib.folder).photos;

		expect(await (await lib.image(photo, 1920))?.text()).toBe('1920:pixels of photo-01.jpg');
		await lib.settled();
		expect(await (await lib.image(photo, 1920))?.text()).toBe('1920:pixels of photo-01.jpg');
		expect(decoder.calls).toHaveLength(1);
		expect([...(opfs.dir('crema-saver')?.dir('cache')?.entries.keys() ?? [])].filter((n) => n.endsWith('.webp'))).toHaveLength(1);

		// Replaced in place: a new key, so the cache misses and the new version shows.
		folder.add('photo-01.jpg', 6, 'new pixels');
		await lib.refresh();
		const [replaced] = ready(lib.folder).photos;
		expect(replaced.key).not.toBe(photo.key);
		expect(await (await lib.image(replaced, 1920))?.text()).toBe('1920:new pixels');
		expect(decoder.calls).toHaveLength(2);
		// The old key is no longer in the folder.
		expect(await lib.image(photo, 1920)).toBeNull();
	});

	it('a photo changed after the listing shows, but is not cached under the old key', async () => {
		const { lib, folder, handles, decoder } = setup();
		folder.add('photo-01.jpg', 5);
		handles.current = folder;
		await lib.load();
		const [photo] = ready(lib.folder).photos;
		folder.add('photo-01.jpg', 9, 'edited');
		expect(await (await lib.image(photo, 800))?.text()).toBe('800:edited');
		await lib.settled();
		await lib.image(photo, 800);
		expect(decoder.calls).toHaveLength(2);
	});

	it('removes the least recently used copies past the cap', async () => {
		const { lib, folder, handles, opfs } = setup({ cacheBytes: 40 });
		for (const n of ['photo-01.jpg', 'photo-02.jpg', 'photo-03.jpg']) folder.add(n, 5);
		handles.current = folder;
		await lib.load();
		const photos = ready(lib.folder).photos;
		for (const p of photos) {
			await lib.image(p, 100);
			await lib.settled();
		}
		const cached = [...(opfs.dir('crema-saver')?.dir('cache')?.entries.keys() ?? [])].filter((n) => n.endsWith('.webp'));
		// Each is 25 bytes ("100:pixels of photo-0N.jpg"); 40 bytes hold one.
		expect(cached).toHaveLength(1);
	});

	it('a photo that fails to decode is null', async () => {
		const { lib, folder, handles } = setup();
		folder.add('photo-01.jpg', 5, 'broken bytes');
		handles.current = folder;
		await lib.load();
		const [photo] = ready(lib.folder).photos;
		expect(await lib.image(photo, 1920)).toBeNull();
		expect(await lib.thumbnail(photo)).toBeNull();
		expect(lib.isUnavailable(photo)).toBe(true);
	});
});

// ── Marks ──

describe('new and unavailable marks', () => {
	it('the first listing is the baseline; later photos are new until marked seen', async () => {
		const { lib, folder, handles } = setup();
		folder.add('photo-01.jpg', 5);
		handles.current = folder;
		await lib.load();
		expect(lib.newPhotos.size).toBe(0);

		folder.add('photo-02.jpg', 6);
		folder.add('photo-03.jpg', 7);
		await lib.refresh();
		const photos = ready(lib.folder).photos;
		expect(photos.filter((p) => lib.isNew(p)).map((p) => p.name)).toEqual(['photo-03.jpg', 'photo-02.jpg']);

		// A removed photo loses its mark.
		folder.entries.delete('photo-03.jpg');
		await lib.refresh();
		expect(lib.newPhotos.size).toBe(1);

		lib.acknowledgeNew();
		expect(lib.newPhotos.size).toBe(0);
		await lib.refresh();
		expect(lib.newPhotos.size).toBe(0);
	});

	it('unavailable until a read succeeds, and only for photos in the folder', async () => {
		const { lib, folder, handles } = setup();
		folder.add('photo-01.jpg', 5);
		folder.add('photo-02.jpg', 6);
		handles.current = folder;
		await lib.load();
		const [two, one] = ready(lib.folder).photos;
		lib.markRead(two, false);
		lib.markRead({ key: 'live:elsewhere.jpg|1|1', name: 'elsewhere.jpg', lastModified: 1 }, false);
		expect([...lib.unavailable]).toEqual([two.key]);
		lib.markRead(two, true);
		expect(lib.unavailable.size).toBe(0);
		lib.markRead(one, false);
		folder.entries.delete('photo-01.jpg');
		await lib.refresh();
		expect(lib.unavailable.size).toBe(0);
	});
});

// ── Copied folder ──

describe('a copied folder', () => {
	const copyMode = { showDirectoryPicker: null } as const;

	it('copies the newest top-level images into the private file system', async () => {
		let asked = 0;
		const { lib, opfs, decoder } = setup({
			...copyMode,
			persist: async () => {
				asked++;
				return true;
			}
		});
		await lib.load();
		expect(lib.mode).toBe('copy');
		expect(lib.folder.kind).toBe('none');
		const result = await lib.importFiles(
			[
				picked('photo-01.jpg', 1),
				picked('photo-02.jpg', 2),
				picked('photo-03.jpg', 3, 'Pictures/photo-03.jpg', 'broken'),
				picked('notes.txt', 4),
				picked('photo-deep.jpg', 5, 'Pictures/older/photo-deep.jpg')
			],
			1920
		);
		expect(result).toEqual({ copied: 2, skipped: 1, total: 3 });
		expect(decoder.calls.map((c) => c.edge)).toEqual([1920, 1920, 1920]);
		const state = ready(lib.folder);
		expect(state).toMatchObject({ name: 'Pictures', live: false, total: 3 });
		expect(state.photos.map((p) => p.name)).toEqual(['photo-02.jpg', 'photo-01.jpg']);
		// Copies made after the baseline are new, as on Android.
		expect(lib.newPhotos.size).toBe(2);
		expect(asked).toBe(1);
		expect(lib.persisted).toBe(true);
		expect(lib.copiedBytes).toBeGreaterThan(0);

		const base = opfs.dir('crema-saver')!;
		const index = JSON.parse(base.file('copies.json')!.data);
		const copies = base.dir(index.dir)!;
		expect(copies.entries.size).toBe(2);

		// A full-size read returns the copy; a thumbnail decodes it smaller.
		expect(await (await lib.image(state.photos[0], 2560))?.text()).toBe('1920:pixels of photo-02.jpg');
		expect(await (await lib.thumbnail(state.photos[0]))?.text()).toBe('192:1920:pixels of photo-02.jpg');

		// A new session reads the index back.
		const again = new SaverPhotoLibrary({ ...setup().deps, ...copyMode, privateFiles: async () => asHandle(opfs) });
		await again.load();
		expect(ready(again.folder).photos.map((p) => p.name)).toEqual(['photo-02.jpg', 'photo-01.jpg']);
		expect(again.newPhotos.size).toBe(0);
	});

	it('an import replaces the previous one and asks persist() only the first time', async () => {
		let asked = 0;
		const { lib, opfs } = setup({
			...copyMode,
			persist: async () => {
				asked++;
				return false;
			}
		});
		await lib.load();
		await lib.importFiles([picked('photo-01.jpg', 1)], 1920);
		const first = JSON.parse(opfs.dir('crema-saver')!.file('copies.json')!.data).dir;
		await lib.importFiles([picked('photo-01.jpg', 1), picked('photo-02.jpg', 2)], 1920);
		const base = opfs.dir('crema-saver')!;
		const second = JSON.parse(base.file('copies.json')!.data).dir;
		expect(second).not.toBe(first);
		expect(base.dir(first)).toBeUndefined();
		expect(asked).toBe(1);
		expect(lib.persisted).toBe(false);
		// The same photo imported again is not new; the added one is.
		expect(ready(lib.folder).photos.filter((p) => lib.isNew(p)).map((p) => p.name)).toEqual(['photo-02.jpg', 'photo-01.jpg']);
	});

	it('caps the copies at the newest 500', async () => {
		const { lib } = setup(copyMode);
		await lib.load();
		const files = Array.from({ length: CAP + 2 }, (_, i) => picked(`photo-${i}.jpg`, i + 1));
		const result = await lib.importFiles(files, 1920);
		expect(result).toEqual({ copied: CAP, skipped: 0, total: CAP + 2 });
		expect(ready(lib.folder).photos[0].name).toBe(`photo-${CAP + 1}.jpg`);
	});

	it('removes an unfinished import at load', async () => {
		const { lib, opfs } = setup(copyMode);
		await lib.load();
		await lib.importFiles([picked('photo-01.jpg', 1)], 1920);
		const base = opfs.dir('crema-saver')!;
		await base.getDirectoryHandle('copies-leftover', { create: true });
		const again = new SaverPhotoLibrary({ ...setup().deps, ...copyMode, privateFiles: async () => asHandle(opfs) });
		await again.load();
		expect(base.dir('copies-leftover')).toBeUndefined();
		expect(ready(again.folder).photos).toHaveLength(1);
	});

	it('where a folder can be linked but none is, an import still loads after a reload', async () => {
		const { lib, opfs } = setup();
		await lib.load();
		expect(lib.mode).toBe('live');
		await lib.importFiles([picked('photo-01.jpg', 1)], 1920);
		const again = new SaverPhotoLibrary({ ...setup().deps, privateFiles: async () => asHandle(opfs) });
		await again.load();
		expect(ready(again.folder)).toMatchObject({ live: false, photos: [{ name: 'photo-01.jpg' }] });
	});

	it('without a private file system the background is unavailable, with a reason', async () => {
		const { lib } = setup({ ...copyMode, privateFiles: async () => undefined });
		await lib.load();
		expect(lib.folder.kind).toBe('none');
		expect(lib.unsupportedReason).toBe(SAVER_UNSUPPORTED_COPY);
		expect((await lib.importFiles([picked('photo-01.jpg', 1)], 1920)).error).toBe('unsupported');
	});
});

// ── Forget ──

describe('forget', () => {
	it('drops the handle, the cache and the marks', async () => {
		const { lib, folder, handles, opfs } = setup();
		folder.add('photo-01.jpg', 5);
		handles.current = folder;
		await lib.load();
		const [photo] = ready(lib.folder).photos;
		await lib.image(photo, 1920);
		await lib.settled();
		lib.markRead(photo, false);
		expect(opfs.dir('crema-saver')).toBeDefined();

		await lib.forget();
		expect(lib.folder).toEqual({ kind: 'none' });
		expect(handles.current).toBeUndefined();
		expect(opfs.dir('crema-saver')).toBeUndefined();
		expect(lib.unavailable.size).toBe(0);
		expect(await lib.image(photo, 1920)).toBeNull();
	});

	it('drops the copies', async () => {
		const { lib, opfs } = setup({ showDirectoryPicker: null });
		await lib.load();
		await lib.importFiles([picked('photo-01.jpg', 1)], 1920);
		await lib.forget();
		expect(lib.folder.kind).toBe('none');
		expect(opfs.dir('crema-saver')).toBeUndefined();
		expect(lib.copiedBytes).toBe(0);
	});
});

// ── A factory reset ──

describe('a factory reset', () => {
	afterEach(() => {
		resumeSaverWritesForTest();
		resetCoordinatorForTest();
	});

	/** A decoder held until `open()`, as a slow photo is. */
	function heldDecoder() {
		let open!: () => void;
		let started!: () => void;
		const gate = new Promise<void>((r) => (open = r));
		const decoding = new Promise<void>((r) => (started = r));
		const decode = async (blob: Blob, edge: number): Promise<Blob | null> => {
			started();
			await gate;
			return new Blob([`${edge}:${await blob.text()}`], { type: 'image/webp' });
		};
		return { decode, open, decoding };
	}

	it('a cache write racing the reset leaves nothing behind', async () => {
		const held = heldDecoder();
		const { lib, folder, handles, opfs } = setup({ decode: held.decode });
		folder.add('photo-01.jpg', 5);
		handles.current = folder;
		await lib.load();
		const [photo] = ready(lib.folder).photos;
		const shown = lib.image(photo, 1920);
		// The reset: stop the writes, then remove the directory.
		await stopSaverWrites();
		await opfs.removeEntry('crema-saver').catch(() => {});
		held.open();
		expect(await shown).toBeNull();
		await lib.settled();
		expect(opfs.dir('crema-saver')).toBeUndefined();
	});

	it('an import racing the reset writes no copies, and the reset waits for it', async () => {
		const held = heldDecoder();
		const { lib, opfs } = setup({ showDirectoryPicker: null, decode: held.decode });
		await lib.load();
		const importing = lib.importFiles([picked('photo-01.jpg', 1), picked('photo-02.jpg', 2)], 1920);
		await held.decoding;
		let stopped = false;
		const stopping = stopSaverWrites().then(() => (stopped = true));
		await new Promise((r) => setTimeout(r, 0));
		expect(stopped, 'the reset waits for the import in flight').toBe(false);
		held.open();
		await stopping;
		expect((await importing).error).toBe('failed');
		const base = opfs.dir('crema-saver');
		expect(base?.file('copies.json')).toBeUndefined();
		expect([...(base?.entries.keys() ?? [])].filter((n) => n.startsWith('copies-'))).toEqual([]);
		// Nothing starts after the stop.
		expect((await lib.importFiles([picked('photo-03.jpg', 3)], 1920)).copied).toBe(0);
		await opfs.removeEntry('crema-saver').catch(() => {});
		await lib.settled();
		expect(opfs.dir('crema-saver')).toBeUndefined();
	});

	it('a persist() prompt that never answers does not hold the reset, and writes no copies', async () => {
		const { lib, opfs } = setup({ showDirectoryPicker: null, persist: () => new Promise<boolean>(() => {}) });
		await lib.load();
		const importing = lib.importFiles([picked('photo-01.jpg', 1)], 1920);
		// The photo is copied; the import now waits on the prompt.
		while (![...(opfs.dir('crema-saver')?.entries.values() ?? [])].some((e) => e instanceof FakeDir && e.entries.size > 0)) {
			await new Promise((r) => setTimeout(r, 0));
		}
		const outcome = await Promise.race([
			stopSaverWrites().then(() => 'stopped'),
			new Promise((r) => setTimeout(() => r('hung'), 500))
		]);
		expect(outcome).toBe('stopped');
		expect((await importing).error).toBe('failed');
		const base = opfs.dir('crema-saver')!;
		expect(base.file('copies.json')).toBeUndefined();
		expect([...base.entries.keys()].filter((n) => n.startsWith('copies-'))).toEqual([]);
	});

	it('a tab that freezes for a reset stops its saver writes', () => {
		expect(saverWritesStopped()).toBe(false);
		freezeCremaWrites({ storageProto: { setItem() {} }, indexedDB: new IDBFactory() });
		expect(saverWritesStopped()).toBe(true);
	});

	it('at load, a cache with no linked folder and no copies is removed', async () => {
		const { lib, opfs } = setup();
		const base = await opfs.getDirectoryHandle('crema-saver', { create: true });
		const cache = await base.getDirectoryHandle('cache', { create: true });
		cache.add('old.webp', 1);
		await lib.load();
		expect(lib.folder.kind).toBe('none');
		expect(base.dir('cache')).toBeUndefined();
	});
});

// ── IndexedDB ──

describe('the IndexedDB handle store', () => {
	it('keeps one handle in crema-saver and clears it', async () => {
		const idb = new IDBFactory();
		const store = idbHandleStore(idb);
		expect(await store.get()).toBeUndefined();
		// A handle is structured-cloneable in a browser; a plain object stands in.
		await store.set({ kind: 'directory', name: 'Pictures/Crema' } as unknown as FileSystemDirectoryHandle);
		expect(await store.get()).toEqual({ kind: 'directory', name: 'Pictures/Crema' });
		const names = (await idb.databases()).map((d) => d.name);
		expect(names).toEqual(['crema-saver']);
		await store.clear();
		expect(await store.get()).toBeUndefined();
	});
});
