/**
 * `#lib/history/deleted-shots` — the deleted-shots ledger (#723): what keeps a
 * deleted shot deleted when the same archive is imported again.
 *
 * An import knows a shot by its completion time to the second and its bag's
 * name (`imported_shot_plan`). A shot that never reached Visualizer is removed
 * outright here, and a tombstone goes once its remote delete lands, so neither
 * leaves a row to match. Every delete adds an entry here (the core's
 * `record_deleted_shots`: one per key, newest first, capped), and an import
 * passes the entries as `deleted`, with the tombstones: a copy of one is
 * left out, and the import's summary counts it.
 *
 * One `localStorage` key per entry, named by the core's dedupe key, so two
 * tabs deleting at once never write one list over the other's (#729, as the
 * archive tombstones do, #420 FC3-N3). A read folds the entries through the
 * core for the order and the cap. The single list an earlier version kept
 * ({@link DELETED_SHOTS_KEY}) is still read, and moved into entries at the
 * next delete.
 *
 * On this device (`crema.*` keys, so Erase all data wipes them), and in
 * backups (#944, X28): a restore adds the backup's entries to these
 * ({@link restoreDeletedShots}). Android keeps the same ledger.
 */
import type { DeletedShot, DeletingShot } from '#lib/core/crema-core.js';
import { recordDeletedShotsJson } from '#lib/wasm/de1_wasm.js';
import { readJson, writeStore } from '#lib/utils/storage.js';

/** localStorage key of the single list an earlier version kept, newest delete first. */
export const DELETED_SHOTS_KEY = 'crema.history.deletedShots.v1';

/** localStorage prefix of the ledger's entries, one key each. */
export const DELETED_SHOT_PREFIX = 'crema.history.deletedShot:';

const validEntry = (e: unknown): e is DeletedShot =>
	e != null &&
	typeof e === 'object' &&
	typeof (e as DeletedShot).completedAt === 'number' &&
	typeof (e as DeletedShot).beanName === 'string' &&
	typeof (e as DeletedShot).deletedAt === 'number';

const validLedger = (v: unknown): v is DeletedShot[] => Array.isArray(v) && v.every(validEntry);

/**
 * The key an entry is kept under. Its fields come out of the core already
 * normalised, so this is the core's dedupe key: one shot, one key.
 */
const entryKey = (e: DeletedShot): string => `${DELETED_SHOT_PREFIX}${e.completedAt}|${e.beanName}`;

/** The core's rule: `ledger` with `deleted` added, one per key, newest first, capped. */
const fold = (
	ledger: readonly DeletedShot[],
	deleted: readonly DeletingShot[],
	nowMs: number,
	restored: readonly DeletedShot[] = []
): DeletedShot[] => JSON.parse(recordDeletedShotsJson(JSON.stringify({ ledger, deleted, nowMs, restored }))) as DeletedShot[];

/** The stored entries by key, and the keys under the prefix that don't read. */
function scanEntries(): { entries: Map<string, DeletedShot>; unreadable: string[] } {
	const entries = new Map<string, DeletedShot>();
	const unreadable: string[] = [];
	try {
		for (let i = 0; i < localStorage.length; i++) {
			const k = localStorage.key(i);
			if (!k?.startsWith(DELETED_SHOT_PREFIX)) continue;
			const v = readEntry(k);
			if (v) entries.set(k, v);
			else unreadable.push(k);
		}
	} catch {
		// None readable: the ledger reads as what the legacy list holds.
	}
	return { entries, unreadable };
}

function readEntry(key: string): DeletedShot | undefined {
	try {
		const v: unknown = JSON.parse(localStorage.getItem(key) ?? 'null');
		return validEntry(v) ? v : undefined;
	} catch {
		return undefined;
	}
}

/** Whether a full disk was already reported this load: once is enough. */
let quotaReported = false;

/**
 * Keep `entry` under its key, unless the one already there is the newer
 * delete (the core's fold picks). Only this one key is written. Whether the
 * key now holds it or a newer delete: false when the write didn't land.
 */
