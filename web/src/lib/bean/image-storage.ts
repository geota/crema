/**
 * `#lib/bean/image-storage.js` — IndexedDB-backed store for bean photo blobs.
 *
 * Bean records keep a small string pointer in `Bean.imageRef` (e.g.
 * `"idb:bean-image:bean:<uuid>"`); the actual JPEG/PNG/etc bytes live
 * here. Mirrors `#lib/capture/store.js` field-for-field — IndexedDB
 * because blobs can be MB-scale (one user's BC export shipped a 2.2 MB
 * JPG); `localStorage` would be exhausted by the first bag.
 *
 * Crash-safety: the store auto-opens on first use, never holds a
 * connection beyond a single read/write transaction, and is safe to
 * call from any tab — IndexedDB serialises concurrent writes per
 * object-store transaction.
 *
 * GC: deleting a bag deletes its blob (`BeanLibraryStore.deleteBean`), and
 * the bag editor deletes the blobs a Save or Cancel leaves unreferenced.
 * Nothing deletes from a listing (#325): delete by ref.
 */

export const DB_NAME = 'crema-bean-images';
const DB_VERSION = 1;
const STORE = 'images';

/** Build the canonical ref string for a bean's image. */
export function refForBean(beanId: string): string {
	return `idb:bean-image:${beanId}`;
}

/**
 * A fresh ref for a photo picked in the bag editor: the draft points at it
 * until Save, so Cancel can drop it without touching the photo the bag has.
 */
export function draftRefForBean(beanId: string, nowMs = Date.now()): string {
	return `${refForBean(beanId)}#${nowMs.toString(36)}${Math.random().toString(36).slice(2, 6)}`;
}

/**
 * The key `bean`'s photo is under among the stored `keys`, or `null`: its
 * `imageRef`. A bag restored before the restore set that reference itself can
 * still carry another device's (Android's `file:bean-image:<id>`), which is
 * never a key here; its photo is under its own key ({@link refForBean}).
 * Another browser's `idb:` reference looks like one of ours, so that one is
 * not taken for the bag's own key: an older photo could be there.
 */
export function photoKey(bean: { id: string; imageRef: string | null }, keys: ReadonlySet<string>): string | null {
	const ref = bean.imageRef;
	if (!ref) return null;
	if (keys.has(ref)) return ref;
	const own = refForBean(bean.id);
	return !ref.startsWith(refForBean('')) && keys.has(own) ? own : null;
}

/** Open (or create / upgrade) the bean-images database. */
function openDb(): Promise<IDBDatabase> {
	return new Promise((resolve, reject) => {
		const req = indexedDB.open(DB_NAME, DB_VERSION);
		req.onupgradeneeded = () => {
			const db = req.result;
			if (!db.objectStoreNames.contains(STORE)) db.createObjectStore(STORE);
		};
		req.onsuccess = () => resolve(req.result);
		req.onerror = () => reject(req.error);
	});
}

function reqp<T>(req: IDBRequest<T>): Promise<T> {
	return new Promise((resolve, reject) => {
		req.onsuccess = () => resolve(req.result);
		req.onerror = () => reject(req.error);
	});
}

function txp(tx: IDBTransaction): Promise<void> {
	return new Promise((resolve, reject) => {
		tx.oncomplete = () => resolve();
		tx.onerror = () => reject(tx.error);
		tx.onabort = () => reject(tx.error);
	});
}

/**
 * Per-bean image store. One instance per app — see
 * {@link getBeanImageStore}.
 */
export class BeanImageStore {
	private dbPromise: Promise<IDBDatabase> | undefined;

	private getDb(): Promise<IDBDatabase> {
		if (!this.dbPromise) {
			const opening = openDb().then((db) => {
				// Factory reset deletes this database: close on request so the
				// delete is not blocked by this tab's cached connection.
				db.onversionchange = () => {
					db.close();
					if (this.dbPromise === opening) this.dbPromise = undefined;
				};
				return db;
			});
			this.dbPromise = opening;
		}
		return this.dbPromise;
	}

	/**
	 * Persist `blob` under `ref` (the [`refForBean`] convention),
	 * overwriting any previous image. Returns the same ref for
	 * caller-side convenience.
	 */
	async put(ref: string, blob: Blob): Promise<string> {
		const db = await this.getDb();
		const tx = db.transaction(STORE, 'readwrite');
		tx.objectStore(STORE).put(blob, ref);
		await txp(tx);
		return ref;
	}

	/** Fetch the image blob, or `null` if none stored. */
	async get(ref: string): Promise<Blob | null> {
		const db = await this.getDb();
		const tx = db.transaction(STORE, 'readonly');
		const v = await reqp<Blob | undefined>(tx.objectStore(STORE).get(ref));
		return v ?? null;
	}

	/** Drop one bean's image. */
	async delete(ref: string): Promise<void> {
		const db = await this.getDb();
		const tx = db.transaction(STORE, 'readwrite');
		tx.objectStore(STORE).delete(ref);
		await txp(tx);
	}

	/** Every stored ref. */
	async keys(): Promise<string[]> {
		const db = await this.getDb();
		const tx = db.transaction(STORE, 'readonly');
		return reqp(tx.objectStore(STORE).getAllKeys()) as Promise<string[]>;
	}
}

/** Process-wide singleton. */
let store: BeanImageStore | undefined;

/** Get the shared {@link BeanImageStore}, creating it on first call. */
export function getBeanImageStore(): BeanImageStore {
	if (!store) store = new BeanImageStore();
	return store;
}
