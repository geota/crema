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
}

/** The core the ledger was seeded into, so a restore can seed it again. */
let liveCore: FlowCalibrationCore | null = null;
/**
 * Whether the core holds the stored ledger. Until it does (before the startup
 * seed, and after a panic reset gave the bridge a fresh, empty core) a save
 * would write an empty ledger over the stored rows, so none is made.
 */
let seeded = false;

/** The stored blob (raw JSON text), or `null` when nothing is stored. */
export function readFlowCalibrationBlob(): string | null {
	if (typeof localStorage === 'undefined') return null;
	try {
		return localStorage.getItem(FLOW_CALIBRATION_KEY);
	} catch {
		return null;
	}
}

/**
 * Save the core's ledger. Nothing is saved while `replaying` (a replay's rows
 * are never the device's) or before the core holds the stored ledger.
 * Storage failures are swallowed: the next shot retries.
 */
export async function saveFlowCalibration(
	core: FlowCalibrationCore,
	{ replaying = false }: { replaying?: boolean } = {}
): Promise<void> {
	if (replaying || !seeded) return;
	const blob = await core.flowCalibrationJson();
	try {
		localStorage.setItem(FLOW_CALIBRATION_KEY, blob);
	} catch {
		// Quota / unavailable storage.
	}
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
	const outcome = await core.loadFlowCalibrationJson(blob);
	seeded = true;
	if (outcome.type === 'Corrupt') {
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
 * A restored backup's ledger: stored, and seeded into the running core so
 * the next shot's save doesn't overwrite it. `false` when it can't be stored.
 */
export function restoreFlowCalibration(state: Record<string, unknown>): boolean {
	const blob = JSON.stringify(state);
	try {
		localStorage.setItem(FLOW_CALIBRATION_KEY, blob);
	} catch {
		return false;
	}
	if (liveCore) void seedFlowCalibration(liveCore, blob).catch(() => undefined);
	return true;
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
}
