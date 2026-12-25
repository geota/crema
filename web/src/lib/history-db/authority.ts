/**
 * `#lib/history-db/authority.js` — which file is the history (#1343). The one
 * place that decides, for the start, a recovery and the owner's Worker.
 *
 * Two numbers name the history: the folder (`poolGeneration`, a repair makes a
 * new one), then the file in it (`generation`, a recovery makes a new one).
 * Three records may hold them, and the highest pair is the history:
 *
 * - **The published names**, `.crema-history-at-<folder>-<file>` at the OPFS
 *   root: one empty file for each history, whose name says it all, so none can
 *   be half-written and nothing is written over. One is added only once its
 *   history file was opened and says `done`.
 * - **The done-record** (`marker.ts`), one file written over each time. Still
 *   written, for builds from before the names, and still read, for theirs.
 * - **The marker** in `localStorage`, a copy: a stale one is corrected, and one
 *   that can't be saved changes nothing.
 *
 * A folder or a finished file that no record names proves nothing. Records
 * that can't be read say nothing either, marker or not: `history.db` may be
 * the history, so the caller takes neither an older file nor the older store.
 * Only a browser with no private file system at all has no `history.db`.
 */
import { DONE_RECORD_NAME, PUBLISHED_PREFIX } from './names.js';
import { doneRecordText, parseDoneRecord, readMarker, type Marker, type MarkerStorage } from './marker.js';

/** Which history: its folder, then its file. */
export interface HistoryId {
	/** The `crema-db` pool's repair generation (0: `.crema-history-db`). */
	poolGeneration: number;
	/** 0: `history.db`; `n`: `history-<n>.db`. */
	generation: number;
}

/** Whether `a` came after `b`: a later folder, or a later file in the same one. */
export function isNewer(a: HistoryId, b: HistoryId): boolean {
	return a.poolGeneration !== b.poolGeneration ? a.poolGeneration > b.poolGeneration : a.generation > b.generation;
}

export const sameHistory = (a: HistoryId, b: HistoryId) => a.poolGeneration === b.poolGeneration && a.generation === b.generation;

function newest(ids: readonly HistoryId[]): HistoryId | null {
	return ids.reduce<HistoryId | null>((top, id) => (top && !isNewer(id, top) ? top : id), null);
}

/** The published name of `id`. */
export function publishedName(id: HistoryId): string {
	return `${PUBLISHED_PREFIX}${id.poolGeneration}-${id.generation}`;
}

/** The history an OPFS root entry's name publishes, or null for any other entry. */
export function parsePublishedName(name: string): HistoryId | null {
	if (!name.startsWith(PUBLISHED_PREFIX)) return null;
	const m = /^(0|[1-9][0-9]{0,9})-(0|[1-9][0-9]{0,9})$/.exec(name.slice(PUBLISHED_PREFIX.length));
	return m ? { poolGeneration: Number(m[1]), generation: Number(m[2]) } : null;
}

/** This window has no private file system: a private one in Firefox or Safari, or storage switched off. */
export class NoPrivateFiles extends Error {}

/**
 * How `getDirectory` itself refuses where there is no private file system:
 * Firefox's private windows and blocked storage (`SecurityError`), Safari's
 * private windows (`UnknownError`). WebKit gives a passing failure of
 * `getDirectory` the same name, so on Safari alone those two look the same.
 * Any other name, and any failure after it answered, is a read that failed.
 */
const NO_PRIVATE_FILES = new Set(['SecurityError', 'NotSupportedError', 'UnknownError']);

/** Reads the durable records. A read that fails throws, {@link NoPrivateFiles} where there can be none. */
export interface RecordReader {
	/** Every name at the OPFS root. */
	names(): Promise<string[]>;
	/** The done-record's text, or null when there's none. */
	doneRecord(): Promise<string | null>;
}

/** The Worker's side: it alone writes them. */
export interface RecordWriter extends RecordReader {
	/** Adds an empty file `name` at the OPFS root, or finds it there. */
	addName(name: string): Promise<void>;
	/** Writes the done-record over the last. */
	writeDoneRecord(text: string): Promise<void>;
}

/** What the durable records say. */
export type Records =
	| {
			kind: 'read';
			published: HistoryId[];
			done: HistoryId | null;
			/** A done-record is there but doesn't parse (a write cut short): some file said `done`. */
			torn: boolean;
			/** The history they name, or null when they name none. */
			top: HistoryId | null;
	  }
	| { kind: 'failed'; error: string }
	| { kind: 'noFiles'; error: string };

