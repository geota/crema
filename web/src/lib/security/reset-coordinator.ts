/**
 * `#lib/security/reset-coordinator.js` — keep a factory reset from being
 * undone by the live app (final review 05 N-3, 06 #12).
 *
 * Crema holds its settings, library and history in memory and writes them back
 * on the next change; a shot that completes reopens and refills IndexedDB. So
 * the resetting page revokes the sign-ins (which still needs the stored tokens
 * and the secret-box key), calls {@link freezeCremaWrites} just before the
 * wipe, and reloads as soon as the wipe returns, with no dialog in between.
 * What the user must still be told (a database something held open) travels
 * across the reload in a session report ({@link stashResetReport} /
 * {@link takeResetReport}).
 *
 * "Freeze" is enforced at the two storage entry points rather than in each of
 * the app's ~20 writers: `Storage.prototype.setItem` drops `crema.*` keys and
 * `indexedDB.open` refuses `crema-*` databases. It is never lifted — the tab
 * reloads — so it cannot leak into normal use.
 */

import { stopSaverWrites } from '#lib/saver/saver-writes.js';

/**
 * sessionStorage key for the post-reload report. Deliberately not a `crema.`
 * key: it is written after the wipe and must survive the freeze. It holds no
 * user data and is removed when read.
 */
export const RESET_REPORT_KEY = 'crema-reset-report';

const STORAGE_PREFIX = 'crema.';
const DATABASE_PREFIX = 'crema-';

/** What the reloaded tab tells the user. */
export interface ResetReport {
	/** Databases the browser did not delete in time (another tab held them). */
	databasesFailed: string[];
	/** Revocations that threw or timed out. */
	revokeFailures: number;
	/** The reset threw part-way: what it erased is unknown (#428). */
	failed?: boolean;
}

export interface FreezeTargets {
	/** Prototype whose `setItem` is wrapped (default `Storage.prototype`). */
	storageProto?: { setItem(key: string, value: string): void };
	/** IndexedDB factory whose `open` is wrapped (default the global one). */
	indexedDB?: IDBFactory;
}

let frozen = false;
/** Test seam: forget this module's state. */
export function resetCoordinatorForTest(): void {
	frozen = false;
}

/** Has this tab frozen its Crema writes (a reset is under way)? */
export function cremaWritesFrozen(): boolean {
	return frozen;
}

/**
 * Stop every Crema write in this tab: `crema.*` storage writes are dropped
 * and opening a `crema-*` database throws. Deletes and reads still work, so
 * the wipe itself runs. Idempotent. Never undone — the tab reloads.
 */
export function freezeCremaWrites(targets: FreezeTargets = {}): void {
	frozen = true;
	// The screensaver's photo writes go through the private file system,
	// which the wrappers below don't reach (#841).
	void stopSaverWrites();
	const proto =
		targets.storageProto ?? (typeof Storage === 'undefined' ? undefined : Storage.prototype);
	if (proto && !(proto.setItem as { cremaFrozen?: boolean }).cremaFrozen) {
		const setItem = proto.setItem;
		const guarded = function (this: unknown, key: string, value: string): void {
			if (String(key).startsWith(STORAGE_PREFIX)) return;
			setItem.call(this, key, value);
		};
		(guarded as { cremaFrozen?: boolean }).cremaFrozen = true;
		proto.setItem = guarded;
	}
	const idb = targets.indexedDB ?? (typeof indexedDB === 'undefined' ? undefined : indexedDB);
	if (idb && !(idb.open as { cremaFrozen?: boolean }).cremaFrozen) {
		const open = idb.open.bind(idb);
		const guarded = (name: string, version?: number): IDBOpenDBRequest => {
			if (String(name).startsWith(DATABASE_PREFIX)) {
				throw new DOMException('Crema is resetting; storage is closed', 'InvalidStateError');
			}
			return version === undefined ? open(name) : open(name, version);
		};
		(guarded as { cremaFrozen?: boolean }).cremaFrozen = true;
		idb.open = guarded;
	}
}

/** Keep the outcome for the reloaded page. Best-effort. */
export function stashResetReport(report: ResetReport, storage: Storage | undefined = sessionStorage): void {
	try {
		storage?.setItem(RESET_REPORT_KEY, JSON.stringify(report));
	} catch {
		// Storage disabled: the reset still happened; only the notice is lost.
	}
}

/**
 * Run the wipe and keep its outcome for the reloaded page. A wipe that throws
 * is kept as failed, so the reload doesn't pass it off as done (#428).
 */
export async function wipeAndReport(
	wipe: () => Promise<Pick<ResetReport, 'databasesFailed' | 'revokeFailures'>>,
	storage: Storage | undefined = sessionStorage
): Promise<void> {
	try {
		const { databasesFailed, revokeFailures } = await wipe();
		stashResetReport({ databasesFailed, revokeFailures }, storage);
	} catch (e) {
		console.error('Factory reset failed', e);
		stashResetReport({ databasesFailed: [], revokeFailures: 0, failed: true }, storage);
	}
}

/** Read and remove the report a reset left before reloading, if any. */
export function takeResetReport(storage: Storage | undefined = sessionStorage): ResetReport | null {
	try {
		const raw = storage?.getItem(RESET_REPORT_KEY);
		if (raw == null) return null;
		storage?.removeItem(RESET_REPORT_KEY);
		const parsed = JSON.parse(raw) as Partial<ResetReport>;
		return {
			databasesFailed: Array.isArray(parsed.databasesFailed) ? parsed.databasesFailed.map(String) : [],
			revokeFailures: typeof parsed.revokeFailures === 'number' ? parsed.revokeFailures : 0,
			...(parsed.failed === true ? { failed: true } : {})
		};
	} catch {
		return null;
	}
}

/** The notice for a report, or null when everything went through. */
export function resetReportMessage(report: ResetReport): string | null {
	if (report.failed) {
		return (
			'Factory reset stopped before it finished, so some Crema data may still be ' +
			'on this device. Run Factory reset again.'
		);
	}
	if (report.databasesFailed.length > 0) {
		return (
			'Crema was open in another tab or window, so part of the stored data ' +
			'(shot telemetry, captures or bag photos) could not be deleted. ' +
			'Close the other Crema tabs, then run Factory reset again.'
		);
	}
	if (report.revokeFailures > 0) {
		return (
			'Crema was reset, but Visualizer or Google Drive could not be reached to revoke ' +
			'its access. Remove Crema from the connected apps on those services to be sure.'
		);
	}
	return null;
}
