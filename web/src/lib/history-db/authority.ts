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
 * A folder or a finished file that no record names proves nothing. When either
 * durable record can't be read, it may name a newer history than the rest do,
 * so nothing can be told, whatever the marker and the other one say: the
 * caller takes neither an older file nor the older store. The older store is
 * right only where both were read and name nothing, or where the browser has
 * no private file system at all, and so no `history.db`.
 */
import { DONE_RECORD_NAME, PUBLISHED_PREFIX } from './names.js';
import { readInTime } from './read-in-time.js';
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

/** A pool's repair generation is a `u32` in the engine. */
const MAX_FOLDER = 0xffff_ffff;

/**
 * The history an OPFS root entry's name publishes, or null for any other
 * entry: only the numbers a folder and a file (`generationOf`) can have.
 */
export function parsePublishedName(name: string): HistoryId | null {
	if (!name.startsWith(PUBLISHED_PREFIX)) return null;
	const m = /^(0|[1-9][0-9]{0,9})-(0|[1-9][0-9]{0,5})$/.exec(name.slice(PUBLISHED_PREFIX.length));
	if (!m || Number(m[1]) > MAX_FOLDER) return null;
	return { poolGeneration: Number(m[1]), generation: Number(m[2]) };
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
	/** One or both can't be read. `top`: the history the other names, if it does; the unread one may name a newer. */
	| { kind: 'failed'; error: string; top: HistoryId | null }
	| { kind: 'noFiles'; error: string };

type Read<T> = { ok: true; value: T } | { ok: false; error: unknown };

async function attempt<T>(read: () => Promise<T>): Promise<Read<T>> {
	try {
		return { ok: true, value: await read() };
	} catch (error) {
		return { ok: false, error };
	}
}

/** Reads both durable records, each whether or not the other can be; `null` is a browser without OPFS, which has none. */
export async function readRecords(reader: RecordReader | null): Promise<Records> {
	if (!reader) return { kind: 'read', published: [], done: null, torn: false, top: null };
	const names = await attempt(() => reader.names());
	const record = await attempt(() => reader.doneRecord());
	const published = (names.ok ? names.value : []).map(parsePublishedName).filter((id): id is HistoryId => id !== null);
	const text = record.ok ? record.value : null;
	const parsed = text === null ? null : parseDoneRecord(text);
	const done = parsed && { poolGeneration: parsed.poolGeneration, generation: parsed.generation };
	const top = newest(done ? [...published, done] : published);
	if (names.ok && record.ok) return { kind: 'read', published, done, torn: text !== null && !done, top };
	const errors = [names, record].flatMap((r) => (r.ok ? [] : [r.error]));
	// One that answered, or failed another way, had a private file system to read.
	if (errors.length === 2 && errors.every((e) => e instanceof NoPrivateFiles)) return { kind: 'noFiles', error: (errors[0] as Error).message };
	const e = errors[0] as Error | undefined;
	return { kind: 'failed', error: e instanceof NoPrivateFiles ? e.message : (e?.name ?? String(e)), top };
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
	/** The durable records can't be read: there may be a history, and `known`, the newest the rest name, may be an older one. */
	| { kind: 'unknown'; error: string; known: HistoryId | null };

/** Which file is the history. Writes nothing. */
export async function findHistory(storage: MarkerStorage, reader: RecordReader | null): Promise<Found> {
	const records = await readRecords(reader);
	// After the records: a marker written meanwhile is newer than what they said.
	const m: Marker | null = readMarker(storage);
	const marked = m?.state === 'done' ? { poolGeneration: m.poolGeneration, generation: m.generation } : null;
	if (records.kind === 'noFiles' && !marked) return records;
	if (records.kind === 'noFiles') return { kind: 'unknown', error: records.error, known: marked };
	const durable = records.top && (!marked || isNewer(records.top, marked)) ? records.top : null;
	if (records.kind === 'failed') return { kind: 'unknown', error: records.error, known: durable ?? marked };
	if (durable) return { kind: 'history', id: durable, by: 'durable' };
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

/** The durable records in OPFS, for the page and the Worker; null where there is no OPFS. A read that hangs is one that failed ({@link readInTime}). */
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
		names: () => readInTime(async () => {
			const root = await open();
			const names: string[] = [];
			for await (const name of (root as unknown as { keys(): AsyncIterable<string> }).keys()) names.push(name);
			return names;
		}),
		doneRecord: () => readInTime(async () => {
			const root = await open();
			let handle: FileSystemFileHandle;
			try {
				handle = await root.getFileHandle(DONE_RECORD_NAME);
			} catch (e) {
				if ((e as DOMException)?.name === 'NotFoundError') return null;
				throw e;
			}
			return (await handle.getFile()).text();
		})
	};
}
