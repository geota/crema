/**
 * `#lib/history/shot-edits.js` — shot detail's one save model (X43, amended
 * 2026-12-10): every field edit on a shot's detail waits in one draft, and one
 * Save writes it.
 *
 * Rating, notes, the next-time plan, tags, grind and speed, bean, grinder,
 * barista and drinker, privacy, the dose, the TDS, and a manual log's facts all
 * join the same {@link ShotEditDraft}. The detail shows the row with the draft applied
 * ({@link applyShotEdits}), so a derived value such as the ratio reads as the
 * Save would store it. Nothing is written, re-settled or synced until Save
 * ({@link saveShotEdits}): one row write, one bag settle, one set of Visualizer
 * marks, one Visualizer sync and one Decent re-send. A Save that changes
 * nothing (edited and put back) does none of them.
 *
 * The draft applies with the same transforms the single setters used, so a
 * Save stores exactly what the separate edits did: the grind and its speed
 * (`editShotGrind`, `editShotRpm`), the grinder's id following its name, the
 * bean's snapshot and its tag copy, the core's `edit_shot_dose`.
 */

import type { Bean, Roaster } from '#lib/bean/index.js';
import { grinderIdForName } from '#lib/bean/grinder.js';
import type { Grinder } from '#lib/bean/grinder.js';
import { brewDateError } from './brew-date';
import { editedShotDose } from './dose-edit';
import { shotExtraction } from './extraction';
import { editShotGrind, editShotRpm, isManualLog, snapshotFromBean, type AnyShot, type StoredShot } from './model';

/** A shot's per-upload Visualizer privacy. */
export type ShotPrivacy = 'public' | 'unlisted' | 'private';

/**
 * The edits waiting on one shot's detail. An absent field is untouched. Text
 * fields hold what was typed; the Save trims them as the setters did.
 */
export interface ShotEditDraft {
	/** 0 clears the rating. */
	readonly rating?: number;
	readonly notes?: string;
	/** Blank clears the plan. */
	readonly nextPlan?: string;
	readonly tags?: readonly string[];
	/**
	 * The stored tags when {@link tags} was first edited. Save applies the net
	 * change from them (added and removed) to the row as it stands, so tags a
	 * pull brought in meanwhile stay (#626, #942).
	 */
	readonly tagsBase?: readonly string[];
	/** The grind this shot was pulled at (`null` clears it). */
	readonly grinderSetting?: string | null;
	/** The grinding speed, rpm (`null` clears it). */
	readonly grindRpm?: number | null;
	/** The bag the shot came from; `bean: null` = none. */
	readonly bean?: { readonly bean: Bean | null; readonly roaster: Roaster | null };
	/** The grinder the shot names, as typed; blank clears it. */
	readonly grinderModel?: string | null;
	readonly barista?: string | null;
	readonly drinker?: string | null;
	/** `null` follows the Settings default. */
	readonly privacy?: ShotPrivacy | null;
	/**
	 * The dose, grams. A machine shot's goes through the core's
	 * `edit_shot_dose` (its source becomes typed); a manual log's is its fact.
	 */
	readonly dose?: number | null;
	/** The TDS field as typed, percent; blank clears it (#767). */
	readonly tds?: string;
	/** A manual log's facts; ignored on any other row. */
	readonly waterG?: number | null;
	readonly yieldOut?: number | null;
	readonly brewTempC?: number | null;
	readonly durationMs?: number | null;
	readonly completedAt?: number;
}

/** What applying a draft needs besides the row. */
export interface ApplyContext {
	/** The owned grinders, so the grinder's id follows its name. */
	readonly grinders: readonly Grinder[];
	/** Whether the row is a manual log; read from the row when absent. */
	readonly manual?: boolean;
}

const has = <K extends keyof ShotEditDraft>(draft: ShotEditDraft, key: K): boolean =>
	Object.prototype.hasOwnProperty.call(draft, key) && draft[key] !== undefined;

/**
 * `row` with `draft` applied, by the single setters' rules, in their order.
 * The same object back when the draft is empty. The row's `bagDebit` is the
 * Save's to set ({@link saveShotEdits}), never the preview's.
 */
