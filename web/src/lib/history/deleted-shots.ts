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
 *
 * An entry also holds the shot's id (#1013), so a Merge restore leaves out
 * that very shot; such an entry is kept under its id. A ledger some of which
 * couldn't be read is reported ({@link readDeletedShots}), and Merge is
 * refused, on every load until Erase all data (#1034 W8).
 */
import type { DeletedShot, DeletingShot } from '#lib/core/crema-core.js';
import { recordDeletedShotsJson } from '#lib/wasm/de1_wasm.js';
import { hasKeptAside, readJson, readStored, writeStore } from '#lib/utils/storage.js';

/** localStorage key of the single list an earlier version kept, newest delete first. */
export const DELETED_SHOTS_KEY = 'crema.history.deletedShots.v1';

/** localStorage prefix of the ledger's entries, one key each. */
export const DELETED_SHOT_PREFIX = 'crema.history.deletedShot:';

const validEntry = (e: unknown): e is DeletedShot =>
	e != null &&
	typeof e === 'object' &&
	typeof (e as DeletedShot).completedAt === 'number' &&
	typeof (e as DeletedShot).beanName === 'string' &&
	typeof (e as DeletedShot).deletedAt === 'number' &&
	((e as DeletedShot).shotId === undefined || typeof (e as DeletedShot).shotId === 'string');

const validLedger = (v: unknown): v is DeletedShot[] => Array.isArray(v) && v.every(validEntry);

/**
 * The key an entry is kept under. Its fields come out of the core already
 * normalised, so this is the core's dedupe key: one shot, one key. An entry
 * with an id is kept under the id (#1013): two shots in one second are two.
 */
const entryKey = (e: DeletedShot): string =>
	e.shotId ? `${DELETED_SHOT_PREFIX}id:${e.shotId}` : `${DELETED_SHOT_PREFIX}${e.completedAt}|${e.beanName}`;

/** The core's rule: `ledger` with `deleted` added, one per key, newest first, capped. */
const fold = (
	ledger: readonly DeletedShot[],
	deleted: readonly DeletingShot[],
	nowMs: number,
	restored: readonly DeletedShot[] = []
): DeletedShot[] => JSON.parse(recordDeletedShotsJson(JSON.stringify({ ledger, deleted, nowMs, restored }))) as DeletedShot[];

/** The stored entries by key, the keys under the prefix that don't read, and whether storage failed. */
function scanEntries(): { entries: Map<string, DeletedShot>; unreadable: string[]; failed: boolean } {
	const entries = new Map<string, DeletedShot>();
	const unreadable: string[] = [];
	let failed = false;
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
		failed = true;
	}
	return { entries, unreadable, failed };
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
 * Drop the entries the core's cap leaves out (the oldest deletes). Only keys
 * this scan saw: one another tab wrote since is left alone. An entry that
 * doesn't read stays where it is (#1034 W8): it is how every later load,
 * not only this one, knows the ledger may be missing a delete. Erase all
 * data removes it.
 */
function pruneEntries(nowMs: number): void {
	const { entries } = scanEntries();
	const kept = new Set(fold([...entries.values()], [], nowMs).map(entryKey));
	for (const k of entries.keys()) {
		if (!kept.has(k)) localStorage.removeItem(k);
	}
}

/**
 * Whether this load found any of the ledger unreadable. It stays set for the
 * load, and the next load finds the same: an unreadable entry is kept, and a
 * bad legacy list's copy kept aside counts too (#1013, #1034 W8). Erase all
 * data clears both.
 */
let unreadableThisLoad = false;

/**
 * The ledger's entries, and whether some of it couldn't be read this load:
 * then the entries may be missing deletes, and a Merge restore is refused.
 */
export function readDeletedShots(): { entries: DeletedShot[]; unavailable: boolean } {
	// One read of the legacy list; only a damaged one goes through readJson,
	// which keeps it aside (or refuses writes to it) as before.
	const stored = readStored(DELETED_SHOTS_KEY);
	let legacy: DeletedShot[] = [];
	if (stored.kind === 'loaded' && validLedger(stored.value)) {
		legacy = stored.value;
	} else if (stored.kind !== 'absent') {
		unreadableThisLoad = true;
		legacy = readJson<DeletedShot[]>(DELETED_SHOTS_KEY, [], { valid: validLedger });
	}
	// A bad legacy list an earlier load kept aside: the deletes it held are lost.
	if (hasKeptAside(DELETED_SHOTS_KEY)) unreadableThisLoad = true;
	const scan = scanEntries();
	if (scan.failed || scan.unreadable.length > 0) unreadableThisLoad = true;
	const entries = [...legacy, ...scan.entries.values()];
	let folded = entries;
	try {
		folded = fold(entries, [], Date.now());
	} catch (err) {
		console.error('Deleted-shots ledger not folded', err);
	}
	return { entries: folded, unavailable: unreadableThisLoad };
}

/** The ledger's entries; each passes to `imported_shot_plan` as `deleted`. */
export function deletedShots(): DeletedShot[] {
	return readDeletedShots().entries;
}

/** Test seam: a fresh load. */
export function resetDeletedShotsForTest(): void {
	unreadableThisLoad = false;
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
