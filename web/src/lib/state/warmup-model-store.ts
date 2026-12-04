/**
 * Persistence for the core's learned warm-ups (#671, time to ready): an
 * opaque core-owned JSON blob keyed by the DE1's serial
 * (`de1_domain::warmup::WarmupModel`), in localStorage. Seeded at boot and
 * saved on each `WarmupModelChanged`.
 *
 * Device-local: the backup never carries it (nothing adds it there), and a
 * factory reset clears it with every other `crema.*` key. An unparsable blob
 * loads empty in the core and the next warm-up writes a fresh one, so there
 * is no quarantine: the rows are cheap to learn again.
 */

/** localStorage key for the persisted blob. */
export const WARMUP_MODEL_KEY = 'crema.warmup-model.v1';

/** The one core call the seed needs. */
export interface WarmupModelLoader {
	loadWarmupModelJson(json: string | null): Promise<void>;
}

/** The stored blob, or `null` (none, or storage unavailable). */
export function readWarmupModel(): string | null {
	try {
		return localStorage.getItem(WARMUP_MODEL_KEY);
	} catch {
		return null;
	}
}

/** Save `blob`; a full or unavailable store keeps the last one. */
export function saveWarmupModel(blob: string): void {
	try {
		localStorage.setItem(WARMUP_MODEL_KEY, blob);
	} catch {
		// Kept in the core for this load; the next warm-up tries again.
	}
}

/** Seed the core's learned warm-ups from localStorage. */
export async function seedWarmupModel(core: WarmupModelLoader): Promise<void> {
	await core.loadWarmupModelJson(readWarmupModel());
}
