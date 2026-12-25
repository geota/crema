/**
 * `#lib/history/extraction.js` — a shot's TDS and extraction (#767), through
 * the core's `shot_extraction`: the range, the warning, the reason there is no
 * extraction, and what Save stores are its rules, on both shells.
 */

import type { ShotExtraction, ShotExtractionInput } from '#lib/core/crema-core.js';
import { shotExtractionJson } from '#lib/wasm/de1_wasm.js';
import { isEspressoMethod } from '#lib/brew/methods.js';
import { yieldOf, type AnyShot, type StoredShot } from './model';

/** The core's answer; an absent value is `null` here. */
export interface TdsReading {
	readonly tds: number | null;
	readonly extractionYield: number | null;
	readonly changed: boolean;
	/** The stored TDS as the field shows it, "" with none. */
	readonly tdsField: string;
	/** "19.8%". */
	readonly extracted: string | null;
	/** The typed TDS is out of range: Save is off. */
	readonly refused: string | null;
	readonly note: string | null;
	readonly warning: string | null;
}

/**
 * The drink's weight, never water in: a hand brew's scale weighed the water
 * poured, so only a weight stored as its yield counts.
 */
function drinkWeight(shot: AnyShot | StoredShot): number | undefined {
	const grams = isEspressoMethod(shot.brewMethod) ? yieldOf(shot as AnyShot) : shot.metadata.yieldOut;
	return grams ?? undefined;
}

/**
 * The TDS and extraction of `shown` (the row with its draft applied) against
 * `stored`. `tdsText` is the field as typed; absent, the TDS isn't edited.
 */
export function shotExtraction(
	stored: AnyShot | StoredShot,
	shown: AnyShot | StoredShot,
	tdsText?: string
): TdsReading {
	const input: ShotExtractionInput = {
		stored: {
			tds: stored.metadata.tds ?? undefined,
			extractionYield: stored.metadata.extractionYield ?? undefined,
			dose: stored.metadata.dose ?? undefined,
			yieldG: drinkWeight(stored)
		},
		dose: shown.metadata.dose ?? undefined,
		yieldG: drinkWeight(shown),
		tdsText,
		brewMethod: stored.brewMethod ?? undefined
	};
	const out = JSON.parse(shotExtractionJson(JSON.stringify(input))) as ShotExtraction;
	return {
		tds: out.tds ?? null,
		extractionYield: out.extractionYield ?? null,
		changed: out.changed,
		tdsField: out.tdsField,
		extracted: out.extracted ?? null,
		refused: out.refused ?? null,
		note: out.note ?? null,
		warning: out.warning ?? null
	};
}