export function applyShotEdits<T extends AnyShot | StoredShot>(row: T, draft: ShotEditDraft, ctx: ApplyContext): T {
	if (Object.keys(draft).length === 0) return row;
	const manual = ctx.manual ?? isManualLog(row as AnyShot);
	let s = row as StoredShot;
	const meta = (patch: Partial<StoredShot['metadata']>): void => {
		s = { ...s, metadata: { ...s.metadata, ...patch } };
	};
	if (has(draft, 'rating')) meta({ rating: Math.max(0, Math.min(5, Math.round(draft.rating as number))) });
	if (has(draft, 'notes')) meta({ notes: draft.notes as string });
	if (has(draft, 'nextPlan')) {
		const plan = draft.nextPlan as string;
		meta({ nextPlan: plan.trim() === '' ? null : plan });
	}
	if (draft.barista !== undefined) meta({ barista: draft.barista?.trim() || null });
	if (draft.drinker !== undefined) meta({ drinker: draft.drinker?.trim() || null });
	if (draft.grinderSetting !== undefined) s = editShotGrind(s, draft.grinderSetting);
	if (draft.grindRpm !== undefined) s = editShotRpm(s, draft.grindRpm);
	if (draft.grinderModel !== undefined) {
		const name = draft.grinderModel?.trim() || null;
		const grinderId = grinderIdForName(ctx.grinders, name);
		const { grinderId: _old, ...rest } = s;
		s = (grinderId ? { ...rest, grinderModel: name, grinderId } : { ...rest, grinderModel: name }) as StoredShot;
	}
	if (draft.bean !== undefined) {
		const { bean, roaster } = draft.bean;
		const existing = s.tags ?? [];
		// The bag's tags are copied only onto a shot with none of its own.
		const tags = existing.length === 0 && bean?.tags && bean.tags.length > 0 ? [...bean.tags] : existing;
		s = { ...s, bean: snapshotFromBean(bean, roaster), tags };
	}
	if (draft.tags !== undefined) s = { ...s, tags: netTags(s.tags ?? [], draft.tagsBase ?? s.tags ?? [], draft.tags) };
	if (draft.privacy !== undefined) s = { ...s, privacy: draft.privacy };
	if (manual) {
		if (draft.completedAt !== undefined) s = { ...s, completedAt: draft.completedAt };
		if (draft.brewTempC !== undefined) s = { ...s, brewTempTarget: draft.brewTempC };
		if (draft.durationMs !== undefined) s = { ...s, record: { ...s.record, duration: draft.durationMs ?? 0 } };
		if (draft.dose !== undefined) meta({ dose: draft.dose });
		if (draft.waterG !== undefined) meta({ waterG: draft.waterG });
		if (draft.yieldOut !== undefined) meta({ yieldOut: draft.yieldOut });
	} else if (draft.dose !== undefined) {
		const edit = editedShotDose(s, draft.dose ?? 0);
		// The same dose is no edit: a weighed dose stays weighed.
		if (edit.dose !== (s.metadata.dose ?? null)) {
			const { dose: _dose, doseSource: _source, ...rest } = s.metadata;
			s = {
				...s,
				metadata: {
					...rest,
					...(edit.dose != null ? { dose: edit.dose } : {}),
					...(edit.doseSource != null ? { doseSource: edit.doseSource } : {})
				}
			};
		}
	}
	// The extraction follows the TDS, the dose and the yield. A row with
	// neither value and no TDS typed has nothing to work out.
	const measured = row.metadata.tds != null || row.metadata.extractionYield != null;
	if (draft.tds !== undefined || (measured && (draft.dose !== undefined || draft.yieldOut !== undefined))) {
		const next = shotExtraction(row, s, draft.tds);
		if (next.changed) meta({ tds: next.tds, extractionYield: next.extractionYield });
	}
	return s as T;
}

/**
 * `current` with the change from `base` to `wanted`: the tags taken away
 * removed, the tags added appended. With `current` = `base` it is `wanted`.
 */
export function netTags(
	current: readonly string[],
	base: readonly string[],
	wanted: readonly string[]
): string[] {
	const removed = new Set(base.filter((t) => !wanted.includes(t)));
	const out = current.filter((t) => !removed.has(t));
	for (const t of wanted) if (!base.includes(t) && !out.includes(t)) out.push(t);
	return out;
}

