/**
 * `#lib/history/dose-edit.js` — a shot's dose and where it came from (#666):
 * shot detail's provenance line, and the dose edit on a machine shot.
 *
 * The edit is the core's `edit_shot_dose`: the new dose, its source becomes
 * `typed`, and the weighed capture, the measured yield and the yield target
 * stay. The bag re-settles through the core's `resettle_remaining`, as the
 * manual-row dose edit does.
 */

import { DoseSource } from '#lib/core/crema-core.js';
import { editShotDoseJson } from '#lib/wasm/de1_wasm.js';
import { convertWeight, type WeightUnit } from '#lib/settings/index.js';
import { isManualLog, type AnyShot, type ShotMetadata } from './model';
import { brewDateError } from './brew-date';
import type { ManualBrewPatch } from './store.svelte';

/** What the dose edit reads of a shot (a full shot or its list row). */
export interface DoseShot {
	readonly completedAt: number;
	readonly record?: { readonly duration: number } | null;
	readonly metadata: ShotMetadata;
	readonly bean?: { readonly beanId?: string | null } | null;
	readonly bagDebit?: number | null;
	readonly deletedAt?: number | null;
}

/** A weight as the detail prints it: "18.1 g". */
function grams(g: number, unit: WeightUnit): string {
	const m = convertWeight(g, unit);
	return `${m.value} ${m.unit}`;
}

/**
 * The dose with its source, as shot detail shows it: "18.1 g · weighed on
 * Lunar", "18.0 g · typed", "18.0 g · from profile", "18.4 g · typed
 * (weighed 18.1 g)". Just the dose with no source; `null` with no dose.
 */
export function doseProvenanceLine(meta: ShotMetadata, unit: WeightUnit): string | null {
	const dose = meta.dose;
	if (dose == null || !(dose > 0)) return null;
	const shown = grams(dose, unit);
	const weighed = meta.doseWeighed ?? null;
	switch (meta.doseSource ?? null) {
		case DoseSource.Scale:
			return weighed?.scale ? `${shown} · weighed on ${weighed.scale}` : `${shown} · weighed`;
		case DoseSource.Typed:
			// A malformed capture (an import, a hand edit) is no "weighed NaN g".
			return weighed != null && typeof weighed.grams === 'number' && Number.isFinite(weighed.grams)
				? `${shown} · typed (weighed ${grams(weighed.grams, unit)})`
				: `${shown} · typed`;
		case DoseSource.Profile:
			return `${shown} · from profile`;
		default:
			return shown;
	}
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

/** What the dose edits need from the history and bean stores. */
export interface ShotDoseStores {
	readonly history: {
		get(id: string): (AnyShot & DoseShot) | undefined;
		setShotDose(id: string, edit: ShotDoseEdit): void;
		setBagDebit(id: string, grams: number | null): void;
		updateManualBrew(id: string, patch: ManualBrewPatch): void;
	};
	readonly beans: {
		resettleBean(
			beanId: string,
			bagDebit: number | null,
			oldDoseG: number | null,
			newDoseG: number | null
		): number | null;
	};
}

/**
 * Shot detail's dose edit on a machine shot: the core's new dose and source
 * on the row, and the bag re-settled by the net change (credit the old dose,
 * debit the new; a no-op when unchanged), recording what the row took.
 */
export function saveShotDose(id: string, doseG: number, stores: ShotDoseStores): void {
	const shot = stores.history.get(id);
	if (!shot || shot.deletedAt != null) return;
	// A manual log edits its dose through its own path (`updateManualBrew`):
	// here the row wouldn't change, so the bag must not move (review-759).
	if (isManualLog(shot)) return;
	const edit = editedShotDose(shot, doseG);
	const beanId = shot.bean?.beanId ?? null;
	if (beanId) {
		const taken = stores.beans.resettleBean(
			beanId,
			shot.bagDebit ?? null,
			shot.metadata.dose ?? null,
			edit.dose
		);
		stores.history.setBagDebit(id, taken);
	}
	stores.history.setShotDose(id, edit);
}

/**
 * A manual row's facts stay editable. Validate the whole patch before
 * marking a remote edit or moving inventory: a refused row write must not
 * change the bag. The bag and history still use their separate saves.
 */
export function saveManualBrewEdit(
	id: string,
	patch: ManualBrewPatch,
	stores: ShotDoseStores,
	markDoseEdit: () => void
): boolean {
	const shot = stores.history.get(id);
	if (!shot || shot.deletedAt != null || !isManualLog(shot)) return false;
	if (patch.completedAt !== undefined && brewDateError(patch.completedAt, Date.now())) return false;
	if (patch.dose !== undefined) {
		markDoseEdit();
		const beanId = shot.bean?.beanId ?? null;
		if (beanId) {
			const taken = stores.beans.resettleBean(
				beanId,
				shot.bagDebit ?? null,
				shot.metadata.dose ?? null,
				patch.dose
			);
			stores.history.setBagDebit(id, taken);
		}
	}
	stores.history.updateManualBrew(id, patch);
	return true;
}
