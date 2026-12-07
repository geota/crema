/**
 * `#lib/history/dose-edit.js` — a shot's dose and where it came from (#666):
 * shot detail's provenance line, and the dose edit on a machine shot.
 *
 * The edit is the core's `edit_shot_dose`: the new dose, its source becomes
 * `typed`, and the weighed capture, the measured yield and the yield target
 * stay. The bag re-settles through the core's `resettle_remaining`, as the
 * manual-row dose edit does, and the bag and the row are saved as one step
 * (#899, {@link replayDoseEdits}).
 */

import { DoseSource } from '#lib/core/crema-core.js';
import { editShotDoseJson } from '#lib/wasm/de1_wasm.js';
import { convertWeight, type WeightUnit } from '#lib/settings/index.js';
import { readJson, writeJson } from '#lib/utils/storage.js';
import { brewDateError } from './brew-date';
import { isManualLog, type AnyShot, type ShotMetadata } from './model';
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
		setShotDose(id: string, edit: ShotDoseEdit, bagDebit?: number | null): void;
		updateManualBrew(id: string, patch: ManualBrewPatch): void;
		/** Every row write queued so far has landed (or failed). */
		flushed(): Promise<void>;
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

/** Where a dose edit's row change waits until the row has landed (#899). */
export const PENDING_DOSE_EDITS_KEY = 'crema.history.doseEdits';

/**
 * A dose edit whose bag has moved (the bean library saves at once) and whose
 * row may not have landed yet (the history saves a moment later). Kept until
 * the row lands; replayed at the next load if the tab closed first.
 */
export interface PendingDoseEdit {
	readonly id: string;
	/** Tells this entry from a later edit of the same row. */
	readonly key: string;
	readonly manual: boolean;
	/** The row before the edit: the replay applies only over it. */
	readonly from: { readonly dose: number | null; readonly bagDebit: number | null };
	readonly to: { readonly dose: number | null; readonly doseSource?: DoseSource | null; readonly bagDebit: number | null };
}

/** Where pending dose edits are kept: localStorage, written at once like the bag. */
export interface PendingDoseStorage {
	read(): PendingDoseEdit[];
	write(entries: PendingDoseEdit[]): void;
}

export const localPendingDoseEdits: PendingDoseStorage = {
	read: () => {
		const v = readJson<unknown>(PENDING_DOSE_EDITS_KEY, []);
		return Array.isArray(v) ? (v as PendingDoseEdit[]) : [];
	},
	write: (entries) => writeJson(PENDING_DOSE_EDITS_KEY, entries)
};

let seq = 0;

function remember(storage: PendingDoseStorage, entry: Omit<PendingDoseEdit, 'key'>): PendingDoseEdit {
	const kept: PendingDoseEdit = { ...entry, key: `${Date.now()}-${++seq}` };
	storage.write([...storage.read().filter((e) => e.id !== entry.id), kept]);
	return kept;
}

function forget(storage: PendingDoseStorage, entries: readonly PendingDoseEdit[]): void {
	const keys = new Set(entries.map((e) => e.key));
	storage.write(storage.read().filter((e) => !keys.has(e.key)));
}

/**
 * Move the bag and change the row as one step (#899): the bag moves, then the
 * row's change is kept beside it in the same synchronous run (both are
 * localStorage, written at once), then the row is written, and the kept
 * change goes once the row has landed. A tab closed before then leaves it for
 * {@link replayDoseEdits}.
 */
function settleAndWrite(
	id: string,
	shot: AnyShot & DoseShot,
	newDose: number | null,
	stores: ShotDoseStores,
	storage: PendingDoseStorage,
	write: (bagDebit: number | null | undefined) => void,
	to: (bagDebit: number | null) => PendingDoseEdit['to'],
	manual: boolean
): void {
	const beanId = shot.bean?.beanId ?? null;
	if (!beanId) {
		write(undefined);
		return;
	}
	const from = { dose: shot.metadata.dose ?? null, bagDebit: shot.bagDebit ?? null };
	const taken = stores.beans.resettleBean(beanId, from.bagDebit, from.dose, newDose);
	const entry = remember(storage, { id, manual, from, to: to(taken) });
	write(taken);
	void stores.history.flushed().then(() => forget(storage, [entry]));
}

/**
 * Shot detail's dose edit on a machine shot: the core's new dose and source
 * on the row, and the bag re-settled by the net change (credit the old dose,
 * debit the new; a no-op when unchanged), recording what the row took in the
 * same row write.
 */
export function saveShotDose(
	id: string,
	doseG: number,
	stores: ShotDoseStores,
	storage: PendingDoseStorage = localPendingDoseEdits
): void {
	const shot = stores.history.get(id);
	if (!shot || shot.deletedAt != null) return;
	// A manual log edits its dose through its own path ({@link saveManualBrew}):
	// here the row wouldn't change, so the bag must not move (review-759).
	if (isManualLog(shot)) return;
	const edit = editedShotDose(shot, doseG);
	settleAndWrite(
		id,
		shot,
		edit.dose,
		stores,
		storage,
		(bagDebit) => stores.history.setShotDose(id, edit, bagDebit),
		(bagDebit) => ({ dose: edit.dose, doseSource: edit.doseSource, bagDebit }),
		false
	);
}

/**
 * A manual row's fact edit. A dose change re-settles the bag through the core
 * rule, as {@link saveShotDose} does; a patch the row would refuse (not a
 * manual log, a future date) moves nothing.
 */
export function saveManualBrew(
	id: string,
	patch: ManualBrewPatch,
	stores: ShotDoseStores,
	storage: PendingDoseStorage = localPendingDoseEdits,
	now: number = Date.now()
): void {
	const shot = stores.history.get(id);
	if (!shot || shot.deletedAt != null || !isManualLog(shot)) return;
	if (patch.completedAt !== undefined && brewDateError(patch.completedAt, now)) return;
	if (patch.dose === undefined) {
		stores.history.updateManualBrew(id, patch);
		return;
	}
	const dose = patch.dose;
	settleAndWrite(
		id,
		shot,
		dose,
		stores,
		storage,
		(bagDebit) => stores.history.updateManualBrew(id, bagDebit === undefined ? patch : { ...patch, bagDebit }),
		(bagDebit) => ({ dose, bagDebit }),
		true
	);
}

/**
 * At load: the dose edits whose bag moved but whose row may not have landed
 * (#899). Each applies only over the row as it was before the edit, so one
 * that landed, a row edited or restored since, or a deleted one is left as it
 * is; either way the entry goes.
 */
export async function replayDoseEdits(
	history: ShotDoseStores['history'],
	storage: PendingDoseStorage = localPendingDoseEdits
): Promise<void> {
	const entries = storage.read();
	if (entries.length === 0) return;
	for (const e of entries) {
		const row = history.get(e.id);
		if (!row || row.deletedAt != null) continue;
		if ((row.metadata.dose ?? null) !== e.from.dose || (row.bagDebit ?? null) !== e.from.bagDebit) continue;
		if (e.manual) history.updateManualBrew(e.id, { dose: e.to.dose, bagDebit: e.to.bagDebit });
		else history.setShotDose(e.id, { dose: e.to.dose, doseSource: e.to.doseSource ?? null }, e.to.bagDebit);
	}
	await history.flushed();
	forget(storage, entries);
}