function keepEntry(entry: DeletedShot, nowMs: number): boolean {
	const key = entryKey(entry);
	const held = readEntry(key);
	const [win] = held ? fold([held, entry], [], nowMs) : [entry];
	if (!win || (held && win.deletedAt === held.deletedAt)) return true;
	const result = writeStore(key, win, !quotaReported);
	if (result === 'quota') quotaReported = true;
	return result === 'ok';
}

/**
 * Move the earlier version's single list into entries. The list goes only
 * once every entry landed, and only if no other tab wrote it meanwhile: a tab
 * still on that version, mid-upgrade, keeps its delete, and the next pass
 * moves it.
 */
function moveLegacyList(nowMs: number): void {
	const raw = localStorage.getItem(DELETED_SHOTS_KEY);
	if (raw == null) return;
	let legacy: unknown;
	try {
		legacy = JSON.parse(raw);
	} catch {
		return; // Left for the read, which keeps an unreadable value aside.
	}
	if (!validLedger(legacy)) return;
	let moved = true;
	for (const e of fold(legacy, [], nowMs)) moved = keepEntry(e, nowMs) && moved;
	// A write that didn't land (a full disk) keeps the list for the next pass.
	if (moved && localStorage.getItem(DELETED_SHOTS_KEY) === raw) localStorage.removeItem(DELETED_SHOTS_KEY);
}

/**
 * Drop the entries the core's cap leaves out (the oldest deletes) and any
 * that don't read. Only keys this scan saw: one another tab wrote since is
 * left alone.
 */
function pruneEntries(nowMs: number): void {
	const { entries, unreadable } = scanEntries();
	const kept = new Set(fold([...entries.values()], [], nowMs).map(entryKey));
	for (const k of [...entries.keys(), ...unreadable]) {
		if (!kept.has(k)) localStorage.removeItem(k);
	}
}

/** The ledger's entries; each passes to `imported_shot_plan` as `deleted`. */
export function deletedShots(): DeletedShot[] {
	const legacy = readJson<DeletedShot[]>(DELETED_SHOTS_KEY, [], { valid: validLedger });
	const entries = [...legacy, ...scanEntries().entries.values()];
	try {
		return fold(entries, [], Date.now());
	} catch (err) {
		console.error('Deleted-shots ledger not folded', err);
		return entries;
	}
}

/**
 * Note `shots` as deleted. Best-effort: a core or storage failure leaves the
 * ledger as it was (the delete itself has gone ahead).
 */
export function recordDeletedShots(shots: readonly DeletingShot[], nowMs: number = Date.now()): void {
	if (shots.length === 0) return;
	try {
		// Folded with the ledger as it stands, so a new entry's time is never
		// older than one held (the core's rule for a clock that jumped back,
		// #729); only the deleted shots' own keys are written.
		const keys = new Set(fold([], shots, nowMs).map(entryKey));
		for (const e of fold(deletedShots(), shots, nowMs)) if (keys.has(entryKey(e))) keepEntry(e, nowMs);
		moveLegacyList(nowMs);
		pruneEntries(nowMs);
	} catch (err) {
		console.error('Deleted-shots ledger not updated', err);
	}
}

/**
 * Add a backup's ledger to this device's (#944, X28): each entry, keyed again
 * by the core, is kept unless the one held is the newer delete; nothing held
 * is removed but what the cap leaves out. Whether every write landed.
 */
export function restoreDeletedShots(entries: readonly DeletedShot[], nowMs: number = Date.now()): boolean {
	try {
		let landed = true;
		// As restored entries: a time past now is held to now (#956 review).
		for (const e of fold([], [], nowMs, entries)) landed = keepEntry(e, nowMs) && landed;
		moveLegacyList(nowMs);
		pruneEntries(nowMs);
		return landed;
	} catch (err) {
		console.error('Deleted-shots ledger not restored', err);
		return false;
	}
}

/** A backup's `deletedShots` line (`{entries}`, read by the core) as entries, or null. */
export function deletedShotsLine(value: unknown): DeletedShot[] | null {
	const entries = (value as { entries?: unknown } | null)?.entries;
	return validLedger(entries) ? entries : null;
}
