/**
 * Persistence for this cup (#659, #662): the core's `CupState` blob (the
 * one-off changes, their profile, the dose reading), in localStorage until
 * the cup ends. Seeded at boot and saved on each `CupChanged`.
 *
 * Device-local: the backup never carries it (nothing adds it there), and a
 * factory reset clears it with every other `crema.*` key. An unparsable blob
 * starts an empty cup in the core: the changes are one-offs, so no stored
 * data is lost.
 */

import type { CoreOutput } from '#lib/core/index.js';

/** localStorage key for the persisted blob. */
export const CUP_KEY = 'crema.cup.v1';

/** The one core call the seed needs. */
export interface CupLoader {
	loadCupJson(json: string | null, nowMs: number): Promise<CoreOutput>;
}

/** The stored blob, or `null` (none, or storage unavailable). */
export function readCup(): string | null {
	try {
		return localStorage.getItem(CUP_KEY);
	} catch {
		return null;
	}
}

/** Save `blob`; a full or unavailable store keeps the last one. */
export function saveCup(blob: string): void {
	try {
		localStorage.setItem(CUP_KEY, blob);
	} catch {
		// Storage full or unavailable: the cup lives on in the core.
	}
}

/** Seed the core's cup from the stored blob; its output for the shell to apply. */
export function seedCup(core: CupLoader, nowMs: number): Promise<CoreOutput> {
	return core.loadCupJson(readCup(), nowMs);
}
