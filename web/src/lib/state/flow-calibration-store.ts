/**
 * Persistence for the core's flow-calibration ledger (#673,
 * `de1_domain::flow_calibration`) — an opaque core-owned JSON blob in
 * localStorage, seeded at boot, saved after every completed shot, and carried
 * in backups. Measure only: nothing here reaches the DE1.
 *
 * A stored blob that no longer parses is quarantined rather than lost, as the
 * SAW model's is (`saw-model-store.ts`): the core starts a fresh ledger and
 * hands back the raw text, which is copied to
 * {@link FLOW_CALIBRATION_QUARANTINE_KEY} before the store is cleared.
 */
import type { SawModelLoad } from '#lib/core/crema-core.js';
import { followOtherTabs, isJsonObject, noteStoreHealth, storeHealth, writeRaw } from '#lib/utils/storage.js';

/** localStorage key for the persisted ledger blob. */
export const FLOW_CALIBRATION_KEY = 'crema.flow-calibration.v1';
/** Where a blob that failed to parse is kept aside (newest capture wins). */
export const FLOW_CALIBRATION_QUARANTINE_KEY = `${FLOW_CALIBRATION_KEY}.corrupt`;
/** ISO-8601 time the quarantined blob was captured. */
export const FLOW_CALIBRATION_QUARANTINE_AT_KEY = `${FLOW_CALIBRATION_KEY}.corruptAt`;

/** The core calls the store needs. */
export interface FlowCalibrationCore {
	flowCalibrationJson(): Promise<string>;
	loadFlowCalibrationJson(json: string | null): Promise<SawModelLoad>;
	/** A restore's merge (#697); `false` changes nothing. */
	mergeFlowCalibrationJson?(json: string): Promise<boolean>;
	/** The bridge's panic-reset count (absent on test doubles). */
	panicRecoveries?(): number;
}

/** The core the ledger was seeded into, so a restore can seed it again. */
let liveCore: FlowCalibrationCore | null = null;
/**
 * Whether the core holds the stored ledger. Until it does (before the startup
 * seed, and after a panic reset gave the bridge a fresh, empty core) a save
 * would write an empty ledger over the stored rows, so none is made.
 */
let seeded = false;
/**
 * The bridge's panic-reset count when the ledger was seeded: a save after a
 * reset that nothing has re-seeded yet (a trap caught mid-commit, before the
 * recovery watch saw it) would save the fresh core's empty ledger (#697).
 */
let seededRecoveries = 0;
/** Stops following other tabs' saves (#697). */
let unfollow: (() => void) | null = null;

/** The stored blob (raw JSON text), or `null` when nothing is stored. */
export function readFlowCalibrationBlob(): string | null {
	if (typeof localStorage === 'undefined') return null;
	try {
		const raw = localStorage.getItem(FLOW_CALIBRATION_KEY);
		// A ledger kept aside at the seed stays `damaged` for the session, as
		// a store's load says.
		if (storeHealth(FLOW_CALIBRATION_KEY) !== 'damaged') {
			noteStoreHealth(FLOW_CALIBRATION_KEY, raw == null ? 'absent' : 'ok');
		}
		return raw;
	} catch {
		noteStoreHealth(FLOW_CALIBRATION_KEY, 'unavailable');
		return null;
	}
}

/** The core still holds what was seeded into it. */
function holdsTheSeed(core: FlowCalibrationCore): boolean {
	return seeded && (core.panicRecoveries?.() ?? 0) === seededRecoveries;
}

/**
 * Save the core's ledger. Nothing is saved while `replaying` (a replay's rows
 * are never the device's), before the core holds the stored ledger, or after
 * a panic reset until it holds it again. Storage failures are swallowed: the
 * next shot retries.
 */
export async function saveFlowCalibration(
	core: FlowCalibrationCore,
	{ replaying = false }: { replaying?: boolean } = {}
): Promise<void> {
	if (replaying || !holdsTheSeed(core)) return;
	const blob = await core.flowCalibrationJson();
	if (!holdsTheSeed(core)) return;
	writeRaw(FLOW_CALIBRATION_KEY, blob);
}

/**
 * Seed the core's ledger from `blob` (localStorage by default, or a restored
 * backup's), quarantining a corrupt one. Returns the core's verdict.
 */