/** The parts of a shot one detail field edits, as {@link changedFields} compares them. */
const FIELDS = {
	rating: (s: StoredShot) => s.metadata.rating ?? 0,
	notes: (s: StoredShot) => s.metadata.notes ?? '',
	nextPlan: (s: StoredShot) => s.metadata.nextPlan ?? null,
	barista: (s: StoredShot) => s.metadata.barista ?? null,
	drinker: (s: StoredShot) => s.metadata.drinker ?? null,
	grind: (s: StoredShot) => [s.metadata.grinderSetting ?? null, s.grindRpm ?? null, s.bean?.grinderSetting ?? null],
	grinderModel: (s: StoredShot) => [s.grinderModel ?? null, s.grinderId ?? null],
	bean: (s: StoredShot) => s.bean ?? null,
	tags: (s: StoredShot) => s.tags ?? [],
	privacy: (s: StoredShot) => s.privacy ?? null,
	dose: (s: StoredShot) => [s.metadata.dose ?? null, s.metadata.doseSource ?? null],
	extraction: (s: StoredShot) => [s.metadata.tds ?? null, s.metadata.extractionYield ?? null],
	facts: (s: StoredShot) => [
		s.metadata.waterG ?? null,
		s.metadata.yieldOut ?? null,
		s.brewTempTarget ?? null,
		s.record?.duration ?? 0,
		s.completedAt
	]
} as const;

/** A part of the shot the detail edits. */
export type ShotEditField = keyof typeof FIELDS;

/** `v` with object keys sorted and undefined members dropped, for a stable comparison. */
function canonical(v: unknown): unknown {
	if (Array.isArray(v)) return v.map(canonical);
	if (v && typeof v === 'object') {
		const out: Record<string, unknown> = {};
		for (const k of Object.keys(v).sort()) {
			const x = (v as Record<string, unknown>)[k];
			if (x !== undefined) out[k] = canonical(x);
		}
		return out;
	}
	return v;
}
const same = (a: unknown, b: unknown): boolean => JSON.stringify(canonical(a)) === JSON.stringify(canonical(b));

/** The fields `after` changed from `before`: empty when nothing would be saved. */
export function changedFields(before: AnyShot | StoredShot, after: AnyShot | StoredShot): Set<ShotEditField> {
	const out = new Set<ShotEditField>();
	if (before === after) return out;
	for (const [field, read] of Object.entries(FIELDS) as [ShotEditField, (s: StoredShot) => unknown][]) {
		if (!same(read(before as StoredShot), read(after as StoredShot))) out.add(field);
	}
	return out;
}

/** What an edit marks for an uploaded shot's Visualizer copy, all at once. */
export interface ShotEditMarks {
	readonly annotations: boolean;
	readonly barista: boolean;
	/** The TDS or the extraction it gives. */
	readonly extraction: boolean;
	/** The tags as stored and as saved; set only when they changed. */
	readonly tags: { readonly before: readonly string[]; readonly after: readonly string[] } | null;
}

/** Fields Visualizer's annotations PATCH carries. */
const ANNOTATIONS: readonly ShotEditField[] = ['rating', 'notes', 'privacy', 'grinderModel', 'grind', 'bean', 'dose'];
/** Fields the Decent copy carries (its workflow context names both people). */
const DECENT: readonly ShotEditField[] = ['rating', 'notes', 'grinderModel', 'grind', 'bean', 'dose', 'extraction', 'barista', 'drinker'];

/** What a Save of `changed` owes the remote copies, by today's per-field rules. */
export function editEffects(
	before: AnyShot | StoredShot,
	after: AnyShot | StoredShot,
	changed: ReadonlySet<ShotEditField>
): { marks: ShotEditMarks; visualizer: boolean; decent: boolean } {
	const marks: ShotEditMarks = {
		annotations: ANNOTATIONS.some((f) => changed.has(f)),
		barista: changed.has('barista'),
		extraction: changed.has('extraction'),
		tags: changed.has('tags') ? { before: before.tags ?? [], after: after.tags ?? [] } : null
	};
	return {
		marks,
		visualizer: marks.annotations || marks.barista || marks.extraction || marks.tags !== null,
		decent: DECENT.some((f) => changed.has(f))
	};
}

/** What a Save's bag settle reads: the row as recorded, and the dose and bag it saves. */
export interface ShotEditSettle {
	readonly fromBagId: string | null;
	readonly toBagId: string | null;
	/** What the row recorded as taken: never worked out from a weight. */
	readonly bagDebit: number | null;
	readonly oldDoseG: number | null;
	readonly newDoseG: number | null;
	readonly replay: boolean;
	readonly mirrorCopy: boolean;
}

