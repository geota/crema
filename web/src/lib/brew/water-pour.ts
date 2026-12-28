/**
 * The words of the hot water running now (`planning/specs/water-pour-display.md`):
 * "62 of 165 g · 12 s", "about 62 of 165 g" on an estimate, "12 / 30 s" by
 * time, and the amount asked for alone while nothing is known of the pour.
 * One presenter for the phone's bar, the mode card, the Water chip and a
 * recipe's lead card. What is measured, and what its line says, is the core's
 * (`WaterPourView`).
 */
import { WaterPourSource, WaterPourStatus, type WaterPourView } from '#lib/core/crema-core.js';
import { convertWeight, type WeightUnit } from '#lib/settings/index.js';

/** The lines under the amount. */
const STATUS: Record<WaterPourStatus, string> = {
	[WaterPourStatus.EstimatedStop]: 'Using estimated water. The scale’s weight can’t be used.',
	[WaterPourStatus.CheckCup]: 'Check the cup. Stop by hand if needed.'
};

/** Grams as water is shown: whole, or ounces to two decimals. */
function water(g: number, unit: WeightUnit): { value: string; unit: string } {
	return unit === 'oz' ? convertWeight(g, unit) : { value: String(Math.round(g)), unit: 'g' };
}

/** A pour as it is drawn. */
export interface PourWords {
	/** The amount is an estimate: "about" before the figure. */
	about: boolean;
	/** The large figure. */
	value: string;
	/** Its unit, when no target follows that has it. */
	unit: string;
	/** What it is measured against: "of 165 g", "/ 30 s"; empty without one. */
	of: string;
	/** Beside it: "12 s", or "about 62 g" when the time leads. */
	side: string;
	/** The bar, 0 to 100. */
	pct: number;
	/** The line under it, if any. */
	status: string | null;
	/** The Water chip's line on the wide page, and the phone's shorter one. */
	chip: string;
	phoneChip: string;
}

const share = (now: number, of: number): number => (of > 0 ? Math.max(0, Math.min(100, (now / of) * 100)) : 0);

/** `view` after `elapsedS` seconds of water. */
export function pourWords(view: WaterPourView, elapsedS: number, unit: WeightUnit): PourWords {
	const seconds = `${Math.floor(elapsedS)} s`;
	const status = view.status == null ? null : STATUS[view.status];
	const added = view.addedG == null ? null : water(Math.max(0, view.addedG), unit);
	const about = added !== null && view.source === WaterPourSource.Estimate;
	const poured = added && `${about ? 'about ' : ''}${added.value} ${added.unit}`;
	if (view.targetS != null) {
		const of = `/ ${Math.round(view.targetS)} s`;
		const now = String(Math.floor(elapsedS));
		return { about: false, value: now, unit: '', of, side: poured ?? '', pct: share(elapsedS, view.targetS), status, chip: `${now} ${of}`, phoneChip: `${now} ${of}` };
	}
	if (view.targetG != null) {
		const target = water(view.targetG, unit);
		const asked = `${target.value} ${target.unit}`;
		if (!added) return { about: false, value: target.value, unit: target.unit, of: '', side: seconds, pct: 0, status, chip: `${asked} · ${seconds}`, phoneChip: `${asked} · ${seconds}` };
		const lead = about ? 'about ' : '';
		return {
			about,
			value: added.value,
			unit: '',
			of: `of ${asked}`,
			side: seconds,
			pct: share(view.addedG ?? 0, view.targetG),
			status,
			chip: `${lead}${added.value} of ${asked}`,
			phoneChip: about ? `about ${added.value} ${added.unit}` : `${added.value} / ${asked}`
		};
	}
	// Poured until stopped: what is in it, else the time alone.
	if (!added) return { about: false, value: String(Math.floor(elapsedS)), unit: 's', of: '', side: '', pct: 0, status, chip: seconds, phoneChip: seconds };
	return { about, value: added.value, unit: added.unit, of: '', side: seconds, pct: 0, status, chip: `${poured} · ${seconds}`, phoneChip: poured ?? seconds };
}
