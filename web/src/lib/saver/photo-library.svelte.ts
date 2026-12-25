/**
 * `#lib/saver/photo-library.svelte.js` — the web saver's photo library (SS3,
 * #841): one folder, live or copied, never both
 * (`screensaver-modes.md` "Web: a folder handle, or a copied folder").
 *
 *  - **Live** (where `showDirectoryPicker` exists: Chrome, Edge): the
 *    `FileSystemDirectoryHandle` is kept in the `crema-saver` IndexedDB
 *    database and listed again on `refresh()`. After every tab of the origin
 *    has closed, Chrome asks again: the state turns `needsPermission` and
 *    `allow()` (from a click) asks. Photos are decoded at show time and a
 *    downscaled WebP is cached in the origin private file system under
 *    `crema-saver/cache/`, keyed by name, last-modified and size, at most
 *    150 MB, least recently used out (Android's `SaverFolder`).
 *  - **Copied** (Safari, Firefox): `importFiles()` takes the files of an
 *    `<input type="file" webkitdirectory>` and copies downscaled WebP versions
 *    into `crema-saver/copies-…/`, with a small index (`crema-saver/copies.json`).
 *    Each import replaces the previous one. Re-encoding strips EXIF, GPS
 *    included (`photo-screensaver.md` "Import").
 *
 * Nothing here leaves the device, and none of it is in a backup (D1). A
 * factory reset deletes the database (its name has the `crema-` prefix) and
 * the `crema-saver` directory.
 *
 * The "new" and "unavailable" marks are session-local, as on Android
 * (`SaverLibraryUi.refreshed`): the first listing is the baseline; a photo
 * that shows up later is new until "Mark new photos seen"; a photo the saver
 * or a thumbnail couldn't read is unavailable until a read succeeds. Both
 * drop when the photo leaves the folder.
 */

import {
	SAVER_DB_NAME,
	SAVER_OPFS_DIR,
	type SaverFolderState,
	type SaverPhoto,
	type SaverPhotoSource
} from './photo-types.js';
import { saverCacheBytes, saverPhotoCap } from './rules.js';
import { onStopSaverWrites, saverWritesStopped } from './saver-writes.js';
import { cremaWritesFrozen } from '#lib/security/reset-coordinator.js';

export { SAVER_DB_NAME, SAVER_OPFS_DIR };

/** Never decode a long edge beyond this, whatever the screen. */
export const SAVER_MAX_EDGE = 2560;
/** The settings strip's thumbnails. */
export const SAVER_THUMB_EDGE = 192;

const HANDLE_STORE = 'handles';
const HANDLE_KEY = 'folder';
const COPIES_INDEX = 'copies.json';
const COPIES_PREFIX = 'copies-';
const CACHE_DIR = 'cache';
const CACHE_INDEX = 'index.json';
const WEBP_QUALITY = 0.85;
/** Two decoded images at most at a time (`screensaver-modes.md` "Edge cases"). */
const DECODE_SLOTS = 2;

const IMAGE_EXT = /\.(jpe?g|png|webp|gif|avif)$/i;
const HEIC_EXT = /\.(heic|heif)$/i;
const IMAGE_TYPES = new Set(['image/jpeg', 'image/png', 'image/webp', 'image/gif', 'image/avif']);
const HEIC_TYPES = new Set(['image/heic', 'image/heif']);

/** Shown instead of the rows where the browser can't keep a folder or copies. */
export const SAVER_UNSUPPORTED_COPY =
	"This browser can't keep photos for Crema. A private window or an older browser can't store them.";
export const SAVER_UNSUPPORTED_LIVE =
	"This browser can't remember a folder for Crema. A private window can't keep it.";

/** Where the live folder's handle is kept. The default is IndexedDB. */
export interface SaverHandleStore {
	get(): Promise<FileSystemDirectoryHandle | undefined>;
	set(handle: FileSystemDirectoryHandle): Promise<void>;
	clear(): Promise<void>;
}

export interface SaverDirectoryPickerOptions {
	mode: 'read';
	id: string;
	startIn: 'pictures';
}

export interface SaverPhotoLibraryDeps {
	/** `null`: no IndexedDB here. */
	handles?: SaverHandleStore | null;
	/** The origin private file system's root, or undefined where there is none. */
	privateFiles?: () => Promise<FileSystemDirectoryHandle | undefined>;
	/** `null`: no `showDirectoryPicker` (Safari, Firefox): the copied folder. */
	showDirectoryPicker?: ((options: SaverDirectoryPickerOptions) => Promise<FileSystemDirectoryHandle>) | null;
	/** Downscale to a long edge of at most `maxEdge` and re-encode; `null` when it can't be decoded. */
	decode?: (blob: Blob, maxEdge: number) => Promise<Blob | null>;
	/** `navigator.storage.persist`, or `null` where there is none. */
	persist?: (() => Promise<boolean>) | null;
	now?: () => number;
	/** List HEIC/HEIF files in a live folder (Chromium decodes neither). */
	heic?: boolean;
	cacheBytes?: number;
	/** Files in the private file system can be written (`createWritable`; Safari 26+). */
	canWriteFiles?: boolean;
}

/** What an import did, for the row. */
export interface SaverImportResult {
	/** Photos copied. */
	readonly copied: number;
	/** Images that couldn't be decoded here (e.g. HEIC outside Safari). */
	readonly skipped: number;
	/** Images in the folder, before the cap. */
	readonly total: number;
	/** Set when nothing was replaced: `'quota'` (storage full), `'unsupported'`, `'failed'`. */
	readonly error?: 'quota' | 'unsupported' | 'failed';
}

export interface SaverImportProgress {
	readonly done: number;
	readonly total: number;
}