/** What a Save's bag settle did. */
export interface ShotEditSettled {
	/** A bag moved: the row records {@link bagDebit} (`null` clears it). */
	readonly moves: boolean;
	readonly bagDebit: number | null;
	/** The bag this Save emptied, for the bag-empty prompt. */
	readonly emptiedBagId: string | null;
}

/** What {@link saveShotEdits} needs from the stores. */
export interface ShotEditStores {
	readonly history: {
		get(id: string): AnyShot | undefined;
		saveShotEdits(id: string, draft: ShotEditDraft, bagDebit?: number | null, takes?: boolean): void;
	};
	readonly beans: {
		readonly allGrinders: readonly Grinder[];
		/** history.db moves the bags, with the row (X70). */
		readonly historyHoldsBags?: boolean;
		settleShotEdit(input: ShotEditSettle): ShotEditSettled;
	};
}

/** What a Save tells the remote copies and the user, each at most once. */
export interface ShotEditOutlets {
	/** Mark the uploaded copy's pending edit, before the row is written. */
	mark(marks: ShotEditMarks): void;
	/** Send the edit to Visualizer. */
	visualizer(): void;
	/** Re-send the Decent copy. */
	decent(): void;
	/** A Save emptied this bag. */
	bagEmptied(beanId: string): void;
}

/**
 * Shot detail's Save: the draft's net change, written once. The Visualizer
 * marks go first (a kill then leaves only a harmless mark), then the bag
 * settle, then one row write carrying the row's new `bagDebit`, then one
 * Visualizer sync and one Decent re-send where a changed field needs them.
 * The changed fields, or `null` when nothing was saved: no net change, a row
 * that is gone, or a manual log's date refused.
 *
 * The bag settles from what the row recorded as taken (`bagDebit`), never a
 * weight: a new bag through the core's `shot_bag_move` (the old bag gets
 * back what the row took; the dose it moves is the one the row recorded),
 * then a dose change re-settled on the new bag; a dose change alone through
 * `resettle_remaining`. A replay or a remote's copy of the hub's shot took
 * nothing, so its dose moves no bag. Where history.db holds the bags (X70),
 * the row says only that it moves them: all of this is then the store's.
 */
export function saveShotEdits(
	id: string,
	draft: ShotEditDraft,
	stores: ShotEditStores,
	out: ShotEditOutlets
): Set<ShotEditField> | null {
	const row = stores.history.get(id);
	if (!row || row.deletedAt != null) return null;
	const manual = isManualLog(row);
	if (manual && draft.completedAt !== undefined && brewDateError(draft.completedAt, Date.now())) return null;
	const after = applyShotEdits(row, draft, { grinders: stores.beans.allGrinders, manual });
	const changed = changedFields(row, after);
	if (changed.size === 0) return null;
	const effects = editEffects(row, after, changed);
	const { marks } = effects;
	if (marks.annotations || marks.barista || marks.extraction || marks.tags) out.mark(marks);

	const fromBagId = row.bean?.beanId ?? null;
	const toBagId = after.bean?.beanId ?? null;
	const oldDoseG = row.metadata.dose ?? null;
	const newDoseG = after.metadata.dose ?? null;
	let bagDebit: number | null | undefined;
	let emptied: string | null = null;
	const moves = fromBagId !== toBagId || oldDoseG !== newDoseG;
	const takes = moves && stores.beans.historyHoldsBags === true;
	if (moves && !takes) {
		const settled = stores.beans.settleShotEdit({
			fromBagId,
			toBagId,
			bagDebit: row.bagDebit ?? null,
			oldDoseG,
			newDoseG,
			replay: row.replay === true,
			mirrorCopy: row.mirrorCopy === true
		});
		if (settled.moves) bagDebit = settled.bagDebit;
		emptied = settled.emptiedBagId;
	}
	stores.history.saveShotEdits(id, draft, bagDebit, takes);
	if (effects.visualizer) out.visualizer();
	if (effects.decent) out.decent();
	if (emptied) out.bagEmptied(emptied);
	return changed;
}

// ── The draft's base, conflicts and net tags (PR #1014 review 6, 10) ─────

/** The draft keys that hold text as typed. */
const TEXT_KEYS = ['notes', 'nextPlan', 'grinderModel', 'barista', 'drinker', 'tds'] as const;
type TextKey = (typeof TEXT_KEYS)[number];

