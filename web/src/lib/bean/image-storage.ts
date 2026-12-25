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

const REF_PREFIX = refForBean('');

/**
 * The key a bag's photo is kept under here. Android's backup names its own
 * file (`file:bean-image:<id>`), and a bag keeps the ref it was restored with;
 * the restore puts every photo under {@link refForBean}.
 */
export function storedRef(ref: string): string {
	return ref.startsWith(REF_PREFIX) ? ref : refForBean(ref.replace(/^(?:file:)?bean-image:/, ''));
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

	/**
	 * Fetch the image blob a bag's `imageRef` names, or `null` if none stored.
	 * Every reader comes through here, so a bag restored from Android, or with
	 * a ref from another browser's bag editor ({@link draftRefForBean}), finds
	 * the photo the restore put under {@link refForBean}.
	 */
	async get(ref: string): Promise<Blob | null> {
		const db = await this.getDb();
		const images = db.transaction(STORE, 'readonly').objectStore(STORE);
		const key = storedRef(ref);
		const v = await reqp<Blob | undefined>(images.get(key));
		if (v) return v;
		const draft = key.lastIndexOf('#');
		return draft < 0 ? null : ((await reqp<Blob | undefined>(images.get(key.slice(0, draft)))) ?? null);
	}

	/** Drop the image under `ref`'s own key, never the one a draft ref falls back to. */
	async delete(ref: string): Promise<void> {
		const db = await this.getDb();
		const tx = db.transaction(STORE, 'readwrite');
		tx.objectStore(STORE).delete(storedRef(ref));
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
