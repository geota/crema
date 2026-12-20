/**
 * Persistence for the milk thermometers' learned leads (#854, owner decision
 * P5): an opaque core-owned JSON document keyed by the browser's id for each
 * thermometer (`de1_domain::MilkLeadModel`), in localStorage. Seeded at boot
 * and replaced whole on each `MilkLeadChanged`, so a tab closed mid-save
 * leaves the old document or the new one.
 *
 * Device-local: the browser's ids mean nothing elsewhere, so the backup never
 * carries it, and a factory reset clears it with every other `crema.*` key. A
 * document that doesn't parse loads empty in the core and is learned again,
 * so there is no quarantine.
 */

/** localStorage key for the persisted document. */
export const MILK_LEAD_KEY = 'crema.milk-lead.v1';

/** The stored document, or `null` (none, or storage unavailable). */
function readMilkLead(): string | null {
	try {
		return localStorage.getItem(MILK_LEAD_KEY);
	} catch {
		return null;
	}
}

/** Save `doc`; a full or unavailable store keeps the last one. */
export function saveMilkLead(doc: string): void {
	try {
		localStorage.setItem(MILK_LEAD_KEY, doc);
	} catch {
		// Kept in the core for this load; the next session tries again.
	}
}

/** Give the core the stored leads: at boot, and after a panic reset. */
export async function seedMilkLead(core: {
	loadMilkLeadJson(json: string | null): Promise<void>;
}): Promise<void> {
	await core.loadMilkLeadJson(readMilkLead());
}
