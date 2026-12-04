/**
 * `#lib/history/deleted-shots` — the deleted-shots ledger (#723): what keeps a
 * deleted shot deleted when the same archive is imported again.
 *
 * An import knows a shot by its completion time to the second and its bag's
 * name (`imported_shot_plan`). A shot that never reached Visualizer is removed
 * outright here, and a tombstone goes once its remote delete lands, so neither
 * leaves a row to match. Every delete adds an entry here (the core's
 * `record_deleted_shots`: one per key, newest first, capped), and an import
 * passes the entries with the live rows as `existing`.
 *
 * On this device only (a `crema.*` key, so Erase all data wipes it), and not
 * in backups for now. Android keeps the same ledger.
 */
import type { DeletedShot, DeletingShot } from '#lib/core/crema-core.js';
import { recordDeletedShotsJson } from '#lib/wasm/de1_wasm.js';
import { readJson, writeJson } from '#lib/utils/storage.js';

/** localStorage key: the ledger, newest delete first. */
export const DELETED_SHOTS_KEY = 'crema.history.deletedShots.v1';

const validLedger = (v: unknown): v is DeletedShot[] =>
	Array.isArray(v) &&
	v.every(
		(e) =>
			e != null &&
			typeof e === 'object' &&
			typeof (e as DeletedShot).completedAt === 'number' &&
			typeof (e as DeletedShot).beanName === 'string' &&
			typeof (e as DeletedShot).deletedAt === 'number'
	);

/** The ledger's entries; each passes to `imported_shot_plan` as `existing`. */
export function deletedShots(): DeletedShot[] {
	return readJson<DeletedShot[]>(DELETED_SHOTS_KEY, [], { valid: validLedger });
}

/**
 * Note `shots` as deleted. Best-effort: a core or storage failure leaves the
 * ledger as it was (the delete itself has gone ahead).
 */
export function recordDeletedShots(shots: readonly DeletingShot[], nowMs: number = Date.now()): void {
	if (shots.length === 0) return;
	try {
		const ledger = JSON.parse(
			recordDeletedShotsJson(JSON.stringify({ ledger: deletedShots(), deleted: shots, nowMs }))
		) as DeletedShot[];
		writeJson(DELETED_SHOTS_KEY, ledger);
	} catch (err) {
		console.error('Deleted-shots ledger not updated', err);
	}
}
