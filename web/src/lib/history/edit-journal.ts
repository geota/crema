/**
 * `#lib/history/edit-journal.js` — the pending journal's edits (#1315): what
 * an edit changed on a shot `history.db` already holds, kept in
 * `localStorage` while the store can't take it (a recipe change goes first,
 * SPEC §8), so a reload doesn't lose it.
 *
 * - **Only the fields that changed**, never the row: put back on the row as
 *   the store holds it then, so whatever landed meanwhile on another field
 *   (a run link, a bag's debit) stays.
 * - **Keys of its own**, `crema.history.sqlite.edit.<shot id>`: the owner's
 *   drain of new shots inserts a row only if its id is absent, and would
 *   drop an edit as already there. The history store writes these itself.
 */
import type { JournalStorage } from '#lib/history-db/pending.js';
import { EDIT_KEY_PREFIX } from '#lib/history-db/names.js';
import { rowOf, type RowRecord } from './history-db';
import type { StoredShot } from './model';
import type { ShotSummary } from '#lib/core/crema-core.js';

/** The top-level fields an edit set, and those it removed. */
export interface RowEdit {
	set: Record<string, unknown>;
	unset: string[];
}

/** `shot`'s fields as its row keeps them: no heavy part, and no summary or `record`, which follow the curve. */
function fieldsOf(shot: StoredShot): Record<string, unknown> {
	const { summary: _s, record: _r, ...fields } = rowOf(shot, null as unknown as ShotSummary) as RowRecord & Record<string, unknown>;
	return fields;
}

/** What changed from `base` to `shot`; null for nothing. */
export function editBetween(base: StoredShot, shot: StoredShot): RowEdit | null {
	const was = fieldsOf(base);
	const now = fieldsOf(shot);
	const set: Record<string, unknown> = {};
	const unset: string[] = [];
	for (const key of new Set([...Object.keys(was), ...Object.keys(now)])) {
		if (JSON.stringify(was[key]) === JSON.stringify(now[key])) continue;
		if (now[key] === undefined) unset.push(key);
		else set[key] = now[key];
	}
	return unset.length || Object.keys(set).length ? { set, unset } : null;
}

/** `shot` with `edit` put back on it. */
export function withEdit(shot: StoredShot, edit: RowEdit): StoredShot {
	const next = { ...shot, ...edit.set, id: shot.id } as StoredShot & Record<string, unknown>;
	for (const key of edit.unset) delete next[key];
	return next;
}

const keyOf = (id: string): string => EDIT_KEY_PREFIX + id;

/** The text `edit` is kept as. */
export const editText = (edit: RowEdit): string => JSON.stringify({ v: 1, ...edit });

/** Keeps `id`'s edit; whether storage took it. */
export function keepEdit(storage: JournalStorage, id: string, text: string): boolean {
	try {
		storage.setItem(keyOf(id), text);
		return true;
	} catch {
		return false;
	}
}

/** `id`'s kept text now, or null. */
export function keptEdit(storage: JournalStorage, id: string): string | null {
	try {
		return storage.getItem(keyOf(id));
	} catch {
		return null;
	}
}

export function dropEdit(storage: JournalStorage, id: string): void {
	try {
		storage.removeItem(keyOf(id));
	} catch {
		// It stays: the next load puts the same fields back and writes them again.
	}
}

/** Every edit kept, by shot id. One that can't be read stays where it is. */
export function keptEdits(storage: JournalStorage): Map<string, { edit: RowEdit; text: string }> {
	const out = new Map<string, { edit: RowEdit; text: string }>();
	try {
		for (let i = 0; i < storage.length; i++) {
			const key = storage.key(i);
			if (!key?.startsWith(EDIT_KEY_PREFIX)) continue;
			const text = storage.getItem(key);
			const v = text && parse(text);
			if (text && v) out.set(key.slice(EDIT_KEY_PREFIX.length), { edit: v, text });
		}
	} catch {
		// Storage can't be read: nothing to put back this time.
	}
	return out;
}

function parse(text: string): RowEdit | null {
	try {
		const v = JSON.parse(text);
		if (v?.v !== 1 || !v.set || typeof v.set !== 'object' || !Array.isArray(v.unset)) return null;
		return { set: v.set, unset: v.unset.filter((k: unknown) => typeof k === 'string') };
	} catch {
		return null;
	}
}
