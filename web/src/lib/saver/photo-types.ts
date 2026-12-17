/**
 * The web saver's photo contract (SS3, #841): what the saver and the
 * settings rows read from the photo library, whatever the source.
 *
 * Two sources, never both (`screensaver-modes.md` "Web: a folder handle, or a
 * copied folder"):
 *  - **live**: a `FileSystemDirectoryHandle` from `showDirectoryPicker`
 *    (Chromium), kept in IndexedDB and listed again while the saver is up;
 *  - **copied**: a one-time `webkitdirectory` import, downscaled into OPFS
 *    (Safari, Firefox).
 *
 * Photos never leave the device and are not in backups (D1).
 */

/** One photo the saver can show. `key` is stable for one version of one
 *  file (a photo replaced in place gets a new key). */
export interface SaverPhoto {
	readonly key: string;
	/** The file name, for the thumbnail's label only. */
	readonly name: string;
	/** `File.lastModified`, ms: the newest-first order and the cache key. */
	readonly lastModified: number;
}

/** The folder, as the settings row and the saver see it. */
export type SaverFolderState =
	/** Not read yet (boot). */
	| { readonly kind: 'loading' }
	/** Nothing chosen or imported. */
	| { readonly kind: 'none' }
	/** A live folder whose permission lapsed: a click on "Allow" asks again.
	 *  The saver shows the clock meanwhile, never an error. */
	| { readonly kind: 'needsPermission'; readonly name: string }
	/** A live folder that was moved or deleted. */
	| { readonly kind: 'missing'; readonly name: string }
	| {
			readonly kind: 'ready';
			readonly name: string;
			/** A live handle (true) or a copied import (false). */
			readonly live: boolean;
			/** Newest first, at most {@link SAVER_PHOTO_CAP}. */
			readonly photos: readonly SaverPhoto[];
			/** Images in the folder, before the cap. */
			readonly total: number;
			/** `Date.now()` of the last listing or import. */
			readonly checkedAtMs: number;
	  };

/** The carousel uses the newest 500 photos. */
export const SAVER_PHOTO_CAP = 500;

/** A live folder is listed again this often while the saver is up. */
export const SAVER_RELIST_MS = 15 * 60_000;

/** What the saver needs from the library. */
export interface SaverPhotoSource {
	/** Reactive. */
	readonly folder: SaverFolderState;
	/** List the folder again (no permission prompt; a lapsed permission turns
	 *  the state into `needsPermission`). */
	refresh(): Promise<void>;
	/** The photo downscaled so its long edge is at most `maxEdge` px (from the
	 *  OPFS cache when present), or `null` when it can't be read or decoded. */
	image(photo: SaverPhoto, maxEdge: number): Promise<Blob | null>;
	/** A photo the saver tried to show: read or not (the settings badge). */
	markRead(photo: SaverPhoto, ok: boolean): void;
}

/** The IndexedDB database that keeps the live folder's handle. A factory
 *  reset deletes it (`#lib/security/factory-reset`). */
export const SAVER_DB_NAME = 'crema-saver';

/** The origin-private directory with the copied photos and the decode
 *  cache. A factory reset removes it. */
export const SAVER_OPFS_DIR = 'crema-saver';