interface LiveEntry {
	readonly kind: 'live';
	readonly photo: SaverPhoto;
	readonly size: number;
}

interface CopyRecord {
	key: string;
	name: string;
	lastModified: number;
	file: string;
	bytes: number;
	/** The stored copy's long edge. */
	edge: number;
}

interface CopyIndex {
	v: 1;
	name: string;
	dir: string;
	total: number;
	importedAtMs: number;
	/** The answer to `navigator.storage.persist()` at the first import; null when not asked. */
	persisted: boolean | null;
	photos: CopyRecord[];
}

interface CopyEntry {
	readonly kind: 'copy';
	readonly photo: SaverPhoto;
	readonly record: CopyRecord;
	readonly dir: string;
}

type Entry = LiveEntry | CopyEntry;

interface CacheItem {
	bytes: number;
	usedAt: number;
}

/** The handle methods the library uses, beyond the DOM's typed ones. */
interface ListableDir {
	values(): AsyncIterable<FileSystemHandle>;
	queryPermission?(o: { mode: 'read' }): Promise<PermissionState>;
	requestPermission?(o: { mode: 'read' }): Promise<PermissionState>;
	isSameEntry?(other: FileSystemHandle): Promise<boolean>;
}

/** The long edge to decode at: the screen, never above 2560 px or below 1. */
export function saverEdge(maxEdge: number): number {
	if (!Number.isFinite(maxEdge)) return SAVER_MAX_EDGE;
	return Math.min(SAVER_MAX_EDGE, Math.max(1, Math.round(maxEdge)));
}

/** This screen's long edge in device pixels, capped at 2560. */
export function screenLongEdge(): number {
	if (typeof screen === 'undefined') return SAVER_MAX_EDGE;
	const dpr = typeof devicePixelRatio === 'number' && devicePixelRatio > 0 ? devicePixelRatio : 1;
	return saverEdge(Math.max(screen.width, screen.height) * dpr);
}

/** No upscaling; the long edge at most `edge` (Android's `saverImageSize`). */
export function saverImageSize(width: number, height: number, edge: number): [number, number] {
	const long = Math.max(width, height, 1);
	const scale = Math.min(1, saverEdge(edge) / long);
	return [Math.max(1, Math.round(width * scale)), Math.max(1, Math.round(height * scale))];
}

/** An image file the saver shows, by name or type. HEIC only where it decodes. */
export function isSaverImage(name: string, type: string, heic: boolean): boolean {
	if (IMAGE_EXT.test(name) || IMAGE_TYPES.has(type)) return true;
	return heic && (HEIC_EXT.test(name) || HEIC_TYPES.has(type));
}

/** Newest first; the same date by name. */
function newestFirst(a: { lastModified: number; name: string }, b: { lastModified: number; name: string }): number {
	return b.lastModified - a.lastModified || (a.name < b.name ? -1 : a.name > b.name ? 1 : 0);
}

function errorName(e: unknown): string {
	return typeof e === 'object' && e !== null && 'name' in e ? String((e as { name: unknown }).name) : '';
}

function isNotFound(e: unknown): boolean {
	return errorName(e) === 'NotFoundError';
}

/** A 104-bit string hash (two 52-bit cyrb53 runs) for cache file names: a photo's
 *  name is never used as a path. */
function hashName(text: string): string {
	const run = (seed: number): string => {
		let h1 = 0xdeadbeef ^ seed;
		let h2 = 0x41c6ce57 ^ seed;
		for (let i = 0; i < text.length; i++) {
			const c = text.charCodeAt(i);
			h1 = Math.imul(h1 ^ c, 2654435761);
			h2 = Math.imul(h2 ^ c, 1597334677);
		}
		h1 = Math.imul(h1 ^ (h1 >>> 16), 2246822507) ^ Math.imul(h2 ^ (h2 >>> 13), 3266489909);
		h2 = Math.imul(h2 ^ (h2 >>> 16), 2246822507) ^ Math.imul(h1 ^ (h1 >>> 13), 3266489909);
		return (4294967296 * (2097151 & h2) + (h1 >>> 0)).toString(16).padStart(14, '0');
	};
	return run(1) + run(2);
}

function cacheName(key: string, edge: number): string {
	return `${hashName(`${key}\u0000${edge}`)}.webp`;
}

function liveKey(name: string, lastModified: number, size: number): string {
	return `live:${name}|${lastModified}|${size}`;
}

function copyKey(name: string, lastModified: number, size: number): string {
	return `copy:${name}|${lastModified}|${size}`;
}

function keysOf(state: SaverFolderState): Set<string> {
	return state.kind === 'ready' ? new Set(state.photos.map((p) => p.key)) : new Set();
}

async function subdir(
	parent: FileSystemDirectoryHandle,
	name: string,
	create: boolean
): Promise<FileSystemDirectoryHandle | null> {
	try {
		return await parent.getDirectoryHandle(name, { create });
	} catch (e) {
		if (isNotFound(e)) return null;
		throw e;
	}
}

async function readFile(dir: FileSystemDirectoryHandle, name: string): Promise<File | null> {
	try {
		return await (await dir.getFileHandle(name)).getFile();
	} catch (e) {
		if (isNotFound(e)) return null;
		throw e;
	}
}

/** A copy in memory, so a later removal can't break a blob already handed out. */
async function readBlob(dir: FileSystemDirectoryHandle, name: string, type: string): Promise<Blob | null> {
	const file = await readFile(dir, name);
	return file ? new Blob([await file.arrayBuffer()], { type }) : null;
}

async function writeFile(dir: FileSystemDirectoryHandle, name: string, data: Blob | string): Promise<void> {
	const handle = await dir.getFileHandle(name, { create: true });
	const writable = await handle.createWritable();
	try {
		await writable.write(data);
		await writable.close();
	} catch (e) {
		await writable.abort().catch(() => {});
		throw e;
	}
}

