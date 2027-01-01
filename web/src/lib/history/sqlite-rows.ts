/**
 * `#lib/history/sqlite-rows.js` — the history store's rows in `history.db`
 * after the flip (#310 SPEC §2, §9, §11 stage 2, PLAN W5): what the store
 * asks of `crema-history` (`HistoryDb`), answered by a stage-2
 * `HistoryDbClient` for the rows and IndexedDB `details` for the heavy parts.
 *
 * - **Writes go only to `history.db` and `details`** (SPEC §11). Details
 *   first, then the row, as every writer does (SPEC §2). The details writes
 *   never touch `crema-history`'s `rows` or `meta`: those are the old copy,
 *   and stay byte for byte as the flip left them (rule 3).
 * - **A delete** removes the rows through the store's `delete`, then the
 *   details of exactly the ids that have no row now: a row an export walk
 *   holds keeps its details until the hold's release (S6), and an id made
 *   again meanwhile keeps its new ones (REVIEW-468 W5-2).
 * - **`meta.migration`** is the P3 store's own late-row bookkeeping, which
 *   lives in `history.db` after the flip (`p3_migration`, S13), so the pre-P3
 *   late-row step goes on there. No other `meta` key is written.
 * - **The pending journal** (M5) is stage 2's: one `localStorage` key per
 *   shot (`crema.history.sqlite.pending.<id>`), drained by the owner tab. P3's
 *   `crema.history.pending` is read once as late rows, never written.
 */
import type { BehindShots, ShotPair, ShotSummary } from '#lib/core/crema-core.js';
import type { HistoryDbClient } from '#lib/history-db/client.js';
import { appendPending, parseEntry, pendingKey, type JournalStorage } from '#lib/history-db/pending.js';
import type { Applied, Live, RunEdit } from '#lib/history-db/protocol.js';
import type { DetailsStore } from '#lib/history-source/details.js';
import {
	HistoryDbLost,
	META_MIGRATION,
	META_WRITE_SEQ,
	detailsOf,
	fillHeavy,
	keepHeavy,
	rowOf,
	withDetails,
	type DetailsRecord,
	type RowRecord,
	type ShotWrite,
	type WrittenDetails
} from './history-db';
import type { StoredShot } from './model';
import { summarize as summarizeShot } from './summary';

/** What the adapter uses of a stage-2 client. */
export type SqliteClient = Pick<
	HistoryDbClient,
	'read' | 'write' | 'once' | 'addDebit' | 'writing' | 'onBagsNotReady' | 'resendWrites' | 'status' | 'onStatus' | 'onChange' | 'onRecipeBusy' | 'importLate' | 'recover' | 'snapshot' | 'snapshotInfo'
> & Partial<Pick<HistoryDbClient, 'acquire' | 'drain'>>;

/** How long `open` waits for the owner to answer before the store is `unavailable`. */
export const OPEN_WAIT_MS = 15_000;

/** The `history.db` truth file was written by a newer build (`too_new`). */
export class HistoryDbTooNew extends Error {
	constructor() {
		super('Shot history was saved by a newer version of Crema. Update the app to open it.');
		this.name = 'HistoryDbTooNew';
	}
}

/** The reason a stage-2 boot whose truth couldn't be told gives (`StageChoice.unavailable`). */
export const STAGE_UNKNOWN = 'stageUnknown';

/**
 * The client of a stage-2 boot that couldn't tell which file is the truth
 * (REVIEW-473): always `unavailable`, every call refused. The store is
 * `unavailable` at once, new shots go to the pending journal, and the next
 * boot looks again.
 */
export function unavailableClient(why: string): SqliteClient {
	const refuse = () => Promise.reject(new Error(`Shot history isn't available this time (${why}). Reload to try again.`));
	return {
		status: { health: 'unavailable', reason: STAGE_UNKNOWN, message: `Shot history isn't available this time (${why}).`, owner: null, ownerHere: false },
		onStatus: () => () => {},
		onChange: () => () => {},
		onRecipeBusy: () => () => {},
		onBagsNotReady: () => () => {},
		resendWrites: () => {},
		read: refuse,
		once: refuse,
		write: refuse,
		addDebit: refuse,
		writing: false,
		importLate: refuse,
		recover: refuse,
		snapshot: refuse,
		snapshotInfo: async () => []
	} as SqliteClient;
}

/** Rows per `get`. */
const GET_ROWS = 200;

