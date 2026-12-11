/**
 * `#lib/history/dose-edit.js` — a shot's dose and where it came from (#666):
 * shot detail's provenance line, and the dose edit on a machine shot.
 *
 * The edit is the core's `edit_shot_dose`: the new dose, its source becomes
 * `typed`, and the weighed capture, the measured yield and the yield target
 * stay. Shot detail holds the stepped dose in its draft until Save (X43),
 * which writes it with the shot's other edits and re-settles the bag once
 * (`#lib/history/shot-edits.js`).
 */

import { DoseSource } from '#lib/core/crema-core.js';
import { doseProvenanceLineJson, editShotDoseJson } from '#lib/wasm/de1_wasm.js';
import type { WeightUnit } from '#lib/settings/index.js';
import type { ShotMetadata } from './model';

/** What the dose edit reads of a shot (a full shot or its list row). */
export interface DoseShot {
	readonly completedAt: number;
	readonly record?: { readonly duration: number } | null;
	readonly metadata: ShotMetadata;
}

/** The dose with its source, as the core's `dose_provenance_line` words it. */
export interface DoseProvenance {
	/** "18.1 g · weighed on Lunar", "18.4 g · typed (weighed 18.1 g)"; just the dose with no source; `null` with no dose. */
	readonly line: string | null;
	/**
	 * The source on its own, as shot detail shows it under the dose stepper:
	 * "weighed on Lunar", "typed (weighed 18.1 g)", "from profile"; `null`
	 * with no dose or no source.
	 */
	readonly source: string | null;
}

/** The core's dose line and source for a shot's metadata, in the chosen unit. */
export function doseProvenance(meta: ShotMetadata, unit: WeightUnit): DoseProvenance {
	const input = {
		dose: meta.dose ?? null,
		doseSource: meta.doseSource ?? null,
		doseWeighed: meta.doseWeighed ?? null,
		weightUnit: unit
	};
	const out = JSON.parse(doseProvenanceLineJson(JSON.stringify(input))) as Partial<DoseProvenance>;
	return { line: out.line ?? null, source: out.source ?? null };
}

/** The part of the core's `EditedShotDose` JSON this reads. */
interface EditedShotDose {
	shot: { metadata: { dose?: number | null; doseSource?: DoseSource | null } };
}

/** What the core's edit changes on a shot. */
export interface ShotDoseEdit {
	readonly dose: number | null;
	readonly doseSource: DoseSource | null;
}

/**
 * The core's `edit_shot_dose` for `shot` and `doseG`: the new dose and its
 * source. Only the fields the rule reads cross the bridge (not the samples),
 * and only the two it changes come back, so nothing else on the web row can
 * be lost on the way.
 */
export function editedShotDose(shot: DoseShot, doseG: number): ShotDoseEdit {
	const meta = shot.metadata;
	const input = {
		shot: {
			formatVersion: 1,
			completedAt: shot.completedAt,
			record: { duration: shot.record?.duration ?? 0, samples: [] },
			metadata: {
				dose: meta.dose ?? undefined,
				yieldOut: meta.yieldOut ?? undefined,
				doseSource: meta.doseSource ?? undefined,
				doseWeighed: meta.doseWeighed ?? undefined
			}
		},
		doseG
	};
	const out = JSON.parse(editShotDoseJson(JSON.stringify(input))) as EditedShotDose;
	return {
		dose: out.shot.metadata.dose ?? null,
		doseSource: out.shot.metadata.doseSource ?? null
	};
}
