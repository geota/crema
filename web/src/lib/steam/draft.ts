/**
 * What the calibration sheet holds (#848, design section 6). Milk follows the
 * scale and Time the steam the user stops, each until it is typed over. The
 * milk stays when the jug is lifted to steam it.
 */
import { CalibrationSource, SteamMilkStatus, type CalibrationPoint, type SteamMilkView, type SteamStopRecord } from '#lib/core/crema-core.js';
import { toCanonicalWeight, type WeightUnit } from '#lib/settings/index.js';

export interface SteamCalibrationDraft {
	/** When the sheet opened, Unix ms: an older stop isn't this steam. */
	readonly openedAtMs: number;
	readonly milkTyped: string | null;
	readonly milkWeighedG: number | null;
	readonly timeTyped: string | null;
	readonly timeSteamedS: number | null;
	readonly finishC: number;
}

export function newDraft(openedAtMs: number): SteamCalibrationDraft {
	return { openedAtMs, milkTyped: null, milkWeighedG: null, timeTyped: null, timeSteamedS: null, finishC: 60 };
}

/** The milk on the scale now: a steady weigh replaces the last one. */
export function weighed(draft: SteamCalibrationDraft, view: SteamMilkView | null): SteamCalibrationDraft {
	if (view?.milkG == null || view.status === SteamMilkStatus.Weighing) return draft;
	return { ...draft, milkWeighedG: view.milkG };
}

/** A steam that ended while the sheet is open replaces the time, typed or not. */
export function steamed(draft: SteamCalibrationDraft, stop: SteamStopRecord | null): SteamCalibrationDraft {
	if (!stop || stop.atMs < draft.openedAtMs || stop.steamingS <= 0) return draft;
	return { ...draft, timeSteamedS: stop.steamingS, timeTyped: null };
}

/** A typed number, or null until it is one. */
function number(text: string): number | null {
	const n = Number(text.trim().replace(',', '.'));
	return text.trim() !== '' && Number.isFinite(n) && n > 0 ? n : null;
}

/** The milk, grams: typed in `unit`, or weighed. */
export function draftMilkG(draft: SteamCalibrationDraft, unit: WeightUnit): number | null {
	if (draft.milkTyped === null) return draft.milkWeighedG;
	const typed = number(draft.milkTyped);
	return typed === null ? null : toCanonicalWeight(typed, unit);
}

/** The point to save at `flowMlS`, or null until every part is there. */
export function draftPoint(draft: SteamCalibrationDraft, flowMlS: number | null | undefined, unit: WeightUnit, atMs: number): CalibrationPoint | null {
	const milkG = draftMilkG(draft, unit);
	const seconds = draft.timeTyped === null ? draft.timeSteamedS : number(draft.timeTyped);
	if (flowMlS == null || !milkG || !seconds) return null;
	const typed = draft.milkTyped !== null || draft.timeTyped !== null;
	return { flowMlS, milkG, seconds, finishC: draft.finishC, atMs, source: typed ? CalibrationSource.Typed : CalibrationSource.Guided };
}