/**
 * The subset of `HistoryDb` the store uses, over `history.db`. Throws
 * {@link HistoryDbLost} when the file is `lost`.
 */
export class SqliteRows {
	readonly #c: SqliteClient;
	readonly #details: DetailsStore;
	// Ordered captures hold the whole shot in SQLite, not P3 details.
	readonly #inlineRows = new Set<string>();
	/** One of these rows may be older than the stored one by now: the Worker changed (`HistoryStore.catchUp`). */
	stale: (ids: readonly string[]) => boolean = () => false;

	constructor(client: SqliteClient, details: DetailsStore) {
		this.#c = client;
		this.#details = details;
	}

	/** Resolves once the owner serves `history.db`; throws as the store's open would. */
	async open(ms = OPEN_WAIT_MS): Promise<void> {
		const check = (): 'ok' | Error | null => {
			const s = this.#c.status;
			if (s.health === 'ok') return 'ok';
			if (s.health === 'lost') return new HistoryDbLost();
			if (s.health === 'too_new') return new HistoryDbTooNew();
			if (s.health === 'unavailable' && s.reason === STAGE_UNKNOWN) return new Error(s.message ?? 'Shot history is not available.');
			return null;
		};
		const now = check();
		if (now === 'ok') return;
		if (now) throw now;
		await new Promise<void>((resolve, reject) => {
			const t = setTimeout(() => {
				off();
				reject(new Error(this.#c.status.message ?? 'The shot history did not answer.'));
			}, ms);
			const off = this.#c.onStatus(() => {
				const v = check();
				if (v === null) return;
				clearTimeout(t);
				off();
				if (v === 'ok') resolve();
				else reject(v);
			});
		});
	}

	close(): void {
		// The client is the app's; it closes with the tab.
	}

	async #read<T>(name: Parameters<SqliteClient['read']>[0], arg?: unknown): Promise<T> {
		try {
			return await this.#c.read<T>(name, arg);
		} catch (e) {
			if (this.#c.status.health === 'lost') throw new HistoryDbLost();
			throw e;
		}
	}

	async meta<T>(key: string): Promise<T | undefined> {
		if (key === META_WRITE_SEQ) return (await this.writeSeq()) as T;
		if (key !== META_MIGRATION) return undefined;
		const text = await this.#read<string | null>('metaValue', 'p3_migration');
		if (typeof text !== 'string') return undefined;
		try {
			return JSON.parse(text) as T;
		} catch {
			return undefined;
		}
	}

	/** Only the P3 store's own migration record, into `history.db` (S13). */
	async setMeta(key: string, value: unknown): Promise<void> {
		if (key !== META_MIGRATION) throw new Error(`history.db keeps no ${key}`);
		this.#check(await this.#c.write({ kind: 'p3Migration', text: JSON.stringify(value) }));
	}