export async function seedFlowCalibration(
	core: FlowCalibrationCore,
	blob: string | null = readFlowCalibrationBlob(),
	now: () => Date = () => new Date()
): Promise<SawModelLoad> {
	liveCore = core;
	seeded = false;
	followOtherTabsLedger(core);
	const outcome = await core.loadFlowCalibrationJson(blob);
	seeded = true;
	seededRecoveries = core.panicRecoveries?.() ?? 0;
	if (outcome.type === 'Corrupt') {
		noteStoreHealth(FLOW_CALIBRATION_KEY, 'damaged');
		try {
			localStorage.setItem(FLOW_CALIBRATION_QUARANTINE_KEY, outcome.content.raw);
			localStorage.setItem(FLOW_CALIBRATION_QUARANTINE_AT_KEY, now().toISOString());
			localStorage.removeItem(FLOW_CALIBRATION_KEY);
			console.warn(
				`[flow-cal] Corrupt ${FLOW_CALIBRATION_KEY}: ${outcome.content.error} — quarantined at ` +
					`${FLOW_CALIBRATION_QUARANTINE_KEY}, the ledger starts fresh`
			);
		} catch {
			// Never delete the original when no copy was made.
			console.warn(`[flow-cal] Corrupt ${FLOW_CALIBRATION_KEY}: quarantine write failed`);
		}
	}
	return outcome;
}

/** The stored ledger as an object, for a backup; `null` when absent or unreadable. */
export function flowCalibrationForBackup(): Record<string, unknown> | null {
	const raw = readFlowCalibrationBlob();
	if (raw == null) return null;
	try {
		const v: unknown = JSON.parse(raw);
		return typeof v === 'object' && v !== null && !Array.isArray(v) ? (v as Record<string, unknown>) : null;
	} catch {
		return null;
	}
}

/** Rows in the stored ledger, across machines (a restore plan's `flowCalibrationRows`). */
export function flowCalibrationRowCount(): number {
	const machines = flowCalibrationForBackup()?.machines;
	if (typeof machines !== 'object' || machines === null) return 0;
	let rows = 0;
	for (const m of Object.values(machines as Record<string, unknown>)) {
		const r = (m as { rows?: unknown } | null)?.rows;
		if (Array.isArray(r)) rows += r.length;
	}
	return rows;
}

/**
 * Another tab saved the ledger (#697): this tab's core takes it, so a tab that
 * later takes the DE1 link, or saves after a restore elsewhere, never saves a
 * stale ledger over rows another tab added. A blob the core can't read stops
 * this tab's saves until a reload quarantines it.
 */
function followOtherTabsLedger(core: FlowCalibrationCore): void {
	unfollow?.();
	unfollow = followOtherTabs(FLOW_CALIBRATION_KEY, isJsonObject, (value) => {
		seeded = false;
		void core
			.loadFlowCalibrationJson(JSON.stringify(value))
			.then((outcome) => {
				if (outcome.type === 'Corrupt') {
					console.warn(`[flow-cal] Another tab's ${FLOW_CALIBRATION_KEY} doesn't read; saves stop until a reload`);
					return;
				}
				seeded = true;
				seededRecoveries = core.panicRecoveries?.() ?? 0;
			})
			.catch(() => undefined);
	});
}

/** Outcome of a restore's attempted calibration write, not a plan verdict. */
export type FlowCalibrationRestoreResult = 'applied' | 'kept' | 'failed';

/**
 * A restored backup's ledger. With `merge` (a merge into a ledger with rows,
 * #697) it's merged into the running core's and the result stored; otherwise
 * it's stored and seeded into the running core, so the next shot's save
 * doesn't overwrite it. A declined merge keeps this device's ledger and
 * reports `kept`; a write that did not land reports `failed`.
 */
export async function restoreFlowCalibration(state: Record<string, unknown>, merge = false): Promise<FlowCalibrationRestoreResult> {
	const blob = JSON.stringify(state);
	if (merge) {
		const core = liveCore;
		try {
			if (!core?.mergeFlowCalibrationJson || !holdsTheSeed(core) || !(await core.mergeFlowCalibrationJson(blob))) {
				console.warn("[flow-cal] The backup's ledger wasn't merged: no core holds this device's yet");
				return 'kept';
			}
			const merged = await core.flowCalibrationJson();
			// A panic reset during those awaits left a fresh, empty core: its
			// ledger must never be stored over the rows (#967 review). The device
			// keeps its own, as a declined merge does.
			if (!holdsTheSeed(core)) {
				console.warn("[flow-cal] The backup's ledger wasn't merged: the core was reset during the merge");
				return 'kept';
			}
			return writeRaw(FLOW_CALIBRATION_KEY, merged) ? 'applied' : 'failed';
		} catch {
			return 'failed';
		}
	}
	if (!writeRaw(FLOW_CALIBRATION_KEY, blob)) return 'failed';
	if (liveCore) await seedFlowCalibration(liveCore, blob).catch(() => undefined);
	return 'applied';
}

/**
 * The bridge reset its core after a panic: the fresh core's ledger is empty.
 * No save until the stored ledger is seeded into it again.
 */
export function reseedFlowCalibrationAfterReset(core: FlowCalibrationCore): Promise<SawModelLoad> {
	seeded = false;
	return seedFlowCalibration(core);
}

/** Test seam: forget the seed, as a fresh page load does. */
export function resetFlowCalibrationStoreForTest(): void {
	liveCore = null;
	seeded = false;
	seededRecoveries = 0;
	unfollow?.();
	unfollow = null;
}