/** Reads both durable records; `null` is a browser without OPFS, which has none. */
export async function readRecords(reader: RecordReader | null): Promise<Records> {
	if (!reader) return { kind: 'read', published: [], done: null, torn: false, top: null };
	let names: string[];
	let text: string | null;
	try {
		names = await reader.names();
		text = await reader.doneRecord();
	} catch (e) {
		if (e instanceof NoPrivateFiles) return { kind: 'noFiles', error: e.message };
		return { kind: 'failed', error: (e as Error)?.name ?? String(e) };
	}
	const published = names.map(parsePublishedName).filter((id): id is HistoryId => id !== null);
	const parsed = text === null ? null : parseDoneRecord(text);
	const done = parsed && { poolGeneration: parsed.poolGeneration, generation: parsed.generation };
	return { kind: 'read', published, done, torn: text !== null && !done, top: newest(done ? [...published, done] : published) };
}

export type Found =
	/** This file is the history. `by`: what named it; `durable` when the marker was missing or older. */
	| { kind: 'history'; id: HistoryId; by: 'marker' | 'durable' }
	/** No record names a file, but one cut short says there is one: look for it, never copy the older store. */
	| { kind: 'search' }
	/** Nothing says there is a history yet. */
	| { kind: 'none' }
	/** No private file system in this window, and no marker: there is no `history.db` here. */
	| { kind: 'noFiles'; error: string }
	/** The durable records can't be read: there may be a history, and `marked` (the marker's) may be an older one. */
	| { kind: 'unknown'; error: string; marked: HistoryId | null };

/** Which file is the history. Writes nothing. */
export async function findHistory(storage: MarkerStorage, reader: RecordReader | null): Promise<Found> {
	const records = await readRecords(reader);
	// After the records: a marker written meanwhile is newer than what they said.
	const m: Marker | null = readMarker(storage);
	const marked = m?.state === 'done' ? { poolGeneration: m.poolGeneration, generation: m.generation } : null;
	if (records.kind === 'noFiles' && !marked) return records;
	if (records.kind !== 'read') return { kind: 'unknown', error: records.error, marked };
	if (records.top && (!marked || isNewer(records.top, marked))) return { kind: 'history', id: records.top, by: 'durable' };
	if (marked) return { kind: 'history', id: marked, by: 'marker' };
	return records.torn ? { kind: 'search' } : { kind: 'none' };
}

/**
 * Makes `id` the history: its published name, then the done-record for older
 * builds, each only if `known` lacks it. Call it only for a file that was
 * opened and says `done`. Throws when the name can't be saved; a done-record
 * that can't be is only logged, as the name is there.
 */
export async function publishHistory(
	w: RecordWriter,
	id: HistoryId,
	at: number,
	o: { known?: Records; log?(line: string): void } = {}
): Promise<void> {
	const known = o.known?.kind === 'read' ? o.known : null;
	if (!known?.published.some((p) => sameHistory(p, id))) await w.addName(publishedName(id));
	if (known?.done && sameHistory(known.done, id)) return;
	try {
		await w.writeDoneRecord(doneRecordText({ ...id, at }));
	} catch (e) {
		o.log?.(`the done-record wasn't written (${(e as Error)?.name ?? String(e)}); the published name keeps it`);
	}
}

/** The durable records in OPFS, for the page and the Worker; null where there is no OPFS. */
export function opfsRecords(): RecordReader | null {
	if (typeof navigator === 'undefined' || !navigator.storage?.getDirectory) return null;
	const open = async () => {
		try {
			return await navigator.storage.getDirectory();
		} catch (e) {
			const name = (e as DOMException)?.name;
			throw NO_PRIVATE_FILES.has(name) ? new NoPrivateFiles(name) : e;
		}
	};
	return {
		async names() {
			const root = await open();
			const names: string[] = [];
			for await (const name of (root as unknown as { keys(): AsyncIterable<string> }).keys()) names.push(name);
			return names;
		},
		async doneRecord() {
			const root = await open();
			let handle: FileSystemFileHandle;
			try {
				handle = await root.getFileHandle(DONE_RECORD_NAME);
			} catch (e) {
				if ((e as DOMException)?.name === 'NotFoundError') return null;
				throw e;
			}
			return (await handle.getFile()).text();
		}
	};
}