/** Every draft key that is an edit of its own (`tagsBase` goes with `tags`). */
const EDIT_KEYS = [
	'rating',
	'notes',
	'nextPlan',
	'tags',
	'grinderSetting',
	'grindRpm',
	'bean',
	'grinderModel',
	'barista',
	'drinker',
	'privacy',
	'dose',
	'tds',
	'waterG',
	'yieldOut',
	'brewTempC',
	'durationMs',
	'completedAt'
] as const satisfies readonly (keyof ShotEditDraft)[];

/** A text key's text as the row stores it, and its field shows it. */
function storedText(row: AnyShot | StoredShot, key: TextKey): string {
	switch (key) {
		case 'notes':
			return row.metadata.notes ?? '';
		case 'nextPlan':
			return row.metadata.nextPlan ?? '';
		case 'grinderModel':
			return row.grinderModel ?? '';
		case 'barista':
			return row.metadata.barista ?? '';
		case 'drinker':
			return row.metadata.drinker ?? '';
		case 'tds':
			return shotExtraction(row, row).tdsField;
	}
}

/**
 * `draft` without the edits that leave `base` (the row as stored when the
 * draft began) as it was: a field stepped away and back is no edit, so a
 * Save never writes it over a newer value from another tab or a pull
 * (review 6). With `asTyped`, a text field goes only when its text is the
 * stored text exactly, so a field showing the draft's text never loses a
 * space from under the cursor; without, by what Save would store.
 */
export function pruneDraft(
	base: AnyShot | StoredShot,
	draft: ShotEditDraft,
	ctx: ApplyContext,
	opts: { asTyped?: boolean } = {}
): ShotEditDraft {
	const out: Record<string, unknown> = {};
	for (const key of EDIT_KEYS) {
		if (!has(draft, key)) continue;
		let keep: boolean;
		if (opts.asTyped && (TEXT_KEYS as readonly string[]).includes(key)) {
			keep = ((draft[key] as string | null) ?? '') !== storedText(base, key as TextKey);
		} else if (key === 'tags') {
			// On top of the rest: a new bean's copied tags taken away is an edit.
			const { tags: _t, tagsBase: _b, ...rest } = draft;
			keep = changedFields(applyShotEdits(base, rest, ctx), applyShotEdits(base, draft, ctx)).has('tags');
		} else {
			keep = changedFields(base, applyShotEdits(base, { [key]: draft[key] }, ctx)).size > 0;
		}
		if (!keep) continue;
		out[key] = draft[key];
		if (key === 'tags' && draft.tagsBase !== undefined) out.tagsBase = draft.tagsBase;
	}
	return out as ShotEditDraft;
}

/** What each conflict check reads, by the draft keys that edit it. */
const CONFLICTS: readonly (readonly [string, readonly (keyof ShotEditDraft)[], (s: StoredShot) => unknown])[] = [
	['rating', ['rating'], (s) => s.metadata.rating ?? 0],
	['notes', ['notes'], (s) => s.metadata.notes ?? ''],
	['next time', ['nextPlan'], (s) => s.metadata.nextPlan ?? null],
	['grind', ['grinderSetting', 'grindRpm'], (s) => [s.metadata.grinderSetting ?? null, s.grindRpm ?? null]],
	['grinder', ['grinderModel'], (s) => s.grinderModel ?? null],
	['bean', ['bean'], (s) => s.bean?.beanId ?? null],
	['barista', ['barista'], (s) => s.metadata.barista ?? null],
	['drinker', ['drinker'], (s) => s.metadata.drinker ?? null],
	['privacy', ['privacy'], (s) => s.privacy ?? null],
	['dose', ['dose'], (s) => s.metadata.dose ?? null],
	['TDS', ['tds'], (s) => s.metadata.tds ?? null],
	['water', ['waterG'], (s) => s.metadata.waterG ?? null],
	['yield', ['yieldOut'], (s) => s.metadata.yieldOut ?? null],
	['temperature', ['brewTempC'], (s) => s.brewTempTarget ?? null],
	['time', ['durationMs'], (s) => s.record?.duration ?? 0],
	['date', ['completedAt'], (s) => s.completedAt]
];

/**
 * The fields `draft` edits whose stored value in `stored` moved since the
 * draft began (`base`): another tab, a pull. Save refuses rather than
 * write over them (review 6). Tags never conflict: they go on as a net
 * change. Android's `ShotEditDraft.conflicts` is the same list.
 */