/** Thrown by a write a factory reset stopped. */
function resetting(): DOMException {
	return new DOMException('Crema is resetting; the screensaver writes nothing', 'InvalidStateError');
}

async function removeEntry(dir: FileSystemDirectoryHandle, name: string): Promise<void> {
	try {
		await dir.removeEntry(name, { recursive: true });
	} catch (e) {
		if (!isNotFound(e)) throw e;
	}
}

/** The top-level images of a live folder, newest first, at most 500. */
async function listFolder(
	dir: FileSystemDirectoryHandle,
	heic: boolean
): Promise<{ found: { name: string; lastModified: number; size: number }[]; total: number }> {
	const found: { name: string; lastModified: number; size: number }[] = [];
	for await (const entry of (dir as unknown as ListableDir).values()) {
		if (entry.kind !== 'file' || !isSaverImage(entry.name, '', heic)) continue;
		let file: File;
		try {
			file = await (entry as FileSystemFileHandle).getFile();
		} catch (e) {
			// Removed while listing.
			if (isNotFound(e)) continue;
			throw e;
		}
		found.push({ name: entry.name, lastModified: file.lastModified, size: file.size });
	}
	found.sort(newestFirst);
	return { found: found.slice(0, saverPhotoCap()), total: found.length };
}

function parseCopyIndex(text: string): CopyIndex | null {
	try {
		const v = JSON.parse(text) as Partial<CopyIndex>;
		if (v?.v !== 1 || typeof v.name !== 'string' || typeof v.dir !== 'string' || !Array.isArray(v.photos)) return null;
		const photos = v.photos.filter(
			(p): p is CopyRecord =>
				typeof p?.key === 'string' &&
				typeof p.name === 'string' &&
				typeof p.lastModified === 'number' &&
				typeof p.file === 'string' &&
				typeof p.bytes === 'number' &&
				typeof p.edge === 'number'
		);
		return {
			v: 1,
			name: v.name,
			dir: v.dir,
			total: typeof v.total === 'number' ? v.total : photos.length,
			importedAtMs: typeof v.importedAtMs === 'number' ? v.importedAtMs : 0,
			persisted: typeof v.persisted === 'boolean' ? v.persisted : null,
			photos
		};
	} catch {
		return null;
	}
}

// ── IndexedDB handle store ─────────────────────────────────────────────

function openHandleDb(idb: IDBFactory): Promise<IDBDatabase> {
	return new Promise((resolve, reject) => {
		const req = idb.open(SAVER_DB_NAME, 1);
		req.onupgradeneeded = () => {
			if (!req.result.objectStoreNames.contains(HANDLE_STORE)) req.result.createObjectStore(HANDLE_STORE);
		};
		req.onsuccess = () => resolve(req.result);
		req.onerror = () => reject(req.error);
	});
}

/** One short transaction per call; the connection never stays open, so a
 *  factory reset's delete is never blocked by this tab. */
async function withHandleStore<T>(
	idb: IDBFactory,
	mode: IDBTransactionMode,
	use: (store: IDBObjectStore) => IDBRequest | void
): Promise<T | undefined> {
	const db = await openHandleDb(idb);
	try {
		return await new Promise<T | undefined>((resolve, reject) => {
			const tx = db.transaction(HANDLE_STORE, mode);
			const req = use(tx.objectStore(HANDLE_STORE));
			tx.oncomplete = () => resolve(req ? (req.result as T) : undefined);
			tx.onerror = () => reject(tx.error);
			tx.onabort = () => reject(tx.error);
		});
	} finally {
		db.close();
	}
}

/** The live folder's handle in the `crema-saver` IndexedDB database. */
export function idbHandleStore(idb: IDBFactory): SaverHandleStore {
	return {
		get: () => withHandleStore<FileSystemDirectoryHandle>(idb, 'readonly', (s) => s.get(HANDLE_KEY)),
		set: async (handle) => {
			await withHandleStore(idb, 'readwrite', (s) => s.put(handle, HANDLE_KEY));
		},
		clear: async () => {
			await withHandleStore(idb, 'readwrite', (s) => s.delete(HANDLE_KEY));
		}
	};
}

// ── Decoding ───────────────────────────────────────────────────────────

function loadImage(url: string): Promise<HTMLImageElement> {
	return new Promise((resolve, reject) => {
		const img = new Image();
		img.decoding = 'async';
		img.onload = () => resolve(img);
		img.onerror = () => reject(new Error('decode'));
		img.src = url;
	});
}

async function encodeCanvas(source: CanvasImageSource, width: number, height: number): Promise<Blob | null> {
	if (typeof OffscreenCanvas !== 'undefined') {
		const canvas = new OffscreenCanvas(width, height);
		const ctx = canvas.getContext('2d');
		if (ctx) {
			ctx.drawImage(source, 0, 0, width, height);
			const webp = await canvas.convertToBlob({ type: 'image/webp', quality: WEBP_QUALITY });
			if (webp.type === 'image/webp') return webp;
			return canvas.convertToBlob({ type: 'image/jpeg', quality: WEBP_QUALITY });
		}
	}
	if (typeof document === 'undefined') return null;
	const canvas = document.createElement('canvas');
	canvas.width = width;
	canvas.height = height;
	const ctx = canvas.getContext('2d');
	if (!ctx) return null;
	ctx.drawImage(source, 0, 0, width, height);
	const toBlob = (type: string) =>
		new Promise<Blob | null>((resolve) => canvas.toBlob(resolve, type, WEBP_QUALITY));
	// Safari's canvas encodes no WebP: it hands back PNG, so JPEG at 85 instead.
	const webp = await toBlob('image/webp');
	if (webp?.type === 'image/webp') return webp;
	return toBlob('image/jpeg');
}

