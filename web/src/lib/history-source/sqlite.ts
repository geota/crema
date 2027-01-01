/**
 * `#lib/history-source/sqlite.js` — `history.db` behind the backup seam
 * (#310 PLAN R1w, SPEC §9, M3, S6). Rows through `HistoryDbClient`; their
 * heavy parts in `crema-history`'s `details` ({@link DetailsStore}).
 *
 * **Export: the walk.** A backup reads its shots twice, once to count what it
 * can write and once to write it. One walk fixes its set and order at
 * `portableExportBegin` (newest first, ties by id, as the P3 store lists its rows),
 * every live shot (those linked to an in-progress recipe included, X42) with
 * the raw run records but the open one fixed at the same cut,
 * and `exportRewind` starts it again for the second pass, which must yield
 * the first's ids in the same order, or the backup stops with
 * {@link ShotsMoved}. A delete
 * during a walk only holds the row (`hold_delete`), so every row of the set is
 * still there to write and the header's count is the lines written. At the
 * end, and before the next export, the holds are released: the rows still
 * held first (`deleteHeld`, one transaction), then the details of exactly
 * those, if no row has their id again (REVIEW-468 W5-1). A crash between
 * leaves details with no row, which is harmless (SPEC §2), never a row
 * without its curve. This reverses S6's order, which deleted details first
 * and could take the curve of a row an upsert brought back.
 *
 * **Restore: merge, then remove (M3).** `restoreBegin` gives the store's
 * `write_seq`. The plan's rows go in whole (`restore`), details first, each batch a
 * write in this tab's order. Last, the rows the store held when the restore
 * began (`idsCreatedBefore`), less every id in the backup, and only those the
 * plan names, are deleted. Nothing depends on what one owner wrote: an owner
 * change between batches can't make a backup row look absent, and a shot
 * captured during the restore has a later `created_seq`, so it's never in the
 * wipe. A crash leaves the union; running it again finishes it.
 */
import type { ShotSummary } from '#lib/core/crema-core.js';
import type { CaptureCheckpoint } from '#lib/history-db/recipe-capture.js';
import {
	detailsOf,
	rowOf,
	shotOfRow,
	hasHeavyParts,
	wholeOf,
	withDetails,
	type DetailsRecord,
	type RowRecord
} from '#lib/history/history-db.js';
import type { StoredShot } from '#lib/history/model.js';
import type { Applied, BagOf, ChangeSet, OnceName, Write } from '#lib/history-db/protocol.js';
import type { StoreHealth } from '#lib/utils/storage.js';
import type { LocalShot } from '#lib/restore/shots.js';
import type { DetailsStore } from './details';
import {
	ShotsMoved,
	type ExportShots,
	type HistorySource,
	type RestoredShots,
	type RestoreShotsInput
} from './types';

/** The once-only calls: each must run once on the owner it reaches (the walk lives on that connection). */
export type WalkCall = OnceName;

/** What this source needs of `HistoryDbClient` (a stage-2 client of `history.db`). */
export interface HistoryDbPort {
	read<T = unknown>(name: string, arg?: unknown): Promise<T>;
	/** A walk call, sent once and never resent. */
	once<T = unknown>(name: WalkCall, arg?: unknown): Promise<T>;
	write(write: Write): Promise<Applied>;
	onChange?(f: (c: ChangeSet) => void): () => void;
	/** The client's health: `ok`, `loading`, or why it can't use the store. */
	health?(): string;
}

export interface SqliteSourceOptions {
	db: HistoryDbPort;
	details: DetailsStore;
	/** Rows per walk step, restore batch and page. */
	batch?: number;
	/** A whole shot's summary (`#lib/history/summary.js`'s `summarize`). */
	summarize: (shot: StoredShot) => ShotSummary;
	/**
	 * Runs a release only while no restore runs in any tab, or answers null
	 * (`guards.ts`'s `apartFromRestores`). A restore's upsert of a held row
	 * ends its hold; a release racing it would delete the row it brought back.
	 */
	apartFromRestores?: <T>(f: () => Promise<T>) => Promise<T | null>;
}

