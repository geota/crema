/**
 * Persistence for the steam calibration and the recorded stops (#848): an
 * opaque core-owned JSON document (`de1_domain::SteamCalibrationDoc`), keyed
 * by the DE1's serial, in localStorage. Seeded at boot and saved on each
 * `SteamCalibrationChanged`. The core leaves a DE1 whose serial reads 0 out
 * of it, so one machine's times never reach another.
 *
 * The points are the user's own work, so this follows the flow-calibration
 * ledger, not the learned models: no save before the core holds the stored
 * document (it would write an empty one over it), and one that can't be read
 * is kept aside. Device-local: no backup carries it.
 */
import { followOtherTabs, isJsonObject, readStore, writeStore } from '#lib/utils/storage.js';

/** localStorage key for the persisted document. */
export const STEAM_CALIBRATION_KEY = 'crema.steam-calibration.v1';
/** The store's name in the storage notices. */
const WHAT = 'steam calibration';

/** The core calls the store needs. */
export interface SteamCalibrationCore {
	steamCalibrationJson(): Promise<string>;
	loadSteamCalibrationJson(json: string | null): Promise<unknown>;
	/** The bridge's panic-reset count (absent on test doubles). */
	panicRecoveries?(): number;
}

/** Whether a core holds the stored document, and its panic-reset count then. */
let seeded: { core: SteamCalibrationCore; recoveries: number } | null = null;
/** Stops following other tabs' saves. */
let unfollow: (() => void) | null = null;

const recoveries = (core: SteamCalibrationCore): number => core.panicRecoveries?.() ?? 0;
const holdsTheSeed = (core: SteamCalibrationCore): boolean =>
	seeded?.core === core && seeded.recoveries === recoveries(core);

/** Give the core `value` (null: none), and let saves run from then on. */
async function load(core: SteamCalibrationCore, value: unknown): Promise<void> {
	seeded = null;
	const at = recoveries(core);
	await core.loadSteamCalibrationJson(value == null ? null : JSON.stringify(value));
	seeded = { core, recoveries: at };
}

/** Seed the core from the stored document: at boot, and after a panic reset. */
export async function seedSteamCalibration(core: SteamCalibrationCore): Promise<void> {
	const stored = readStore<Record<string, unknown>>(STEAM_CALIBRATION_KEY, { what: WHAT, valid: isJsonObject });
	// Another tab saved: this tab's core takes it, so a tab that gets the DE1
	// later never saves an older document over the other's points.
	unfollow?.();
	unfollow = followOtherTabs(STEAM_CALIBRATION_KEY, isJsonObject, (value) => void load(core, value).catch(() => undefined));
	// An unreadable store stays as it is: its saves are refused by key.
	await load(core, stored.kind === 'loaded' ? stored.value : null);
}

/**
 * Save the core's document. False when nothing was written: before the seed,
 * after a panic reset until the next one, or with storage full or refused.
 */
export async function saveSteamCalibration(core: SteamCalibrationCore): Promise<boolean> {
	if (!holdsTheSeed(core)) return false;
	const json = await core.steamCalibrationJson();
	if (!holdsTheSeed(core)) return false;
	return writeStore(STEAM_CALIBRATION_KEY, JSON.parse(json)) === 'ok';
}

/** Test seam: forget the seed, as a fresh page load does. */
export function resetSteamCalibrationStoreForTest(): void {
	seeded = null;
	unfollow?.();
	unfollow = null;
}