/**
 * Decode `blob` at most `maxEdge` px on its long edge (EXIF rotation
 * applied) and re-encode it as WebP at 0.85 (JPEG where the browser encodes
 * no WebP). The header is read through an `<img>`, so a 50 MP photo is
 * decoded at screen size by `createImageBitmap`, not in full. `null` on any
 * failure.
 */
export async function downscaleToWebp(blob: Blob, maxEdge: number): Promise<Blob | null> {
	if (typeof URL === 'undefined' || typeof Image === 'undefined') return null;
	const url = URL.createObjectURL(blob);
	let bitmap: ImageBitmap | null = null;
	try {
		const img = await loadImage(url);
		if (!img.naturalWidth || !img.naturalHeight) return null;
		const [width, height] = saverImageSize(img.naturalWidth, img.naturalHeight, maxEdge);
		if (typeof createImageBitmap === 'function') {
			try {
				bitmap = await createImageBitmap(blob, { resizeWidth: width, resizeHeight: height, resizeQuality: 'high' });
			} catch {
				bitmap = null;
			}
		}
		return await encodeCanvas(bitmap ?? img, width, height);
	} catch {
		return null;
	} finally {
		bitmap?.close();
		URL.revokeObjectURL(url);
	}
}

// ── Defaults ───────────────────────────────────────────────────────────

function defaultPicker(): SaverPhotoLibraryDeps['showDirectoryPicker'] {
	const w = globalThis as unknown as {
		showDirectoryPicker?: (o: SaverDirectoryPickerOptions) => Promise<FileSystemDirectoryHandle>;
	};
	return typeof w.showDirectoryPicker === 'function' ? (o) => w.showDirectoryPicker!(o) : null;
}

async function defaultPrivateFiles(): Promise<FileSystemDirectoryHandle | undefined> {
	if (typeof navigator === 'undefined' || typeof navigator.storage?.getDirectory !== 'function') return undefined;
	return navigator.storage.getDirectory();
}

function defaultPersist(): (() => Promise<boolean>) | null {
	if (typeof navigator === 'undefined' || typeof navigator.storage?.persist !== 'function') return null;
	return () => navigator.storage.persist();
}

function defaultCanWrite(): boolean {
	const g = globalThis as unknown as { FileSystemFileHandle?: { prototype: object } };
	// No such class at all (a test DOM): leave it to the injected file system.
	return !g.FileSystemFileHandle || 'createWritable' in g.FileSystemFileHandle.prototype;
}

// ── The library ────────────────────────────────────────────────────────

/** The web saver's photo library. One per app: {@link getSaverPhotoLibrary}. */
export class SaverPhotoLibrary implements SaverPhotoSource {
	/** `live` where the browser can link a folder; `copy` elsewhere. */
	readonly mode: 'live' | 'copy';

	#folder = $state.raw<SaverFolderState>({ kind: 'loading' });
	#unsupported = $state.raw<string | null>(null);
	#newKeys = $state.raw<ReadonlySet<string>>(new Set());
	#unavailableKeys = $state.raw<ReadonlySet<string>>(new Set());
	#importing = $state.raw<SaverImportProgress | null>(null);
	#lastImport = $state.raw<SaverImportResult | null>(null);
	#copyIndex = $state.raw<CopyIndex | null>(null);

	readonly #handles: SaverHandleStore | null;
	readonly #privateFiles: () => Promise<FileSystemDirectoryHandle | undefined>;
	readonly #picker: SaverPhotoLibraryDeps['showDirectoryPicker'];
	readonly #decode: (blob: Blob, maxEdge: number) => Promise<Blob | null>;
	readonly #persist: (() => Promise<boolean>) | null;
	readonly #now: () => number;
	readonly #heic: boolean;
	/** Null: the core's cap. */
	readonly #cacheBytes: number | null;
	readonly #canWrite: boolean;

	#handle: FileSystemDirectoryHandle | null = null;
	#entries = new Map<string, Entry>();
	/** Every key listed since the baseline: a key not in it is new. */
	#seen = new Set<string>();
	#baselined = false;
	/** Bumped by a folder change or Forget: older reads write no cache. */
	#epoch = 0;
	/** Set by {@link stopWrites}: this library writes nothing more. */
	#halted = false;
	/** Rejects once {@link stopWrites} runs: a wait raced against it ends then. */
	#halt: Promise<never>;
	#haltNow: () => void = () => {};
	#lane: Promise<unknown> = Promise.resolve();
	#loading: Promise<void> | null = null;
	#cache: Map<string, CacheItem> | null = null;
	#slots = DECODE_SLOTS;
	#waiting: (() => void)[] = [];