	async writeSeq(): Promise<number> {
		return Number(await this.#read('writeSeq')) || 0;
	}

	/** Every row, tombstones too; rows an export holds are deleted to the user, so not here. */
	async allRows(): Promise<RowRecord[]> {
		const out: RowRecord[] = [];
		let after = 0;
		for (;;) {
			const page = await this.#read<{ rows: { rid: number; id: string; held: boolean }[] }>('syncRows', { afterRid: after, limit: 1000 });
			if (page.rows.length === 0) break;
			const ids = page.rows.filter((r) => !r.held).map((r) => r.id);
			for (const r of (await this.rowsOf(ids)).values()) out.push(r);
			after = page.rows[page.rows.length - 1].rid;
		}
		return out;
	}

	async rowsOf(ids: readonly string[]): Promise<Map<string, RowRecord>> {
		const out = new Map<string, RowRecord>();
		for (let i = 0; i < ids.length; i += GET_ROWS) {
			const got = await this.#read<{ id: string; rowJson: string }[]>('get', ids.slice(i, i + GET_ROWS));
			for (const g of got) {
				try {
					const raw = JSON.parse(g.rowJson) as RowRecord;
					if (!raw.summary && Array.isArray(raw.record?.samples)) {
						const shot = raw as unknown as StoredShot;
						this.#inlineRows.add(g.id);
						out.set(g.id, rowOf(shot, summarizeShot(shot)));
					} else {
						this.#inlineRows.delete(g.id);
						out.set(g.id, raw);
					}
				} catch {
					// Not a row object: the core stores only JSON objects, so never here.
				}
			}
		}
		return out;
	}

	async detailsOf(ids: readonly string[]): Promise<Map<string, DetailsRecord>> {
		const inline = ids.filter((id) => this.#inlineRows.has(id));
		if (!inline.length) return this.#details.get(ids);
		const found = new Map<string, DetailsRecord>();
		for (let i = 0; i < inline.length; i += GET_ROWS) {
			const got = await this.#read<{ id: string; rowJson: string }[]>('get', inline.slice(i, i + GET_ROWS));
			for (const g of got) {
				const raw = JSON.parse(g.rowJson) as StoredShot & { summary?: ShotSummary };
				if (!raw.summary && Array.isArray(raw.record?.samples)) found.set(g.id, detailsOf(raw));
			}
		}
		// Older ordinary rows still keep their details in IndexedDB. Never
		// substitute those stale details for an inline authority row.
		const rest = ids.filter((id) => !this.#inlineRows.has(id));
		if (rest.length) for (const [id, detail] of await this.#details.get(rest)) found.set(id, detail);
		return found;
	}

	/** Details first, then the rows, in this tab's write order (M11). */
	async putShots(
		shots: readonly ShotWrite[],
		summarize: (shot: StoredShot) => ShotSummary
	): Promise<{ seq: number; written: WrittenDetails; duplicates: { id: string; existingId: string }[]; emptied: string[] }> {
		const written: WrittenDetails = new Map();
		const inline = shots.filter((w) => this.#inlineRows.has(w.shot.id));
		const inlineDetails = inline.length ? await this.detailsOf(inline.map((w) => w.shot.id)) : new Map<string, DetailsRecord>();
		const keep = shots.filter((w) => !this.#inlineRows.has(w.shot.id) && w.details && !w.fill).map((w) => detailsOf(w.shot));
		const fill = shots.filter((w) => !this.#inlineRows.has(w.shot.id) && w.details && w.fill).map((w) => detailsOf(w.shot));
		const kept = new Map<string, DetailsRecord>();
		for (const [part, how] of [
			[keep, 'keep'],
			[fill, 'fill']
		] as const) {
			if (part.length === 0) continue;
			for (const [id, d] of await this.#details.put(part, how)) kept.set(id, d);
		}
		const rows: { rowJson: string; pulled?: boolean }[] = [];
		// A restore's: they replace the stored row whole, its `bagDebit` too (X70).
		const whole: { rowJson: string }[] = [];
		for (const w of shots) {
			if (this.#inlineRows.has(w.shot.id)) {
				const stored = inlineDetails.get(w.shot.id);
				if (!stored) throw new Error('Inline authority shot changed; reload before editing');
				const details = w.details ? (w.fill ? fillHeavy(detailsOf(w.shot), stored) : keepHeavy(detailsOf(w.shot), stored)) : stored;
				const inlined = withDetails(w.shot, details);
				if (w.details) written.set(w.shot.id, { details, summary: summarize(inlined) });
				// Metadata edits of an inline row must never turn it into a
				// legacy row with missing IndexedDB telemetry.
				const rowJson = JSON.stringify(inlined);
				if (w.restore) whole.push({ rowJson });
				else rows.push({ rowJson, ...(w.pulled ? { pulled: true } : {}) });
				continue;
			}
			let summary: ShotSummary;
			if (w.details) {
				const d = kept.get(w.shot.id);
				if (!d) throw new Error(`The details of ${w.shot.id} weren't written`);
				summary = summarize(withDetails(w.shot, d));
				written.set(w.shot.id, { details: d, summary });
			} else {
				if (!w.summary) throw new Error(`No summary for a row-only write of ${w.shot.id}`);
				summary = w.summary;
			}
			const rowJson = JSON.stringify(rowOf(w.shot, summary));
			if (w.restore) whole.push({ rowJson });
			else rows.push({ rowJson, ...(w.pulled ? { pulled: true } : {}) });
		}
		const restored = whole.length ? this.#check(await this.#c.write({ kind: 'restore', rows: whole })) : null;
		if (rows.length === 0) return { seq: restored ?? (await this.writeSeq()), written, duplicates: [], emptied: [] };
		if (this.stale(shots.map((w) => w.shot.id))) throw new Error('The shot history’s Worker changed before the write.');
		const a = await this.#c.write({ kind: 'upsert', rows });
		const seq = this.#check(a) ?? (await this.writeSeq());
		// N8: a pulled row another row already holds wasn't stored. Its
		// details, written first under its own id, belong to no row: they go,
		// if still no row has that id.
		const duplicates = a.outcome === 'done' ? (a.written.duplicates ?? []) : [];
		if (duplicates.length > 0) {
			const ids = duplicates.map((d) => d.id);
			const still = new Set(await this.#read<string[]>('existing', ids));
			await this.#details.delete(ids.filter((id) => !still.has(id))).catch(() => {});
			for (const id of ids) written.delete(id);
		}
		return { seq, written, duplicates, emptied: a.outcome === 'done' ? (a.written.bags?.emptied ?? []) : [] };
	}

	/** The rows, then the details of the ids no row has now (S6, REVIEW-468 W5-2). */
	async delete(ids: readonly string[]): Promise<number> {
		if (ids.length === 0) return this.writeSeq();
		const seq = this.#check(await this.#c.write({ kind: 'delete', ids: [...ids] }));
		const still = new Set(await this.#read<string[]>('existing', [...ids]));
		const gone = ids.filter((id) => !still.has(id));
		await this.#details.delete(gone);
		return seq ?? (await this.writeSeq());
	}

	/** The shots to match, by id. */
	marks(): Promise<string[]> {
		return this.#read<string[]>('matchMarks');
	}

	/** The shots that can be behind the graph for `pair`. */
	shotsBehind(pair: ShotPair): Promise<BehindShots> {
		return this.#read<BehindShots>('shotsBehind', pair);
	}

	/** Takes a shot out of its run, or puts it back, or its mark or pin; the ids of the rows that changed, deleted ones too. */
	async editRun(edit: RunEdit): Promise<string[]> {
		const a = await this.#c.write(edit);
		this.#check(a);
		return a.outcome === 'done' ? [...a.written.change.upserted, ...a.written.change.deleted] : [edit.shotId];
	}

	/** The live libraries, in this tab's write order. */
	async setLive(live: Live): Promise<void> {
		this.#check(await this.#c.write({ kind: 'setLive', live }));
	}

	/** Never on stage 2: a recovery writes a new file (S9). */
	async clearAll(): Promise<number> {
		throw new Error('history.db is never cleared');
	}

	/**
	 * Late rows by the id rule (SPEC §11 step 8): inserted only if neither
	 * `migration_source` nor `history.db` has the id, a pulled duplicate
	 * skipped; every id then joins `migration_source`, so each imports once.
	 */
	importLate(rows: readonly RowRecord[]): Promise<{ imported: string[]; known: string[]; duplicates: string[] }> {
		return this.#c.importLate(rows.map((r) => ({ rowJson: JSON.stringify(r) })));
	}

	/** `done`'s seq, or null; `refused` throws. */
	#check(a: Applied): number | null {
		if (a.outcome === 'done') return a.written.change.seq;
		if (a.outcome === 'refused') throw new Error(`history.db refused the write: ${a.reason}`);
		return null;
	}
}

/** The store's pending journal, as a backend keeps it. */
export interface RowJournal {
	/** Keep `shot`'s row until the store holds it; whether it was kept. */
	add(shot: StoredShot, summary: ShotSummary): boolean;
	/** The store holds them now (or deleted them): their entries go. */
	drop(ids: readonly string[]): void;
}

/**
 * Stage 2's journal (M5): one entry per shot, with no write seq, for the
 * owner's insert-if-absent. `revs` is each shot's last edition here, which
 * outlives its entry: a drain may take one while the page still edits the shot.
 */
export function sqliteJournal(storage: JournalStorage, revs: Map<string, number> = new Map()): RowJournal {
	return {
		add(shot, summary) {
			try {
				const row = JSON.stringify(rowOf(shot, summary));
				const text = storage.getItem(pendingKey(shot.id));
				const kept = text === null ? null : parseEntry(text);
				if (kept?.row === row) return true;
				const last = Math.max(revs.get(shot.id) ?? 0, kept?.row ? (kept.rev ?? 1) : 0);
				appendPending(storage, row, last > 0 ? { rev: last + 1 } : undefined);
				revs.set(shot.id, last + 1);
				return true;
			} catch {
				return false;
			}
		},
		drop(ids) {
			for (const id of ids) {
				try {
					// A deletion waits until the store confirms it (`drainPending`).
					if (parseEntry(storage.getItem(pendingKey(id)) ?? '')?.gone) continue;
					storage.removeItem(pendingKey(id));
				} catch {
					// It stays; the drain finds the row there and leaves it.
				}
			}
		}
	};
}
