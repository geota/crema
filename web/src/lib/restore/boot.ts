/**
 * `#lib/restore/boot` — the restore marker at boot, wired to the real stores:
 * an interrupted restore says so, with Dismiss; a finished one runs the
 * deletes it owes once they're safe (see `marker.ts`). And the photo
 * references an earlier version's restore left ({@link repairRestoredPhotos}).
 */
import { getHistorySource } from '#lib/history-source/source.js';
import { getCaptureStore } from '#lib/capture/store.js';
import { getBeanStore } from '#lib/bean/index.js';
import { getBeanImageStore, photoKey, refForBean } from '#lib/bean/image-storage.js';
import { ordinaryLibraryWritable } from '#lib/history-db/recipe-capture.js';
import { toast } from '#lib/components/shared/toast.svelte.js';
import { RESTORE_LOCK, type LockManagerLike } from './tab-safety';
import { checkMarkerAtBoot, finishMarker, type MarkerBoot } from './marker';

/** Whether a restore runs: `crema-restore` is held. */
async function restoreLockHeld(): Promise<boolean> {
	const locks =
		typeof navigator !== 'undefined' && 'locks' in navigator
			? (navigator.locks as unknown as LockManagerLike & {
					query?: () => Promise<{ held?: { name?: string }[] }>;
				})
			: undefined;
	if (!locks?.query) return false;
	try {
		return ((await locks.query()).held ?? []).some((l) => l.name === RESTORE_LOCK);
	} catch {
		return false;
	}
}

/**
 * Bags an earlier version restored from an Android backup kept Android's photo
 * reference, so their photo, stored under the bag's own key, didn't show. Point
 * each at it, once: a repaired bag is not looked at again. When the photos can't be
 * read nothing changes, and the next start tries again. How many were repaired.
 */
export async function repairRestoredPhotos(): Promise<number> {
	const library = getBeanStore();
	const foreign = () => library.beans.filter((b) => b.imageRef && !b.imageRef.startsWith(refForBean('')));
	if (foreign().length === 0) return 0;
	let keys: Set<string>;
	try {
		keys = new Set(await getBeanImageStore().keys());
	} catch {
		return 0;
	}
	if (!ordinaryLibraryWritable()) return 0;
	// Read again: a bag can have changed meanwhile.
	const refs = new Map<string, string>();
	for (const b of foreign()) {
		const key = photoKey(b, keys);
		if (key && key !== b.imageRef) refs.set(b.id, key);
	}
	return refs.size > 0 && library.repairPhotoRefs(refs) ? refs.size : 0;
}

/** Run at each boot. */
export async function checkRestoreMarker(): Promise<MarkerBoot> {
	const history = getHistorySource();
	// The deletes go by "not listed", which only means something once the rows load.
	if (!(await history.readyWithin())) return { kind: 'waiting' };
	// Listed after the check that no restore runs, as the deletes read it.
	let listed: ReadonlySet<string> = new Set();
	const found = await checkMarkerAtBoot({
		restoreRunning: async () => {
			if (await restoreLockHeld()) return true;
			listed = await history.listedIds();
			return false;
		},
		listedShots: () => listed,
		listedBeans: () => new Set(getBeanStore().beans.map((b) => b.id)),
		shotsHealth: () => history.rowsHealth(),
		// The P3 store: a row's details went with its explicit delete, so only
		// the legacy backend's series go. `history.db`: the details a crash
		// left after a wipe's row delete (#310 R1w).
		deleteSeries: (id) => history.deleteOwed(id),
		deleteCapture: (id) => getCaptureStore().delete(id),
		deletePhoto: (beanId) => getBeanImageStore().delete(refForBean(beanId))
	});
	if (found.kind === 'interrupted') {
		toast.action(
			`Your last restore from ${found.backupName} didn't finish. Run it again to complete it.`,
			'Dismiss',
			() => void finishMarker(),
			60_000
		);
	}
	return found;
}