	constructor(deps: SaverPhotoLibraryDeps = {}) {
		this.#picker = deps.showDirectoryPicker === undefined ? defaultPicker() : deps.showDirectoryPicker;
		this.mode = this.#picker ? 'live' : 'copy';
		this.#handles =
			deps.handles !== undefined
				? deps.handles
				: typeof indexedDB === 'undefined'
					? null
					: idbHandleStore(indexedDB);
		this.#privateFiles = deps.privateFiles ?? defaultPrivateFiles;
		this.#decode = deps.decode ?? downscaleToWebp;
		this.#persist = deps.persist === undefined ? defaultPersist() : deps.persist;
		this.#now = deps.now ?? Date.now;
		this.#heic = deps.heic ?? false;
		this.#cacheBytes = deps.cacheBytes ?? null;
		this.#canWrite = deps.canWriteFiles ?? defaultCanWrite();
		this.#halt = new Promise<never>((_, reject) => {
			this.#haltNow = () => reject(resetting());
		});
		this.#halt.catch(() => {});
		onStopSaverWrites(() => this.stopWrites());
	}

	/** Reactive. */
	get folder(): SaverFolderState {
		return this.#folder;
	}

	/** Why the Photos background can't work in this browser, or null. */
	get unsupportedReason(): string | null {
		return this.#unsupported;
	}

	/** Reactive: keys of photos added since the baseline and not yet marked seen. */
	get newPhotos(): ReadonlySet<string> {
		return this.#newKeys;
	}

	/** Reactive: keys of photos that couldn't be read. */
	get unavailable(): ReadonlySet<string> {
		return this.#unavailableKeys;
	}

	isNew(photo: SaverPhoto): boolean {
		return this.#newKeys.has(photo.key);
	}

	isUnavailable(photo: SaverPhoto): boolean {
		return this.#unavailableKeys.has(photo.key);
	}

	/** An import in progress, or null. */
	get importing(): SaverImportProgress | null {
		return this.#importing;
	}

	/** This session's last import, for the row. */
	get lastImport(): SaverImportResult | null {
		return this.#lastImport;
	}

	/** The browser's answer to `persist()` at the first import; null when not asked (or live). */
	get persisted(): boolean | null {
		return this.#copyIndex?.persisted ?? null;
	}

	/** Bytes of the copied photos. */
	get copiedBytes(): number {
		return this.#copyIndex?.photos.reduce((n, p) => n + p.bytes, 0) ?? 0;
	}

	/** Read the stored folder or copies once. Every other call waits for it. */
	load(): Promise<void> {
		this.#loading ??= this.#run(() => this.#loadNow());
		return this.#loading;
	}

	/** Resolves once every queued change and cache write has finished. */
	settled(): Promise<void> {
		return this.#lane.then(
			() => {},
			() => {}
		);
	}

	/**
	 * A factory reset is coming (`stopSaverWrites`): refuse every later
	 * change and cache write, drop the reads in flight, and resolve once the
	 * work already queued has ended, so nothing lands after the reset removes
	 * `crema-saver`.
	 */
	async stopWrites(): Promise<void> {
		this.#halted = true;
		this.#epoch++;
		this.#haltNow();
		await this.settled();
	}

	/** List the folder again; no permission prompt. */
	async refresh(): Promise<void> {
		await this.load();
		await this.#run(() => this.#refreshNow());
	}

	/** "Check now". */
	checkNow(): Promise<void> {
		return this.refresh();
	}

	/**
	 * "Choose folder" / "Change": call straight from a click (the picker needs
	 * one). False when cancelled or not available. Drops any copies.
	 */
	async chooseFolder(): Promise<boolean> {
		const pick = this.#picker;
		if (!pick) return false;
		let handle: FileSystemDirectoryHandle;
		try {
			handle = await pick({ mode: 'read', id: 'crema-saver', startIn: 'pictures' });
		} catch {
			// Cancelled, or no https / click.
			return false;
		}
		await this.load();
		return this.#run(async () => {
			const old = this.#handle;
			let same = false;
			if (old) {
				try {
					same = (await (old as unknown as ListableDir).isSameEntry?.(handle)) ?? false;
				} catch {
					same = false;
				}
			}
			try {
				await this.#handles?.set(handle);
			} catch {
				// Not kept across visits; it still works until the tab closes.
			}
			this.#handle = handle;
			this.#unsupported = null;
			if (!same) {
				this.#epoch++;
				await this.#dropOpfs(false).catch(() => {});
			}
			await this.#listLive();
			return true;
		});
	}

	/** "Allow": call straight from a click. Asks the browser for read access
	 *  again; true when granted (and the folder is listed). */
	async allow(): Promise<boolean> {
		const handle = this.#handle as (FileSystemDirectoryHandle & ListableDir) | null;
		if (this.#folder.kind !== 'needsPermission' || !handle) return false;
		let state: PermissionState = 'granted';
		try {
			if (handle.requestPermission) state = await handle.requestPermission({ mode: 'read' });
		} catch {
			return false;
		}
		if (state !== 'granted') return false;
		await this.refresh();
		return this.folder.kind === 'ready';
	}

	/**
	 * "Import a folder" / "Import again": the files of an
	 * `<input type="file" webkitdirectory>`. Top level only, newest 500,
	 * downscaled to `maxEdge` (the screen, at most 2560 px). Replaces the
	 * previous import only once every copy is written. Drops a linked folder.
	 */
	async importFiles(files: FileList | readonly File[], maxEdge: number = screenLongEdge()): Promise<SaverImportResult> {
		const list = Array.from(files as ArrayLike<File>);
		// Asked once, on the first import, as close to the click as possible.
		const askPersist =
			this.#persist && this.#folder.kind !== 'loading' && this.#copyIndex === null
				? this.#persist().catch(() => false)
				: null;
		let result: SaverImportResult;
		try {
			await this.load();
			result = await this.#run(() => this.#importNow(list, saverEdge(maxEdge), askPersist));
		} catch (e) {
			if (!this.#stopped()) throw e;
			// A factory reset is under way: nothing was copied.
			result = { copied: 0, skipped: 0, total: list.length, error: 'failed' };
		}
		this.#lastImport = result;
		return result;
	}

	/** Remove the folder link, the copies and the cache. */
	async forget(): Promise<void> {
		await this.load();
		await this.#run(async () => {
			this.#epoch++;
			this.#handle = null;
			try {
				await this.#handles?.clear();
			} catch {
				// A stale handle stays in IndexedDB; the next choice replaces it.
			}
			await this.#dropOpfs(true).catch(() => {});
			this.#copyIndex = null;
			this.#lastImport = null;
			this.#apply({ kind: 'none' });
		});
	}

	/** The photo at most `maxEdge` px on its long edge, from the cache when present. */
	async image(photo: SaverPhoto, maxEdge: number): Promise<Blob | null> {
		try {
			const entry = this.#entries.get(photo.key);
			if (!entry) return null;
			const edge = saverEdge(maxEdge);
			const epoch = this.#epoch;
			if (entry.kind === 'copy' && edge >= entry.record.edge) return await this.#readCopy(entry);
			const name = cacheName(photo.key, edge);
			const hit = await this.#cacheRead(name);
			if (hit) return hit;
			let source: Blob | null;
			let cacheable = true;
			if (entry.kind === 'live') {
				const file = await this.#liveFile(entry);
				source = file;
				// Replaced since the listing, or no date: show it, but don't cache
				// it under a key that names another version.
				cacheable =
					file !== null &&
					entry.photo.lastModified > 0 &&
					file.lastModified === entry.photo.lastModified &&
					file.size === entry.size;
			} else {
				source = await this.#readCopy(entry);
			}
			if (!source || epoch !== this.#epoch) return null;
			const out = await this.#decodeLimited(source, edge);
			if (!out || epoch !== this.#epoch) return null;
			if (cacheable) void this.#run(() => this.#cacheWrite(name, out, epoch)).catch(() => {});
			return out;
		} catch {
			return null;
		}
	}

	/** A settings thumbnail; marks the photo read or unavailable. */
	async thumbnail(photo: SaverPhoto): Promise<Blob | null> {
		const blob = await this.image(photo, SAVER_THUMB_EDGE);
		this.markRead(photo, blob !== null);
		return blob;
	}

	markRead(photo: SaverPhoto, ok: boolean): void {
		if (!this.#entries.has(photo.key)) return;
		const has = this.#unavailableKeys.has(photo.key);
		if (ok === !has) return;
		const next = new Set(this.#unavailableKeys);
		if (ok) next.delete(photo.key);
		else next.add(photo.key);
		this.#unavailableKeys = next;
	}

	/** "Mark new photos seen": these photos, or every one. */
	acknowledgeNew(photos?: Iterable<SaverPhoto>): void {
		if (!photos) {
			if (this.#newKeys.size > 0) this.#newKeys = new Set();
			return;
		}
		const next = new Set(this.#newKeys);
		for (const p of photos) next.delete(p.key);
		if (next.size !== this.#newKeys.size) this.#newKeys = next;
	}

	// ── internals ──

	/** Folder changes, imports, Forget and cache writes run one at a time. */
	#run<T>(work: () => Promise<T>): Promise<T> {
		const guarded = (): Promise<T> => (this.#stopped() ? Promise.reject(resetting()) : work());
		const next = this.#lane.then(guarded, guarded);
		this.#lane = next.catch(() => {});
		return next;
	}

	/** Settle like `p`, or reject as soon as a factory reset stops the writes. */
	#untilStopped<T>(p: Promise<T>): Promise<T> {
		return this.#stopped() ? Promise.reject(resetting()) : Promise.race([p, this.#halt]);
	}

	/** A factory reset is under way: no write may start. */
	#stopped(): boolean {
		return this.#halted || saverWritesStopped() || cremaWritesFrozen();
	}

	async #loadNow(): Promise<void> {
		if (this.mode === 'live') {
			if (!this.#handles) {
				this.#unsupported = SAVER_UNSUPPORTED_LIVE;
				this.#apply({ kind: 'none' });
				return;
			}
			let handle: FileSystemDirectoryHandle | undefined;
			try {
				handle = await this.#handles.get();
			} catch {
				handle = undefined;
			}
			if (handle) {
				this.#handle = handle;
				await this.#listLive();
				return;
			}
			// No linked folder: an import made here (importFiles drops the
			// link) still loads after a reload.
			const copies = this.#canWrite ? await this.#root() : undefined;
			if (copies) await this.#readCopies(copies, true);
			else this.#apply({ kind: 'none' });
			return;
		}
		const root = await this.#root();
		if (!root || !this.#canWrite) {
			this.#unsupported = SAVER_UNSUPPORTED_COPY;
			this.#apply({ kind: 'none' });
			return;
		}
		await this.#readCopies(root, true);
	}

	async #refreshNow(): Promise<void> {
		if (this.#handle) {
			await this.#listLive();
			return;
		}
		if (!this.#unsupported) {
			const root = await this.#root();
			if (root) await this.#readCopies(root, false);
		}
	}

	async #root(): Promise<FileSystemDirectoryHandle | undefined> {
		try {
			return await this.#privateFiles();
		} catch {
			return undefined;
		}
	}

	async #base(create: boolean): Promise<FileSystemDirectoryHandle | null> {
		const root = await this.#root();
		return root ? subdir(root, SAVER_OPFS_DIR, create) : null;
	}

	async #listLive(): Promise<void> {
		const handle = this.#handle;
		if (!handle) return;
		const name = handle.name;
		let permission: PermissionState = 'granted';
		try {
			const query = (handle as unknown as ListableDir).queryPermission;
			if (query) permission = await query.call(handle, { mode: 'read' });
		} catch {
			permission = 'prompt';
		}
		if (permission !== 'granted') {
			this.#apply({ kind: 'needsPermission', name });
			return;
		}
		try {
			const { found, total } = await listFolder(handle, this.#heic);
			if (this.#handle !== handle) return;
			const entries = new Map<string, Entry>();
			const photos: SaverPhoto[] = [];
			for (const f of found) {
				const photo: SaverPhoto = { key: liveKey(f.name, f.lastModified, f.size), name: f.name, lastModified: f.lastModified };
				photos.push(photo);
				entries.set(photo.key, { kind: 'live', photo, size: f.size });
			}
			this.#entries = entries;
			this.#apply({ kind: 'ready', name, live: true, photos, total, checkedAtMs: this.#now() });
		} catch (e) {
			const n = errorName(e);
			this.#apply(n === 'NotAllowedError' || n === 'SecurityError' ? { kind: 'needsPermission', name } : { kind: 'missing', name });
		}
	}

	async #liveFile(entry: LiveEntry): Promise<File | null> {
		const handle = this.#handle;
		if (!handle || this.#folder.kind !== 'ready') return null;
		return (await handle.getFileHandle(entry.photo.name)).getFile();
	}

	/** Read the copies' index; at load, also remove an unfinished import's leftovers. */
	async #readCopies(root: FileSystemDirectoryHandle, sweep: boolean): Promise<void> {
		let index: CopyIndex | null = null;
		const base = await subdir(root, SAVER_OPFS_DIR, false).catch(() => null);
		if (base) {
			const file = await readFile(base, COPIES_INDEX).catch(() => null);
			index = file ? parseCopyIndex(await file.text()) : null;
			if (sweep) await this.#sweepCopies(base, index?.dir ?? null).catch(() => {});
			// No folder linked and no copies: a cache left behind (a Forget or
			// a reset cut short) belongs to nothing.
			if (sweep && !index) await removeEntry(base, CACHE_DIR).catch(() => {});
		}
		this.#setCopies(index);
	}

	async #sweepCopies(base: FileSystemDirectoryHandle, keep: string | null): Promise<void> {
		const stale: string[] = [];
		for await (const entry of (base as unknown as ListableDir).values()) {
			if (entry.kind === 'directory' && entry.name.startsWith(COPIES_PREFIX) && entry.name !== keep) stale.push(entry.name);
		}
		for (const name of stale) await removeEntry(base, name);
	}

	#setCopies(index: CopyIndex | null): void {
		this.#copyIndex = index;
		if (!index) {
			this.#entries = new Map();
			this.#apply({ kind: 'none' });
			return;
		}
		const entries = new Map<string, Entry>();
		const photos: SaverPhoto[] = [];
		for (const record of index.photos) {
			const photo: SaverPhoto = { key: record.key, name: record.name, lastModified: record.lastModified };
			photos.push(photo);
			entries.set(photo.key, { kind: 'copy', photo, record, dir: index.dir });
		}
		this.#entries = entries;
		this.#apply({
			kind: 'ready',
			name: index.name,
			live: false,
			photos,
			total: index.total,
			checkedAtMs: index.importedAtMs
		});
	}

	async #readCopy(entry: CopyEntry): Promise<Blob | null> {
		const base = await this.#base(false);
		const dir = base ? await subdir(base, entry.dir, false) : null;
		return dir ? readBlob(dir, entry.record.file, 'image/webp') : null;
	}

	async #importNow(files: File[], edge: number, askPersist: Promise<boolean> | null): Promise<SaverImportResult> {
		// Top level only: `webkitRelativePath` is "Folder/photo.jpg".
		const topLevel = files.filter((f) => {
			const rel = f.webkitRelativePath ?? '';
			return rel === '' || rel.split('/').length <= 2;
		});
		const folderName = topLevel.find((f) => f.webkitRelativePath)?.webkitRelativePath.split('/')[0] ?? 'Imported photos';
		// Every image type is tried: HEIC copies where the browser decodes it.
		const images = topLevel.filter((f) => isSaverImage(f.name, f.type, true)).sort(newestFirst);
		const chosen = images.slice(0, saverPhotoCap());
		const total = images.length;
		if (this.#stopped()) return { copied: 0, skipped: 0, total, error: 'failed' };
		const base = this.#canWrite ? await this.#base(true).catch(() => null) : null;
		if (!base) return { copied: 0, skipped: 0, total, error: 'unsupported' };

		const dirName = `${COPIES_PREFIX}${this.#now().toString(36)}${Math.random().toString(36).slice(2, 6)}`;
		const records: CopyRecord[] = [];
		let skipped = 0;
		this.#importing = { done: 0, total: chosen.length };
		try {
			const dir = await base.getDirectoryHandle(dirName, { create: true });
			for (const [i, file] of chosen.entries()) {
				const out = await this.#decodeLimited(file, edge).catch(() => null);
				if (!out) {
					skipped++;
				} else {
					const name = `p${String(i).padStart(4, '0')}.webp`;
					if (this.#stopped()) throw resetting();
					await writeFile(dir, name, out);
					records.push({
						key: copyKey(file.name, file.lastModified, file.size),
						name: file.name,
						lastModified: file.lastModified,
						file: name,
						bytes: out.size,
						edge
					});
				}
				this.#importing = { done: i + 1, total: chosen.length };
			}
			const previous = this.#copyIndex;
			// The first import's answer is kept; asked here when the click came before the load.
			// The browser's persist() can wait on a prompt: a reset doesn't wait for it.
			const persisted = askPersist
				? await this.#untilStopped(askPersist)
				: previous
					? previous.persisted
					: this.#persist
						? await this.#untilStopped(this.#persist().catch(() => false))
						: null;
			const index: CopyIndex = {
				v: 1,
				name: folderName,
				dir: dirName,
				total,
				importedAtMs: this.#now(),
				persisted,
				photos: records
			};
			if (this.#stopped()) throw resetting();
			await writeFile(base, COPIES_INDEX, JSON.stringify(index));
			this.#epoch++;
			// A linked folder and copies are never both kept.
			this.#handle = null;
			await this.#handles?.clear().catch(() => {});
			if (previous && previous.dir !== dirName) await removeEntry(base, previous.dir).catch(() => {});
			await removeEntry(base, CACHE_DIR).catch(() => {});
			this.#cache = null;
			this.#setCopies(index);
			return { copied: records.length, skipped, total };
		} catch (e) {
			await removeEntry(base, dirName).catch(() => {});
			return { copied: 0, skipped, total, error: errorName(e) === 'QuotaExceededError' ? 'quota' : 'failed' };
		} finally {
			this.#importing = null;
		}
	}

	/** Remove the copies and the cache; `all` also removes the whole directory. */
	async #dropOpfs(all: boolean): Promise<void> {
		this.#cache = null;
		const root = await this.#root();
		if (!root) return;
		if (all) {
			await removeEntry(root, SAVER_OPFS_DIR);
			return;
		}
		const base = await subdir(root, SAVER_OPFS_DIR, false);
		if (base) await removeEntry(base, CACHE_DIR);
		if (base && this.#copyIndex) {
			await removeEntry(base, this.#copyIndex.dir);
			await removeEntry(base, COPIES_INDEX);
			this.#copyIndex = null;
		}
	}

	async #decodeLimited(blob: Blob, edge: number): Promise<Blob | null> {
		if (this.#slots > 0) this.#slots--;
		else await new Promise<void>((resolve) => this.#waiting.push(resolve));
		try {
			return await this.#decode(blob, edge);
		} finally {
			const next = this.#waiting.shift();
			if (next) next();
			else this.#slots++;
		}
	}

	async #cacheDir(create: boolean): Promise<FileSystemDirectoryHandle | null> {
		if (create && (!this.#canWrite || this.#stopped())) return null;
		const base = await this.#base(create);
		return base ? subdir(base, CACHE_DIR, create) : null;
	}

	async #cacheIndex(dir: FileSystemDirectoryHandle): Promise<Map<string, CacheItem>> {
		if (this.#cache) return this.#cache;
		const cache = new Map<string, CacheItem>();
		const file = await readFile(dir, CACHE_INDEX).catch(() => null);
		let parsed: Record<string, CacheItem> | null = null;
		if (file) {
			try {
				parsed = JSON.parse(await file.text()) as Record<string, CacheItem>;
			} catch {
				parsed = null;
			}
		}
		// The index may be behind the files (a write that landed before its
		// index): every cached file counts, at its file date when unknown.
		for await (const entry of (dir as unknown as ListableDir).values()) {
			if (entry.kind !== 'file' || !entry.name.endsWith('.webp')) continue;
			const known = parsed?.[entry.name];
			if (known && typeof known.bytes === 'number' && typeof known.usedAt === 'number') {
				cache.set(entry.name, { bytes: known.bytes, usedAt: known.usedAt });
				continue;
			}
			try {
				const f = await (entry as FileSystemFileHandle).getFile();
				cache.set(entry.name, { bytes: f.size, usedAt: f.lastModified });
			} catch {
				// Gone meanwhile.
			}
		}
		this.#cache = cache;
		return cache;
	}

	async #cacheRead(name: string): Promise<Blob | null> {
		try {
			const dir = await this.#cacheDir(false);
			if (!dir) return null;
			const blob = await readBlob(dir, name, 'image/webp');
			if (blob) {
				const item = this.#cache?.get(name);
				if (item) item.usedAt = this.#now();
			}
			return blob;
		} catch {
			return null;
		}
	}

	async #cacheWrite(name: string, blob: Blob, epoch: number): Promise<void> {
		if (epoch !== this.#epoch || this.#stopped()) return;
		const dir = await this.#cacheDir(true);
		if (!dir) return;
		const cache = await this.#cacheIndex(dir);
		if (epoch !== this.#epoch || this.#stopped()) return;
		await writeFile(dir, name, blob);
		cache.set(name, { bytes: blob.size, usedAt: this.#now() });
		// Least recently used out, never the one just written.
		const cap = this.#cacheBytes ?? saverCacheBytes();
		let bytes = 0;
		for (const item of cache.values()) bytes += item.bytes;
		const oldest = [...cache.entries()].filter(([n]) => n !== name).sort((a, b) => a[1].usedAt - b[1].usedAt);
		for (const [n, item] of oldest) {
			if (bytes <= cap) break;
			try {
				await removeEntry(dir, n);
				cache.delete(n);
				bytes -= item.bytes;
			} catch {
				// Held by another tab: try again next write.
			}
		}
		if (this.#stopped()) return;
		await writeFile(dir, CACHE_INDEX, JSON.stringify(Object.fromEntries(cache)));
	}

	/** Set the folder state and carry the session marks (Android's `refreshed`). */
	#apply(next: SaverFolderState): void {
		const members = keysOf(next);
		const newKeys = new Set<string>();
		for (const k of this.#newKeys) if (members.has(k)) newKeys.add(k);
		if (next.kind === 'ready') {
			for (const k of members) {
				if (this.#baselined && !this.#seen.has(k)) newKeys.add(k);
				this.#seen.add(k);
			}
		}
		// A folder waiting for permission isn't a baseline: after "Allow",
		// its photos aren't new.
		if (next.kind === 'ready' || next.kind === 'none' || next.kind === 'missing') this.#baselined = true;
		const unavailable = new Set<string>();
		for (const k of this.#unavailableKeys) if (members.has(k)) unavailable.add(k);
		if (next.kind !== 'ready') this.#entries = new Map();
		this.#folder = next;
		this.#newKeys = newKeys;
		this.#unavailableKeys = unavailable;
	}
}

let library: SaverPhotoLibrary | undefined;

/** The app's photo library, created and loaded on first use. */
export function getSaverPhotoLibrary(): SaverPhotoLibrary {
	if (!library) {
		library = new SaverPhotoLibrary();
		void library.load().catch(() => {});
	}
	return library;
}