export function draftConflicts(
	base: AnyShot | StoredShot,
	stored: AnyShot | StoredShot,
	draft: ShotEditDraft
): string[] {
	const out: string[] = [];
	for (const [label, keys, read] of CONFLICTS) {
		if (!keys.some((k) => has(draft, k))) continue;
		if (!same(read(base as StoredShot), read(stored as StoredShot))) out.push(label);
	}
	return out;
}

/**
 * What a Save refused over a newer stored value says: which fields, and
 * that a second Save writes the user's values over them. Android's
 * `shotConflictMessage` is the same text.
 */
export function shotConflictMessage(fields: readonly string[]): string {
	const names =
		fields.length === 0
			? 'this shot'
			: fields.length === 1
				? `the ${fields[0]}`
				: `the ${fields.slice(0, -1).join(', ')} and ${fields[fields.length - 1]}`;
	return (
		`Not saved: ${names} changed elsewhere since you started editing. ` +
		'Save again to replace it with your edit, or Discard changes to keep it.'
	);
}

/**
 * `draft` with the tags field now showing `wanted`, edited from `shown` (the
 * tags as the detail showed them, the draft applied: a new bean's copied
 * tags, a tag a pull brought in). Every tag the user added and took away
 * stays in the draft across edits, so a copied or newly pulled tag taken
 * away goes at Save (review 10), and a tag the user never touched stays.
 */
export function editDraftTags(
	draft: ShotEditDraft,
	shown: readonly string[],
	wanted: readonly string[]
): ShotEditDraft {
	const oldBase = draft.tags === undefined ? [] : (draft.tagsBase ?? []);
	const oldWanted = draft.tags ?? [];
	const addedNow = wanted.filter((t) => !shown.includes(t));
	const removedNow = shown.filter((t) => !wanted.includes(t));
	const added = [...new Set([...oldWanted.filter((t) => !oldBase.includes(t)), ...addedNow])].filter(
		(t) => !removedNow.includes(t)
	);
	const removed = [...new Set([...oldBase.filter((t) => !oldWanted.includes(t)), ...removedNow])].filter(
		(t) => !addedNow.includes(t)
	);
	return { ...draft, tags: [...wanted], tagsBase: [...new Set([...removed, ...wanted.filter((t) => !added.includes(t))])] };
}

/** What {@link saveShotDraft} did. */
export type ShotSaveOutcome =
	| { readonly kind: 'saved'; readonly changed: Set<ShotEditField> }
	/** Nothing to write (no net change, the row gone): the draft goes. */
	| { readonly kind: 'unchanged' }
	/** Refused (a refused date or TDS): nothing written, the draft stays. */
	| { readonly kind: 'refused'; readonly message: string }
	/**
	 * A field the draft edits changed elsewhere since it began: nothing
	 * written; the draft stays, to be re-based on `row` so a second Save
	 * writes the user's values on purpose.
	 */
	| { readonly kind: 'conflict'; readonly fields: string[]; readonly row: AnyShot; readonly message: string };

/**
 * Shot detail's Save with the draft's base (`base`, the row as stored when
 * the draft began): refused over a field changed elsewhere since
 * ({@link draftConflicts}); then only the fields that change `base` are
 * written ({@link pruneDraft}), through {@link saveShotEdits}. Web is
 * single-threaded, so the check and the write see the same row.
 */
export function saveShotDraft(
	id: string,
	draft: ShotEditDraft,
	base: AnyShot | StoredShot | null,
	stores: ShotEditStores,
	out: ShotEditOutlets
): ShotSaveOutcome {
	const row = stores.history.get(id);
	if (!row || row.deletedAt != null) return { kind: 'unchanged' };
	// Only what changes the base is an edit: a field put back is no edit, so
	// it neither conflicts nor writes.
	const net = base ? pruneDraft(base, draft, { grinders: stores.beans.allGrinders }) : draft;
	if (base) {
		const fields = draftConflicts(base, row, net);
		if (fields.length > 0) return { kind: 'conflict', fields, row, message: shotConflictMessage(fields) };
	}
	if (isManualLog(row) && net.completedAt !== undefined && brewDateError(net.completedAt, Date.now())) {
		return { kind: 'refused', message: 'Fix the date before saving.' };
	}
	if (draft.tds !== undefined && shotExtraction(row, row, draft.tds).refused) {
		return { kind: 'refused', message: 'Fix the TDS before saving.' };
	}
	const changed = saveShotEdits(id, net, stores, out);
	return changed ? { kind: 'saved', changed } : { kind: 'unchanged' };
}