/** `ExportWalk` as the wasm gives it: the token as text. */
interface Walk {
	token: string;
	count: number;
}
interface RowOut {
	id: string;
	rowJson: string;
}
interface SyncRow {
	rid: number;
	id: string;
	deletedAt: number | null;
	sampleCount: number | null;
	held: boolean;
}
interface RidId {
	rid: number;
	id: string;
}

/** A stored row as a whole shot: its fields and `details`. A row that isn't a row object is passed on as its text, for the core to omit. */
function shotOf(rowJson: string, details: DetailsRecord | undefined): StoredShot {
	let row: unknown;
	try {
		row = JSON.parse(rowJson);
	} catch {
		return rowJson as unknown as StoredShot;
	}
	const r = row as Partial<RowRecord> | null;
	if (!r || typeof r !== 'object' || !r.record || typeof r.record !== 'object') {
		return row as StoredShot;
	}
	// A native row holds its curve and profile inline: read it whole, as the
	// history does, never through the light-row path that drops them.
	const { summary: _summary, ...own } = r as RowRecord;
	const shot = own as unknown as StoredShot;
	return hasHeavyParts(shot) ? wholeOf(shot, details) : withDetails(shotOfRow(r as RowRecord).shot, details);
}

function chunks<T>(items: readonly T[], n: number): T[][] {
	const out: T[][] = [];
	for (let i = 0; i < items.length; i += n) out.push(items.slice(i, i + n));
	return out;
}

/** A write that must land: `done`, or applied before. */
function landed(a: Applied): void {
	if (a.outcome === 'done' || a.outcome === 'alreadyApplied') return;
	throw new Error(a.outcome === 'refused' ? `The history store refused a write: ${a.reason}` : `write ${a.outcome}`);
}

export class SqliteSource implements HistorySource {
	readonly kind = 'sqlite' as const;
	readonly seriesFailed = false;
	readonly restoreCapacity = null;
	readonly #db: HistoryDbPort;
	readonly #details: DetailsStore;
	readonly #batch: number;
	readonly #summarize: (shot: StoredShot) => ShotSummary;
	readonly #apart: SqliteSourceOptions['apartFromRestores'];
	#live = 0;

	constructor(o: SqliteSourceOptions) {
		this.#db = o.db;
		this.#details = o.details;
		this.#batch = o.batch ?? 100;
		this.#summarize = o.summarize;
		this.#apart = o.apartFromRestores;
		o.db.onChange?.(() => void this.countLive());
		void this.countLive();
	}

	/** Counts the live rows again for {@link liveCount}: at start and after every change notice. */
	async countLive(): Promise<number> {
		try {
			this.#live = await this.#db.read<number>('count', {});
		} catch {
			// The next change counts again.
		}
		return this.#live;
	}

	// ── Gates ──────────────────────────────────────────────────────────────

	/** The owner answers: a read goes through. Throws when it doesn't, within the client's 30 s. */
	async whenReady(): Promise<void> {
		await this.#db.read('writeSeq');
	}

	async seriesReady(): Promise<boolean> {
		try {
			await this.whenReady();
			return true;
		} catch {
			return false;
		}
	}

	liveCount(): number {
		return this.#live;
	}

	rowsHealth(): StoreHealth {
		const h = this.#db.health?.() ?? 'ok';
		if (h === 'ok' || h === 'loading') return h;
		return h === 'lost' ? 'absent' : 'unavailable';
	}

	async writeSeq(): Promise<number | null> {
		return this.#db.read<number>('writeSeq');
	}

	async readyWithin(): Promise<boolean> {
		return this.seriesReady();
	}

	/** Every id, tombstones and held rows too, by `rid`. */
	async listedIds(): Promise<ReadonlySet<string>> {
		const out = new Set<string>();
		let after = 0;
		for (;;) {
			const page = await this.#db.read<{ rows: SyncRow[] }>('syncRows', { afterRid: after, limit: this.#batch * 5 });
			if (page.rows.length === 0) break;
			for (const r of page.rows) out.add(r.id);
			after = page.rows[page.rows.length - 1].rid;
		}
		return out;
	}

	/** Details a wipe's crash left: the marker deletes them once no row lists the id. */
	async deleteOwed(id: string): Promise<void> {
		await this.#details.delete([id]);
	}

	pauseDeletes(): () => void {
		// Every delete here names its ids; a restore's are its own last step.
		return () => {};
	}

	// ── Holds (S6) ─────────────────────────────────────────────────────────

	/**
	 * Release the rows deletes held for walks that have ended, here or in a
	 * tab that's gone. Run after every export and before the next; W5 runs it
	 * at boot too.
	 *
	 * The rows first, in one transaction that removes only those still held
	 * (`deleteHeld`): an upsert that brought a row back since the listing
	 * ended its hold, so it stays (REVIEW-468 W5-1). Then the details of
	 * exactly the rows removed, and of those only the ones with no row now: a
	 * writer puts details first, so one making the id again keeps its curve.
	 * A crash between leaves details with no row, which is harmless (SPEC
	 * §2), never a row without its curve.
	 */
	async settleHolds(): Promise<number> {
		const run = async () => {
			const ids = await this.#db.once<string[]>('releaseHolds');
			if (ids.length === 0) return 0;
			const gone: string[] = [];
			for (const part of chunks(ids, this.#batch)) gone.push(...(await this.#db.once<string[]>('deleteHeld', part)));
			// Rows, held ones too, as they are now: only an id with none loses its details.
			const listed = await this.listedIds();
			for (const part of chunks(gone.filter((id) => !listed.has(id)), this.#batch)) await this.#details.delete(part);
			return gone.length;
		};
		// A restore runs: it may bring a held row back. The next export, or boot, releases.
		return this.#apart ? ((await this.#apart(run)) ?? 0) : run();
	}

	// ── Export ─────────────────────────────────────────────────────────────

	async #exportRuns(w: Walk): Promise<string[]> {
		const out: string[] = [];
		let afterId = '';
		while (true) {
			const page = await this.#db.once<string[]>('portableExportRunsAfter', { token: w.token, afterId, limit: 250 });
			out.push(...page);
			if (page.length < 250) return out;
			afterId = JSON.parse(page[page.length - 1]).id as string;
		}
	}

	async mergeRuns(records: string[]): Promise<void> {
		if (records.length) landed(await this.#db.write({ kind: 'mergeRuns', records }));
	}

	async exportShots(): Promise<ExportShots> {
		await this.settleHolds();
		const w = await this.#db.once<Walk>('portableExportBegin');
		let passes = 0;
		let order: string[] = [];
		let closed = false;
		const close = async (): Promise<void> => {
			if (closed) return;
			closed = true;
			await this.#end(w);
			await this.settleHolds().catch(() => {
				// Released before the next export, or at boot.
			});
		};
		return {
			total: w.count,
			bags: () => this.#db.once<BagOf[] | null>('portableExportBags', w.token),
			runs: () => this.#exportRuns(w),
			marks: () => this.#db.once<string[]>('portableExportMarks', w.token),
			pass: () => {
				const n = passes++;
				if (n > 1) throw new Error('A backup reads its shots twice, no more.');
				if (n === 0) return this.#walk(w, order, null, false);
				const first = order;
				order = [];
				return this.#walk(w, null, first, true);
			},
			close
		};
	}

	async #end(w: Walk): Promise<void> {
		try {
			await this.#db.once('exportEnd', w.token);
		} catch {
			// An owner that's gone took the walk with it; the next open releases its holds.
		}
	}

	/**
	 * One pass over `w`: each step's rows with their details. The first pass
	 * notes the ids in `record`; the second checks them against `expect`.
	 * Either way the pass yields exactly the walk's count.
	 */
	async *#walk(
		w: Walk,
		record: string[] | null,
		expect: readonly string[] | null,
		rewind: boolean
	): AsyncGenerator<StoredShot> {
		// The second pass: the same set from its first row, the holds kept.
		if (rewind) await this.#db.once('exportRewind', w.token);
		let seen = 0;
		for (;;) {
			const rows = await this.#db.once<RowOut[]>('exportNext', { token: w.token, n: this.#batch });
			if (rows.length === 0) break;
			const details = await this.#details.get(rows.map((r) => r.id));
			for (const r of rows) {
				if (record) record.push(r.id);
				else if (expect && expect[seen] !== r.id) throw new ShotsMoved();
				seen += 1;
				yield shotOf(r.rowJson, details.get(r.id));
			}
		}
		// Short of the count: a step went missing (an answer lost, a call run twice).
		if (seen !== w.count || (expect && seen !== expect.length)) throw new ShotsMoved();
	}

	// ── Restore ────────────────────────────────────────────────────────────

	/**
	 * The capture checkpoint (#1033 D): the stage-1 index has none, so it reads
	 * as no capture there.
	 */
	async recipeCheckpoint(): Promise<CaptureCheckpoint | null> {
		try {
			return await this.#db.once<CaptureCheckpoint | null>('recipeCaptureCheckpoint');
		} catch (e) {
			if ((e as { code?: string } | null)?.code === 'otherStage') return null;
			throw e;
		}
	}

	/**
	 * Every row, tombstones too, as the planner reads it. A row a delete holds
	 * for a walk counts as deleted (REVIEW-442 note 7). Read again if the store
	 * moved while it was read, up to three times.
	 */
	async localShots(): Promise<LocalShot[]> {
		let out: LocalShot[] = [];
		for (let i = 0; i < 3; i++) {
			const before = await this.#db.read<number>('writeSeq');
			out = await this.#readLocal();
			if ((await this.#db.read<number>('writeSeq')) === before) break;
		}
		return out;
	}

	async #readLocal(): Promise<LocalShot[]> {
		const out: LocalShot[] = [];
		let after = 0;
		for (;;) {
			const page = await this.#db.read<{ rows: SyncRow[] }>('syncRows', { afterRid: after, limit: this.#batch * 5 });
			if (page.rows.length === 0) break;
			const live = page.rows.filter((r) => !r.held && r.deletedAt == null).map((r) => r.id);
			const pinned = new Set<string>();
			for (const part of chunks(live, this.#batch)) {
				for (const g of await this.#db.read<RowOut[]>('get', part)) {
					try {
						if ((JSON.parse(g.rowJson) as { pinned?: unknown }).pinned === true) pinned.add(g.id);
					} catch {
						// Not pinned, as far as anything can tell.
					}
				}
			}
			for (const r of page.rows) {
				out.push({
					id: r.id,
					// Unknown counts as a curve, which a fill must never replace (P4w).
					hasSamples: (r.sampleCount ?? 1) > 0,
					pinned: pinned.has(r.id),
					deleted: r.held || r.deletedAt != null
				});
			}
			after = page.rows[page.rows.length - 1].rid;
		}
		return out;
	}

	async restoreShots(input: RestoreShotsInput): Promise<RestoredShots> {
		try {
			await this.#restore(input);
			return { stored: true, curvesFailed: 0 };
		} catch (e) {
			console.error('Restoring shots into history.db stopped', e);
			return { stored: false, curvesFailed: 0 };
		}
	}

	async #restore({ plan, backup, backupIds, replace, marks = [] }: RestoreShotsInput): Promise<void> {
		// 1. Where the restore begins: rows created after this are never wiped.
		const begin = await this.#db.read<number>('restoreBegin');
		const theirs = new Map<string, StoredShot>();
		for (const s of backup) if (!theirs.has(s.id)) theirs.set(s.id, s);

		// 2. Merge: what the plan writes, as `nextShots` does over rows in
		// memory. A row the plan adds that has turned up since (a pull landing
		// meanwhile) gets what it would have had, had it been here: Replace
		// overwrites it; Merge keeps it and fills its curve.
		const here = await this.#present([...plan.add, ...plan.fill]);
		const arrived = plan.add.filter((id) => here.has(id));
		const replaced = [...plan.overwrite, ...plan.revive, ...(replace ? arrived : [])];
		const fill = [...plan.fill, ...(replace ? [] : arrived)];
		const zero = new Set(plan.zeroDebit);
		const added = plan.add.filter((id) => !here.has(id));
		const addedSet = new Set(added);

		const whole: StoredShot[] = [];
		for (const id of [...added, ...replaced]) {
			const b = theirs.get(id);
			if (!b) continue;
			// A bean already here never paid for a shot from elsewhere.
			whole.push(zero.has(id) && addedSet.has(id) ? { ...b, bagDebit: 0 } : b);
		}
		for (const part of chunks(whole, this.#batch)) await this.#putWhole(part);
		for (const part of chunks(fill, this.#batch)) await this.#fill(part, here, theirs);

		// 3. The shots to match, over every row of the backup that is here, one
		// it didn't write too. A backup with no shots leaves the history alone.
		if (backupIds.size > 0) {
			const ids = marks.filter((id) => backupIds.has(id));
			landed(await this.#db.write({ kind: 'restoreMarks', ids, replace }));
		}

		// 4. Remove: the rows held when the restore began that the plan names
		// and the backup doesn't hold. Listed now, not from what was written.
		if (plan.remove.length === 0) return;
		const named = new Set(plan.remove);
		const wipe = (await this.#createdBefore(begin)).filter((id) => named.has(id) && !backupIds.has(id));
		for (const part of chunks(wipe, this.#batch)) {
			landed(await this.#db.write({ kind: 'delete', ids: part }));
		}
		// Their details, only for ids with no row at all now (REVIEW-468 W5-2).
		// A row a walk still holds keeps its details for the backup that
		// writes it, and that walk's release deletes both; a row made again
		// since keeps the details its writer put first. A crash before this
		// leaves details with no row, which is harmless (SPEC §2), and the
		// restore marker's owed deletes remove them.
		const listed = await this.listedIds();
		for (const part of chunks(wipe.filter((id) => !listed.has(id)), this.#batch)) await this.#details.delete(part);
	}

	/** Of `ids`, the rows the store shows now, by id. */
	async #present(ids: readonly string[]): Promise<Map<string, RowRecord>> {
		const out = new Map<string, RowRecord>();
		for (const part of chunks([...new Set(ids)], this.#batch)) {
			for (const g of await this.#db.read<RowOut[]>('get', part)) {
				try {
					out.set(g.id, JSON.parse(g.rowJson) as RowRecord);
				} catch {
					// Present, but not a row this can fill.
				}
			}
		}
		return out;
	}

	/** Whole shots: details first (never thinning what's stored), then their rows. */
	async #putWhole(shots: readonly StoredShot[]): Promise<void> {
		const kept = await this.#details.put(shots.map(detailsOf), 'keep');
		const rows = shots.map((s) => {
			const d = kept.get(s.id);
			return { rowJson: JSON.stringify(rowOf(s, this.#summarize(withDetails(s, d)))) };
		});
		landed(await this.#db.write({ kind: 'restore', rows }));
	}

	/**
	 * The backfill rule: the backup's curve onto a row here that has none,
	 * never over one. A row whose count is unknown is never filled.
	 */
	async #fill(ids: readonly string[], here: Map<string, RowRecord>, theirs: Map<string, StoredShot>): Promise<void> {
		const rows: { shot: StoredShot; samples: StoredShot['record']['samples']; duration: number }[] = [];
		for (const id of ids) {
			const row = here.get(id);
			const b = theirs.get(id);
			if (!row || !b || row.summary?.sampleCount !== 0 || b.record.samples.length === 0) continue;
			const { shot } = shotOfRow(row);
			rows.push({ shot, samples: b.record.samples, duration: b.record.duration || row.record.duration });
		}
		if (rows.length === 0) return;
		const kept = await this.#details.put(
			rows.map((r) => ({ id: r.shot.id, samples: [...r.samples], profile: null, brewSeries: null })),
			'keep'
		);
		const out = rows.map((r) => {
			const shot: StoredShot = { ...r.shot, record: { duration: r.duration, samples: [] } };
			return { rowJson: JSON.stringify(rowOf(shot, this.#summarize(withDetails(shot, kept.get(shot.id))))) };
		});
		landed(await this.#db.write({ kind: 'upsert', rows: out }));
	}

	/** Every id the store held when the restore began, held and tombstoned rows too, by `rid`. */
	async #createdBefore(begin: number): Promise<string[]> {
		const out: string[] = [];
		let after = 0;
		for (;;) {
			const page = await this.#db.read<RidId[]>('idsCreatedBefore', { beginSeq: begin, afterRid: after, limit: this.#batch * 5 });
			if (page.length === 0) break;
			for (const r of page) out.push(r.id);
			after = page[page.length - 1].rid;
		}
		return out;
	}
}

