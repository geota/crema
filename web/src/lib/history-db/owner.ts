/**
 * `#lib/history-db/owner.js` — the history Worker's side (#310 SPEC §8, PLAN
 * W1): it takes the owner lock, installs its pool and opens its file, and then
 * answers every tab, its own included, one call at a time.
 *
 * - **The Worker takes the lock** (S1), so a Worker that crashes or is killed
 *   releases it. Its page only asks it to `acquire`, `release` or `stop`.
 * - **Install, with retries.** The previous owner's handles can outlive its
 *   lock, so an install that fails on a held handle is retried, 100 ms doubling
 *   to 5 s, for about 30 s, before the file is `unavailable` (`index_fallback`
 *   on stage 1).
 * - **Lost or unavailable** comes from `poolInfo().files`, not from
 *   `cantOpen` (REVIEW-444 note 7): an `authority` file the pool doesn't list
 *   is `lost`; one it lists but can't open is `unavailable`, or `lost` when
 *   it's corrupt or foreign. An `authority` file is never created here.
 * - **A repair generation's file** is opened only when it was published
 *   (`authority.ts`): the repair's own report says that its copy finished, not
 *   that this file is the history, and a later recovery there isn't in it.
 * - **One call at a time** (REVIEW-444 note 5): every request, from any tab,
 *   waits for the one before it, so no call runs while another waits for a
 *   pool slot.
 * - **Owner ready** goes out on `crema-history-rpc` when it starts serving,
 *   and again to every hello; **gone** when it lets go. Both come from the
 *   Worker, as every reply does: a frozen page's main thread still gets
 *   `BroadcastChannel` messages, its Worker doesn't (W0).
 * - **Writes** go through the store's `apply` with the tab's write seq (M11),
 *   so a resend, or a resend to the next owner, is applied once. A client of
 *   another stage may read but not write (M1). Every write's `ChangeSet` goes
 *   out on `crema-history-changes`.
 * - **Release** (handover, the page hidden and idle, a factory reset):
 *   finish the calls queued until the queue is quiet, close the file, pause
 *   the pool, then let the lock go. `pause` refuses while a file is open, so
 *   the order is the rule. A `retry` while letting go is ignored, and an open
 *   in progress stops at its next step, so nothing opens after the lock is
 *   gone (REVIEW-456 F3); an `acquire` while letting go queues again after.
 * - **A paused pool** lists no files, so it is `unavailable`, never `lost` (N3).
 * - **A truth file is served only once it says `done`** (W5): a `copying`
 *   copy that a marker names is `lost`, left as it is, never `ok`.
 * - **The drain** (M5, F2) applies a journaled capture as its own write, under
 *   its tab and seq, so a capture that already landed is never inserted again,
 *   even after the user deleted it or while an export holds it.
 * - **Stage 1's index** (W2): once the index is open, its upkeep
 *   (`index-sync.ts`) keeps it in step with the P3 store, which it reads
 *   itself. Until the boot check passes or its full diff is done the index
 *   is behind, so the owner says `index_fallback` and refuses its reads, and
 *   every tab lists from its in-memory rows (SPEC §3 "A miss"). An index call
 *   that fails for good closes the file and opens it again (`create`), so an
 *   index deleted under the owner is rebuilt. `live` takes a tab's live
 *   libraries for the index's queries.
 * - **Every change set** goes out once, in `write_seq` order: a write that
 *   changed nothing carries a seq already posted, and isn't (S14).
 * - Nothing here deletes a file, a pool or a slot.
 */
import type { ChannelLike } from './ports.js';
import type { LockManagerLike } from './ports.js';
import { engineError, type Engine, type EngineDb, type EngineError } from './engine.js';
import { CHANGES_CHANNEL, OWNER_LOCK, RPC_CHANNEL, TAB_LOCK_PREFIX } from './names.js';
import type { IndexSyncLike, P3Source, SyncDeps } from './index-sync.js';
import { runFlip, type FlipArgs, type FlipCapture, type FlipOutcome } from './flip.js';
import { lateRows, type LateImport } from './late.js';
import { idOf } from './pending.js';
import { RECIPE_CAPTURE_LOCK, recipeBacklog, recipeCommitRows } from './recipe-capture.js';
import { dbFileName, generationOf } from './marker.js';
import { isNewer, publishHistory, readRecords, sameHistory, type HistoryId, type Records, type RecordWriter } from './authority.js';
import { SNAPSHOT_FILE, SNAPSHOT_PREV_FILE } from './names.js';
import {
	PROTOCOL_VERSION,
	ONCE,
	READS,
	acceptsOwner,
	type Applied,
	type BagDebit,
	type BagMoves,
	type ChangeSet,
	type Drained,
	type JournalEntry,
	type OwnerHealth,
	type OwnerInfo,
	type RecoverKind,
	type Reply,
	type Request,
	type SnapshotFile,
	type RpcMessage,
	type SetBags,
	type Stage,
	type Target,
	type Write
} from './protocol.js';

/** The install's backoff: the first wait, the longest, and how long it keeps trying (SPEC §8). */
export const INSTALL_FIRST_WAIT_MS = 100;
export const INSTALL_MAX_WAIT_MS = 5_000;
export const INSTALL_BUDGET_MS = 30_000;
/** How long a tab's `rpc_applied` entry outlives its lock (SPEC §8). */
export const PRUNE_AFTER_MS = 24 * 60 * 60 * 1000;
/** How often an owner prunes. */
export const PRUNE_EVERY_MS = 6 * 60 * 60 * 1000;

/** `rpc_applied`'s name for the owner's own bag changes. No tab's, so never pruned. */
const OWN_WRITES = 'bags';

/** An index that failed for good is opened again after this. */
export const REOPEN_WAIT_MS = 1_000;

/** Errors that say the index file itself failed, which a reopen mends (W2). */
const BROKEN = new Set(['cantOpen', 'corrupt', 'poisoned', 'readOnly']);

/** Calls that answer while the index is behind: its bookkeeping, not its rows. */
const WHILE_BEHIND = new Set(['indexState', 'info', 'health', 'writeSeq', 'ftsStatus', 'indexSync']);

/** Install errors no wait will clear. */
const PERMANENT = new Set(['pool.invalidHeader', 'pool.configurationMismatch', 'pool.notSupported']);

/** From the page to its Worker. */
export type PageToWorker =
	| { t: 'config'; tab: string; build: string; stage: Stage; target: Target }
	| { t: 'acquire' }
	/** Let the lock go; `stop` also never takes it again (factory reset). */
	| { t: 'release'; n: number }
	| { t: 'stop'; n: number }
	/** Try the file again if it failed (the page came back to the front). */
	| { t: 'retry' }
	| { t: 'ping'; n: number }
	/**
	 * The flip (SPEC §11, W5), in a Worker started for it alone: take the owner
	 * lock, run it, answer `flipDone`, let go. The page holds the stage lock.
	 */
	| { t: 'flip'; n: number; args: FlipArgs; lockWaitMs?: number }
	/** A capture this tab wrote to the P3 store while the flip runs, and its `writeSeq` (M9). */
	| { t: 'flipCapture'; capture: FlipCapture }
	| Request;

/** From the Worker to its page. */
export type WorkerToPage =
	| { t: 'pong'; n: number }
	/** Whether this Worker owns the database, and as whom. */
	| { t: 'state'; owner: boolean; info: OwnerInfo | null }
	| { t: 'released'; n: number }
	/** Drain the pending journal now: the lock arrived, or a client said hello (M5). */
	| { t: 'drainNow' }
	| { t: 'flipDone'; n: number; outcome: FlipOutcome }
	/** The flip reached a step (diagnostics, and the tests' kill point). */
	| { t: 'flipStep'; n: number; step: string }
	| Reply;

export interface WorkerScope {
	postMessage(message: unknown): void;
	onmessage: ((event: { data: unknown }) => void) | null;
}

export interface OwnerDeps {
	/** An older version's recipe journal: ordinary writes wait for it. */
	recipeJournal?(): Promise<import('./recipe-capture.js').RecipeJournalItem | null>;
	/** The local capture inbox: with the journal, the one writer fence (#1040 review 2). */
	recipeInbox?(): Promise<readonly unknown[]>;
	scope: WorkerScope;
	engine: Engine;
	locks: LockManagerLike;
	channel(name: string): ChannelLike;
	now?(): number;
	/**
	 * Stage 1's index upkeep over an open index (W2): `index-sync.ts` over the
	 * P3 store. Without it the index is served as it is (W1's tests).
	 */
	indexSync?(deps: Pick<SyncDeps, 'db' | 'queue' | 'notify' | 'state' | 'broken'>): IndexSyncLike;
	/** The durable records of which file is the history (`authority.ts`). */
	records: RecordWriter;
	/** The flip's own needs (W5): the P3 store, read only. */
	flip?: {
		source(): P3Source;
		estimate?(): Promise<{ quota?: number; usage?: number } | null>;
		log?(line: string): void;
	};
}

/** The history an `authority` target names, or null for any other file. */
function historyId(t: Target): HistoryId | null {
	const generation = t.role === 'authority' ? generationOf(t.file) : null;
	return generation === null ? null : { poolGeneration: t.generation, generation };
}

/** How long a flip waits for the owner lock (a closing tab's Worker letting go) before it skips this boot. */
export const FLIP_LOCK_WAIT_MS = 10_000;

type Phase = 'idle' | 'waiting' | 'owner' | 'flipping' | 'stopped';

class Owner {
	readonly #d: OwnerDeps;
	readonly #now: () => number;
	#tab = '';
	#build = '';
	#stage: Stage = 1;
	#target: Target | null = null;
	#phase: Phase = 'idle';
	#stopping = false;
	#releasing = false;
	#abort: AbortController | null = null;
	#letGo: (() => void) | null = null;
	#held: Promise<unknown> | null = null;
	#queue: Promise<unknown> = Promise.resolve();
	#db: EngineDb | null = null;
	#health: OwnerHealth = 'unavailable';
	#reason = 'not open';
	#rpc: ChannelLike | null = null;
	#changes: ChannelLike | null = null;
	#seen = new Set<string>();
	/** The records name a newer history than this Worker's file: it never serves it. */
	#superseded = false;
	/** `acquire` came while letting go: queue again once released. */
	#again = false;
	#prune: ReturnType<typeof setInterval> | null = null;
	/** Stage 1's index upkeep, while the index is open. */
	#sync: IndexSyncLike | null = null;
	/** Whether the index can answer: always, without an upkeep. */
	#indexReady = true;
	#indexReason = 'ok';
	/** The last `write_seq` posted (S14). */
	#posted = 0;
	#lateRowsPending = false;
	#reopen: ReturnType<typeof setTimeout> | null = null;
	/** The recovery this owner made (W5c): from the lost file, into generation `n`. */
	#recovered: { from: string; generation: number } | null = null;
	/** The page's captures while the flip runs (M9). */
	#captures: FlipCapture[] = [];

	constructor(d: OwnerDeps) {
		this.#d = d;
		this.#now = d.now ?? (() => Date.now());
	}

	info(): OwnerInfo {
		const t = this.#target!;
		const behind = this.#health === 'ok' && !this.#indexReady;
		return {
			v: PROTOCOL_VERSION,
			tab: this.#tab,
			build: this.#build,
			stage: this.#stage,
			role: t.role,
			file: t.file,
			generation: t.generation,
			health: behind ? 'index_fallback' : this.#health,
			reason: behind ? this.#indexReason : this.#reason
		};
	}

	onPage(m: PageToWorker): void {
		switch (m.t) {
			case 'config':
				this.#tab = m.tab;
				this.#build = m.build;
				this.#stage = m.stage;
				this.#target = m.target;
				return;
			case 'ping':
				this.#post({ t: 'pong', n: m.n });
				return;
			case 'acquire':
				this.acquire();
				return;
			case 'release':
			case 'stop':
				void this.release(m.t === 'stop').then(() => this.#post({ t: 'released', n: m.n }));
				return;
			case 'retry':
				// Never while letting go: the open would land after the lock is gone (F3).
				// Open and in step: the boot check again, as on resume (W2).
				if (this.#phase === 'owner' && !this.#releasing && this.#health === 'ok') this.#sync?.resume();
				if (this.#phase === 'owner' && !this.#releasing && this.#health !== 'ok') {
					this.#enqueue(async () => {
						// Asked twice: an earlier one opened it (#1343).
						if (this.#health === 'ok') return;
						await this.#open();
						// Letting go meanwhile: no `ready` just before `gone`.
						if (this.#superseded) this.#stepAside();
						else if (!this.#releasing) this.#announce();
					});
				}
				return;
			case 'req':
				this.#request(m, (r) => this.#post(r));
				return;
			case 'flip':
				void this.#flip(m);
				return;
			case 'flipCapture':
				this.#captures.push(m.capture);
				return;
		}
	}

	/**
	 * The flip (W5): only in a Worker that owns nothing and waits for nothing,
	 * under the owner lock, so no other Worker has either pool open. Whatever
	 * happens, the answer is `flipDone`, and the lock goes when it's sent.
	 */
	async #flip(m: { n: number; args: FlipArgs; lockWaitMs?: number }): Promise<void> {
		const done = (outcome: FlipOutcome) => this.#post({ t: 'flipDone', n: m.n, outcome });
		const f = this.#d.flip;
		if (!f) return done({ outcome: 'skipped', reason: 'noFlip' });
		if (this.#phase !== 'idle') return done({ outcome: 'skipped', reason: `phase:${this.#phase}` });
		this.#phase = 'flipping';
		const abort = new AbortController();
		const timer = setTimeout(() => abort.abort(), m.lockWaitMs ?? FLIP_LOCK_WAIT_MS);
		let outcome: FlipOutcome = { outcome: 'skipped', reason: 'ownerLock' };
		try {
			await this.#d.locks.request(OWNER_LOCK, { mode: 'exclusive', signal: abort.signal }, async () => {
				clearTimeout(timer);
				const source = f.source();
				try {
					outcome = await runFlip(
						{
							engine: this.#d.engine,
							source,
							publish: (id) => publishHistory(this.#d.records, id, this.#now(), { log: f.log }),
							estimate: f.estimate,
							captured: () => this.#captures,
							now: this.#now,
							at: (step) => this.#post({ t: 'flipStep', n: m.n, step }),
							log: f.log
						},
						m.args
					);
				} finally {
					try {
						source.close();
					} catch {
						// Best-effort.
					}
				}
			});
		} catch {
			// Aborted while waiting: another Worker owns the database, so not this boot.
		} finally {
			clearTimeout(timer);
			this.#phase = 'idle';
		}
		done(outcome);
	}

	#post(m: WorkerToPage): void {
		this.#d.scope.postMessage(m);
	}

	/** Queue for the owner lock; when it arrives, open the file and serve. */
	acquire(): void {
		if (!this.#target || this.#phase === 'stopped' || this.#stopping) return;
		if (this.#phase !== 'idle') {
			// Asked again while letting go (pagehide, then pageshow at once):
			// queue for the lock again once this hold has ended (F3).
			if (this.#releasing) this.#again = true;
			return;
		}
		this.#phase = 'waiting';
		this.#stopping = false;
		this.#releasing = false;
		const abort = new AbortController();
		this.#abort = abort;
		this.#held = this.#d.locks
			.request(OWNER_LOCK, { mode: 'exclusive', signal: abort.signal }, () => this.#own())
			.catch(() => {
				// Aborted while queued: nothing was held.
			})
			.finally(() => {
				if (this.#abort === abort) this.#abort = null;
				this.#phase = this.#stopping ? 'stopped' : 'idle';
				if (this.#again && !this.#stopping) {
					this.#again = false;
					this.acquire();
				}
			});
	}

	/** Holds the lock: open, serve until released, then close, pause, let go. */
	async #own(): Promise<void> {
		if (this.#releasing) return;
		this.#phase = 'owner';
		const released = new Promise<void>((r) => (this.#letGo = r));
		this.#rpc = this.#d.channel(RPC_CHANNEL);
		this.#changes = this.#d.channel(CHANGES_CHANNEL);
		this.#rpc.onmessage = (e) => this.#onRpc(e.data as RpcMessage);
		await this.#enqueue(() => this.#open());
		if (this.#superseded) {
			this.#stepAside();
		} else if (!this.#releasing) {
			this.#announce();
			this.#prune = setInterval(() => void this.#enqueue(() => this.#pruneTabs()), PRUNE_EVERY_MS);
		}
		await released;
		// Finish the call that runs, refuse the rest (`notOwner`), then close.
		// Until the queue is quiet: work queued while it drained runs before
		// the file closes, never after the lock is gone (F3).
		for (let q = this.#queue; ; q = this.#queue) {
			await q;
			if (q === this.#queue) break;
		}
		if (this.#prune) clearInterval(this.#prune);
		this.#prune = null;
		if (this.#reopen) clearTimeout(this.#reopen);
		this.#reopen = null;
		this.#close();
		const gone = this.info();
		this.#rpc.onmessage = null;
		this.#rpc.postMessage({ t: 'gone', owner: gone } satisfies RpcMessage);
		this.#rpc.close();
		this.#changes.close();
		this.#rpc = this.#changes = null;
		this.#post({ t: 'state', owner: false, info: null });
	}

	/** Let the lock go, or stop waiting for it. `final`: never take it again. */
	async release(final: boolean): Promise<void> {
		if (final) this.#stopping = true;
		this.#releasing = true;
		this.#again = false;
		if (this.#phase === 'waiting') this.#abort?.abort();
		this.#letGo?.();
		this.#letGo = null;
		await this.#held;
		if (final) this.#phase = 'stopped';
	}

	/**
	 * The file is no longer the history: only this Worker's page hears why, and
	 * the lock goes to the Worker of the file that is.
	 */
	#stepAside(): void {
		this.#post({ t: 'state', owner: true, info: this.info() });
		this.#letGo?.();
	}

	#announce(): void {
		const info = this.info();
		this.#rpc?.postMessage({ t: 'ready', owner: info } satisfies RpcMessage);
		this.#post({ t: 'state', owner: true, info });
		if (this.#stage === 2 && this.#health === 'ok') this.#post({ t: 'drainNow' });
		void this.#enqueue(() => this.#pruneTabs());
	}

	#enqueue<T>(f: () => Promise<T>): Promise<T> {
		const run = this.#queue.then(f, f);
		this.#queue = run.catch(() => {});
		return run;
	}

	#fail(health: OwnerHealth, reason: string): void {
		this.#health = health;
		this.#reason = reason;
	}

	/** Install (with the backoff), check the pool's list, open. Sets the health. */
	async #open(): Promise<void> {
		const t = this.#target!;
		const { engine } = this.#d;
		const stage1 = this.#stage === 1;
		// Letting go, or no longer the owner: stop before the next step (F3).
		const gone = () => this.#releasing || this.#phase !== 'owner';
		this.#close();
		if (gone()) return;
		const id = historyId(t);
		let records: Extract<Records, { kind: 'read' }> | null = null;
		if (id) {
			// Again, now that this Worker has the lock: another may have made a
			// newer history while it waited.
			const now = await readRecords(this.#d.records);
			if (gone()) return;
			if (now.kind !== 'noFiles' && now.top && isNewer(now.top, id)) {
				this.#superseded = true;
				this.#fail('unavailable', 'notHistory');
				return;
			}
			if (now.kind !== 'read') {
				this.#fail('unavailable', 'recordsUnread');
				return;
			}
			records = now;
			// Folder 0 needs no name: a flip that couldn't record its file, and
			// every build before the names, left one without. A repaired folder
			// does: no released version makes one, so none lacks its name.
			if (id.poolGeneration > 0 && !now.published.some((p) => sameHistory(p, id))) {
				this.#fail('unavailable', 'notPublished');
				return;
			}
		}
		const start = this.#now();
		let wait = INSTALL_FIRST_WAIT_MS;
		for (;;) {
			try {
				if (gone()) return;
				const info = await engine.installPool(t.pool, t.generation);
				if (gone()) return;
				if (info.paused) await engine.resumePool(t.pool);
				break;
			} catch (e) {
				const err = engineError(e);
				const late = this.#now() - start + wait > INSTALL_BUDGET_MS;
				if (PERMANENT.has(err.code) || late || this.#releasing) {
					this.#fail(stage1 ? 'index_fallback' : 'unavailable', err.code);
					return;
				}
				await new Promise((r) => setTimeout(r, wait));
				wait = Math.min(wait * 2, INSTALL_MAX_WAIT_MS);
			}
		}
		if (gone()) return;
		let listed: string[];
		try {
			const info = engine.poolInfo(t.pool);
			// A paused pool lists no files: that is "can't see", not "absent" (N3).
			if (info.paused) {
				this.#fail(stage1 ? 'index_fallback' : 'unavailable', 'paused');
				return;
			}
			listed = info.files;
		} catch (e) {
			this.#fail(stage1 ? 'index_fallback' : 'unavailable', engineError(e).code);
			return;
		}
		if (!t.create && !listed.includes(`/${t.file}`)) {
			this.#fail(stage1 ? 'index_fallback' : 'lost', 'absent');
			return;
		}
		try {
			const db = await engine.open({
				pool: t.pool,
				file: t.file,
				role: t.role,
				create: t.create && t.role === 'index',
				generation: t.generation,
				journal: t.journal
			});
			if (gone()) {
				db.close();
				return;
			}
			// A truth file only once it says `done`: a `copying` leftover is
			// never the truth, whatever named it (SPEC §11, REVIEW-473 B2).
			if (!stage1 && t.role === 'authority') {
				let state: unknown;
				try {
					state = await db.call('migrationState');
				} catch (e) {
					db.close();
					this.#fail('unavailable', engineError(e).code);
					return;
				}
				if (gone()) {
					db.close();
					return;
				}
				if (state !== 'done') {
					db.close();
					this.#fail('lost', 'notDone');
					return;
				}
			}
			this.#db = db;
			this.#fail('ok', 'open');
			try {
				this.#posted = Number(await db.call('writeSeq')) || 0;
			} catch {
				this.#posted = 0;
			}
			if (id && records) await this.#record(id, records);
			if (gone()) return;
			if (stage1 && t.role === 'index') this.#startSync(db);
			// Stage 2: late rows before the first answer, unless a recipe
			// journal or exclusive writer fences them. Recovery RPCs must
			// still be able to reach this newly opened owner.
			this.#lateRowsPending = !stage1 && t.role === 'authority' && !!this.#d.flip;
			await this.#tryLateRows();
		} catch (e) {
			const code = engineError(e).code;
			if (stage1) this.#fail('index_fallback', code);
			else if (code === 'corrupt' || code === 'foreign' || code === 'wrongRole') this.#fail('lost', code);
			else if (code === 'tooNew' || code === 'readOnlyTooNew') this.#fail('too_new', code);
			else this.#fail('unavailable', code);
		}
	}

	/** The file that just opened is the history: records it where an older build, or a failed write, left it out. */
	async #record(id: HistoryId, known: Records): Promise<void> {
		const log = this.#d.flip?.log;
		await publishHistory(this.#d.records, id, this.#now(), { known, log }).catch((e) => {
			log?.(`${dbFileName(id.generation)} isn't recorded (${engineError(e).code}); the next open tries again`);
		});
	}

	/** Stage 1: the index's upkeep over `db` (W2). */
	#startSync(db: EngineDb): void {
		const make = this.#d.indexSync;
		if (!make) return;
		this.#indexReady = false;
		this.#indexReason = 'checking';
		const sync = make({
			db,
			queue: (f) => this.#enqueue(f),
			notify: (c) => this.#notify(c),
			state: (ready, reason) => {
				if (this.#sync !== sync) return;
				this.#indexReady = ready;
				this.#indexReason = reason;
				if (!this.#releasing && this.#phase === 'owner') this.#tell();
			},
			broken: (code) => {
				if (this.#sync !== sync) return;
				this.#broken(code);
			}
		});
		this.#sync = sync;
		sync.start();
	}

	/**
	 * An index call failed for good: close it, say so, and open it again after
	 * a wait (`create`), so an index lost under the owner is rebuilt (W2). The
	 * P3 store is the truth, so nothing is lost meanwhile.
	 */
	#broken(code: string): void {
		void this.#enqueue(async () => {
			if (this.#releasing || this.#phase !== 'owner') return;
			this.#close();
			this.#fail('index_fallback', code);
			this.#tell();
			if (this.#reopen) return;
			this.#reopen = setTimeout(() => {
				this.#reopen = null;
				if (this.#releasing || this.#phase !== 'owner') return;
				void this.#enqueue(async () => {
					await this.#open();
					if (!this.#releasing) this.#tell();
				});
			}, REOPEN_WAIT_MS);
		});
	}

	/** Tells every tab, and the page, who answers and how (no drain, no prune). */
	#tell(): void {
		const info = this.info();
		this.#rpc?.postMessage({ t: 'ready', owner: info } satisfies RpcMessage);
		this.#post({ t: 'state', owner: true, info });
	}

	#close(): void {
		this.#sync?.stop();
		this.#sync = null;
		this.#indexReady = true;
		this.#indexReason = 'ok';
		const db = this.#db;
		this.#db = null;
		this.#lateRowsPending = false;
		if (db) {
			try {
				db.close();
			} catch {
				// Closing is best-effort; the handles go with the pause or the Worker.
			}
		}
		if (this.#target) {
			try {
				this.#d.engine.pausePool(this.#target.pool);
			} catch {
				// Not installed, or already paused.
			}
		}
	}

	/** Forget tabs whose lock went more than a day ago (M11). */
	async #pruneTabs(): Promise<void> {
		await this.#tryLateRows();
		const db = this.#db;
		if (!db || !this.#d.locks.query || this.#seen.size === 0) return;
		try {
			const q = await this.#d.locks.query();
			const held = new Set((q.held ?? []).map((l) => l.name ?? ''));
			const gone = [...this.#seen].filter((tab) => !held.has(TAB_LOCK_PREFIX + tab));
			if (gone.length === 0) return;
			await db.call('pruneTabs', { gone, beforeMs: this.#now() - PRUNE_AFTER_MS });
		} catch {
			// Pruning is housekeeping: the next round tries again.
		}
	}

	#onRpc(m: RpcMessage): void {
		if (this.#phase !== 'owner') return;
		if (m.t === 'hello') {
			if (m.v === PROTOCOL_VERSION) this.#seen.add(m.tab);
			this.#rpc?.postMessage({ t: 'ready', owner: this.info() } satisfies RpcMessage);
			// A client that says hello may have journaled shots while it couldn't reach us.
			if (this.#stage === 2 && this.#health === 'ok') this.#post({ t: 'drainNow' });
			return;
		}
		// Its own page's requests come by postMessage, but one sent here while
		// the page didn't know yet is answered here too.
		if (m.t === 'req') this.#request(m, (r) => this.#rpc?.postMessage(r));
	}

	#request(req: Request, reply: (r: Reply) => void): void {
		const answer = (ok: boolean, valueOrError: unknown) =>
			reply(
				ok
					? { t: 'reply', to: req.tab, id: req.id, owner: this.info(), ok: true, value: valueOrError }
					: {
							t: 'reply',
							to: req.tab,
							id: req.id,
							owner: this.info(),
							ok: false,
							error: valueOrError as EngineError
						}
			);
		if (this.#phase !== 'owner' || this.#releasing || !this.#target) {
			// The page routes it to the owner over the channel instead.
			if (this.#target) answer(false, { code: 'notOwner', message: 'this Worker does not own the database' });
			return;
		}
		void this.#enqueue(async () => {
			if (this.#releasing) {
				answer(false, { code: 'notOwner', message: 'the owner is letting go' });
				return;
			}
			try {
				answer(true, await this.#serveWithWriterGate(req));
			} catch (e) {
				const err = engineError(e);
				answer(false, err);
				// Stage 1: the index file failed under its connection (gone,
				// corrupt): reopen it, so it's rebuilt (W2).
				if (this.#sync && BROKEN.has(err.code)) this.#broken(err.code);
			}
		});
	}

	/** Ordinary mutations share the recipe writer gate. Never queue for its
	 * lock on the owner queue: the exclusive holder still needs our exact
	 * recipe RPCs to finish. A refused ordinary write has not consumed its
	 * sequence and follows its existing retry path. */
	async #withOrdinaryWriter(work: () => Promise<unknown>): Promise<unknown> {
		return this.#d.locks.request(RECIPE_CAPTURE_LOCK, { mode: 'shared', ifAvailable: true }, async (lock) => {
			if (!lock || await recipeBacklog(async () => (await this.#d.recipeJournal?.()) ?? null, async () => (await this.#d.recipeInbox?.()) ?? [])) {
				throw { code: 'recipeBusy', message: 'Local recipe capture must be acknowledged before history writes' };
			}
			return work();
		});
	}

	/** Deferred startup import runs only under admitted shared mutation. */
	async #runLateRows(): Promise<void> {
		const db = this.#db;
		const flip = this.#d.flip;
		if (!this.#lateRowsPending || !db || !flip || this.#releasing) return;
		this.#lateRowsPending = false;
		const source = flip.source();
		try {
			await lateRows({ db, source, notify: (c) => this.#notify(c), log: flip.log });
		} catch (e) {
			// The P3 store couldn't be read: the rows wait for the next open.
			flip.log?.(`late rows: ${engineError(e).code} ${engineError(e).message}`);
		} finally {
			try { source.close(); } catch { /* Best-effort. */ }
		}
	}

	async #tryLateRows(): Promise<void> {
		if (!this.#lateRowsPending) return;
		try { await this.#withOrdinaryWriter(() => this.#runLateRows()); }
		catch { /* Pending journal, unreadable journal, or exclusive holder: defer. */ }
	}

	async #serveWithWriterGate(req: Request): Promise<unknown> {
		const ordinaryMutation = req.op === 'write' || req.op === 'drain' || req.op === 'importLate' ||
			req.op === 'recover' || req.op === 'snapshot' ||
			(req.op === 'once' && (req.name === 'releaseHolds' || req.name === 'deleteHeld'));
		if (this.#stage !== 2) return this.#serve(req);
		if (!ordinaryMutation) {
			if (req.op === 'read') await this.#tryLateRows();
			return this.#serve(req);
		}
		return this.#withOrdinaryWriter(async () => {
			await this.#runLateRows();
			return this.#serve(req);
		});
	}

	async #serve(req: Request): Promise<unknown> {
		if (req.v !== PROTOCOL_VERSION) {
			throw { code: 'protocol', message: `protocol ${req.v}, owner speaks ${PROTOCOL_VERSION}` };
		}
		this.#seen.add(req.tab);
		// The `lost` banner's choices work on the pool, not on the file that went (S9).
		if (req.op === 'recover' || req.op === 'snapshotInfo') {
			if (req.stage !== 2 || this.#stage !== 2) throw { code: 'otherStage', message: 'recovery files are stage 2’s' };
			return req.op === 'recover' ? this.#recover(req) : this.#snapshotInfo();
		}
		const db = this.#db;
		if (!db || this.#health !== 'ok') throw { code: this.#health, message: this.#reason };
		switch (req.op) {
			case 'snapshot':
				if (req.stage !== 2 || this.#stage !== 2) throw { code: 'otherStage', message: 'the rows snapshot is stage 2’s' };
				this.#sameFile(req);
				return this.#snapshot(db);
			case 'read':
				if (!(READS as readonly string[]).includes(req.name)) {
					throw { code: 'refused', message: `${req.name} isn't a read` };
				}
				// The upkeep's own state, not the file's.
				if (req.name === 'indexSync') return this.#sync?.stats ?? null;
				// Behind the P3 store: its rows would be stale, so the tab lists from memory (W2).
				if (!this.#indexReady && !WHILE_BEHIND.has(req.name)) {
					throw { code: 'index_fallback', message: this.#indexReason };
				}
				return db.call(req.name, req.arg);
			case 'live': {
				if (req.stage !== 1 || this.#stage !== 1) {
					throw { code: 'otherStage', message: 'the live libraries go through `apply` on stage 2' };
				}
				this.#notify((await db.call('setLive', req.live)) as ChangeSet);
				return null;
			}
			case 'write': {
				// M1: a client of another stage never writes through this owner.
				if (req.stage !== this.#stage) {
					throw { code: 'otherStage', message: `a stage-${req.stage} client, a stage-${this.#stage} owner` };
				}
				// Nor one that means another file (another generation, after a recovery).
				this.#sameFile(req);
				const applied = (await db.call('apply', {
					tab: req.tab,
					seq: req.wseq,
					atMs: req.atMs,
					write: req.write
				})) as Applied;
				if (applied.outcome === 'done') this.#notify(applied.written.change);
				return applied;
			}
			case 'once':
				// The walk and its holds are stage 2's, on the truth file (#310 R1w): never the index's.
				if (!(ONCE as readonly string[]).includes(req.name)) {
					throw { code: 'refused', message: `${req.name} isn't a once-only call` };
				}
				if (req.stage !== 2 || this.#stage !== 2) {
					throw { code: 'otherStage', message: 'the export walk is stage 2’s' };
				}
				this.#sameFile(req);
				if (req.name === 'recipeUnownedRow') return this.#unownedRow(db, (req.arg as { rowJson: string }).rowJson);
				if (req.name === 'recipeUnownedDebit') {
					await this.#requireRecipeWriter();
					return this.#ownWrite(db, { kind: 'addDebit', ...(req.arg as BagDebit) });
				}
				if (req.name === 'recipeEntryTake') return this.#takeEntry(db, req.arg as import('./recipe-capture.js').CaptureCommit);
				if (req.name === 'setBags') return this.#ownWrite(db, { kind: 'setBags', set: req.arg as SetBags });
				if (req.name === 'reconcileBags') {
					const bags = await db.call('reconcileBags', req.arg);
					// Shots that waited for this can be written now.
					this.#post({ t: 'drainNow' });
					return bags;
				}
				if (req.name === 'recipeEntryWrite') return this.#recipeEntry(db, req.arg as import('./recipe-capture.js').CaptureCommit);
				if (req.name === 'recipeCaptureAuthority' || req.name === 'recipeEntryEffects' || req.name === 'recipeEntryAckGround') await this.#requireRecipeWriter();
				return db.call(req.name, req.arg);
			case 'drain':
				if (req.stage !== 2 || this.#stage !== 2) {
					throw { code: 'otherStage', message: 'the pending journal is stage 2’s' };
				}
				this.#sameFile(req);
				return this.#drain(db, req.entries);
			case 'importLate': {
				if (req.stage !== 2 || this.#stage !== 2) {
					throw { code: 'otherStage', message: 'late rows are stage 2’s' };
				}
				this.#sameFile(req);
				const out = (await db.call('importLate', { rows: req.rows })) as LateImport;
				this.#notify(out.change);
				return { imported: out.imported, known: out.known, duplicates: out.duplicates };
			}
		}
	}

	/** The exact path runs under the page's exclusive lock, rather than taking
	 * a shared lock of its own and deadlocking the owner queue. */
	async #requireRecipeWriter(): Promise<void> {
		const held = (await this.#d.locks.query?.())?.held;
		if (!held?.some((lock) => lock.name === RECIPE_CAPTURE_LOCK && lock.mode === 'exclusive')) {
			throw { code: 'refused', message: 'No exclusive local recipe writer' };
		}
	}

	/** One numbered recipe entry (X66), under the writer's lock. Every tab
	 * hears of its rows: the store's answer is a verdict, not a change set. */
	async #recipeEntry(db: EngineDb, commit: import('./recipe-capture.js').CaptureCommit): Promise<unknown> {
		await this.#requireRecipeWriter();
		const out = await db.call('recipeEntryWrite', commit);
		await this.#entryWritten(db, recipeCommitRows(commit));
		return out;
	}

	/** {@link #recipeEntry} where this file holds the bags (X70): the entry takes in its own transaction. */
	async #takeEntry(db: EngineDb, commit: import('./recipe-capture.js').CaptureCommit): Promise<unknown> {
		await this.#requireRecipeWriter();
		const out = (await db.call('recipeEntryTake', commit)) as import('./recipe-capture.js').EntryTaken;
		if (out.state === 'done') await this.#entryWritten(db, recipeCommitRows(commit));
		return out;
	}

	async #entryWritten(db: EngineDb, upserted: string[]): Promise<void> {
		const kinds = upserted.length ? { set: true, order: 0xff, facet: true, stats: true, text: true, display: true } : {};
		this.#notify({ seq: Number(await db.call('writeSeq')) || 0, upserted, deleted: [], kinds });
	}

	/** A bag change that belongs to no tab's queue: a set, or an unowned shot's
	 * debit. It goes through `apply` under a number of the owner's own. */
	async #ownWrite(db: EngineDb, write: { kind: 'setBags'; set: SetBags } | ({ kind: 'addDebit' } & BagDebit)): Promise<BagMoves> {
		const seq = Number(await db.call('appliedSeq', OWN_WRITES)) + 1;
		const applied = (await db.call('apply', { tab: OWN_WRITES, seq, atMs: this.#now(), write })) as Applied;
		if (applied.outcome !== 'done') throw { code: 'refused', message: applied.outcome === 'refused' ? applied.reason : applied.outcome };
		this.#notify(applied.written.change);
		return applied.written.bags!;
	}

	/**
	 * A shot's exact plain row, under the writer's lock: written once, by its
	 * id, so a resend after a lost reply or a kill changes nothing. Ordinary
	 * writes stay fenced while its entry waits; this is its delivery. It takes
	 * from its bag if it says so (X70); the answer is what moved.
	 */
	async #unownedRow(db: EngineDb, rowJson: string): Promise<BagMoves> {
		await this.#requireRecipeWriter();
		const row = JSON.parse(rowJson) as { id?: unknown; run?: unknown };
		if (typeof row.id !== 'string' || !row.id) throw { code: 'refused', message: 'No unowned row to deliver' };
		if (row.run != null) throw { code: 'refused', message: 'Ordinary row has recipe ownership' };
		if (((await db.call('get', [row.id])) as unknown[]).length) return { bags: [], emptied: [], debits: [] };
		const written = (await db.call('upsert', [{ rowJson }])) as { change: ChangeSet; bags: BagMoves };
		this.#notify(written.change);
		return written.bags;
	}

	/** The `crema-db` files, by name, from a pool that's installed and not paused. */
	#dbFiles(): string[] {
		const info = this.#d.engine.poolInfo('db');
		if (info.paused) throw { code: 'unavailable', message: 'the pool is paused' };
		return info.files.map((f) => f.replace(/^\//, ''));
	}

	/**
	 * The daily rows snapshot (SPEC §11): the online backup copy of the open
	 * truth file into `history-snapshot.db`, the one before it kept as
	 * `history-snapshot-prev.db`. Skipped when `write_seq` and the generation
	 * haven't moved since the last one. The core's copy refuses an older truth
	 * over a newer one (the `(generation, write_seq)` guard).
	 */
	async #snapshot(db: EngineDb): Promise<{ copied: boolean }> {
		const { engine } = this.#d;
		const t = this.#target!;
		const place = (file: string) => engine.placeOf?.('db', file) ?? { place: 'db', file };
		const files = this.#dbFiles();
		const info = (await db.call('info')) as { generation?: number };
		const seq = Number(await db.call('writeSeq')) || 0;
		if (files.includes(SNAPSHOT_FILE)) {
			const snap = await engine.open({ pool: 'db', file: SNAPSHOT_FILE, role: 'authority', create: false, generation: t.generation, journal: t.journal });
			try {
				const snapInfo = (await snap.call('info')) as { generation?: number };
				const snapSeq = Number(await snap.call('writeSeq')) || 0;
				const gen = info.generation ?? 0;
				const snapGen = snapInfo.generation ?? 0;
				if (snapSeq === seq && snapGen === gen) return { copied: false };
				// The previous copy keeps the newest copy of an older generation (a
				// file that went `lost`, kept for a later attempt, REVIEW-476 N4):
				// the snapshot moves into it when it is that copy, or when both are
				// this generation's; a previous copy of an older generation stays.
				let prevGen: number | null = null;
				if (files.includes(SNAPSHOT_PREV_FILE)) {
					const prev = await engine.open({ pool: 'db', file: SNAPSHOT_PREV_FILE, role: 'authority', create: false, generation: t.generation, journal: t.journal });
					try {
						prevGen = ((await prev.call('info')) as { generation?: number }).generation ?? 0;
					} catch {
						prevGen = null;
					} finally {
						prev.close();
					}
				}
				if (snapGen < gen || prevGen === null || prevGen >= gen) {
					await snap.call('copyTo', { ...place(SNAPSHOT_PREV_FILE), journal: t.journal });
				}
			} finally {
				snap.close();
			}
		}
		await db.call('copyTo', { ...place(SNAPSHOT_FILE), journal: t.journal });
		return { copied: true };
	}

	async #snapshotInfo(): Promise<SnapshotFile[]> {
		const t = this.#target!;
		const out: SnapshotFile[] = [];
		const files = this.#dbFiles();
		for (const name of [SNAPSHOT_FILE, SNAPSHOT_PREV_FILE]) {
			if (!files.includes(name)) continue;
			try {
				const snap = await this.#d.engine.open({ pool: 'db', file: name, role: 'authority', create: false, generation: t.generation, journal: t.journal });
				try {
					out.push({ name, rows: Number(await snap.call('count', { sort: { key: 'date', dir: 'desc' } })) || 0, at: 0 });
				} finally {
					snap.close();
				}
			} catch {
				// A snapshot that doesn't open isn't offered.
			}
		}
		return out;
	}

	/**
	 * The `lost` banner's choice (SPEC §11 "Store lost or unreadable", S9),
	 * into a new `history-<n>.db`, one past the lost file and every one the pool
	 * lists, so no file there is written over and the damaged one stays for a
	 * later attempt. Its `migration_source` is every id the P3 store holds now
	 * and its late-row baseline the P3 store's `writeSeq` and row count now, so
	 * step 8 imports only what an older build writes after the choice, and
	 * "start empty" stays empty. Opened and checked, it is published
	 * (`authority.ts`), and only then is it the history: one that can't be
	 * published fails the recovery. Nothing here deletes a file.
	 */
	async #recover(req: Request & { op: 'recover' }): Promise<{ generation: number }> {
		const { kind, from } = req;
		const f = this.#d.flip;
		const { engine } = this.#d;
		const t = this.#target!;
		if (!f || !engine.createRecovery) throw { code: 'refused', message: 'this build makes no recovery files' };
		// Once only, across tabs (REVIEW-476 B1): a recovery already made for
		// the file this tab saw lost is the answer, never a second file.
		const asked = generationOf(req.expect?.file ?? '') ?? -1;
		if (this.#recovered && this.#recovered.from === req.expect?.file) return { generation: this.#recovered.generation };
		const files = this.#dbFiles();
		const records = await readRecords(this.#d.records);
		if (records.kind !== 'read') throw { code: 'recordsUnread', message: `can't tell which file is the history (${records.error})` };
		const { top } = records;
		const past = top && isNewer(top, { poolGeneration: req.expect?.generation ?? 0, generation: asked }) ? top : null;
		if (past && past.poolGeneration === t.generation && files.includes(dbFileName(past.generation))) return { generation: past.generation };
		// Only for the lost file the tab saw, on the owner that has it.
		if (this.#health !== 'lost' || !req.expect || !acceptsOwner(req.stage, req.expect, this.info())) {
			throw { code: 'refused', message: `no lost ${req.expect?.file ?? 'file'} here to recover (${this.#health} ${t.file})` };
		}
		if (past) throw { code: 'refused', message: `the records name ${dbFileName(past.generation)} in folder ${past.poolGeneration}, past ${t.file}` };
		// Past the lost file too, which the pool may not list: the higher number is the history.
		const n = Math.max(generationOf(t.file) ?? 0, ...files.map((x) => generationOf(x) ?? 0)) + 1;
		const file = dbFileName(n);
		const source = f.source();
		let recovery: { migrationSource: string[]; lateBaseline: string };
		try {
			const view = await source.view();
			// The P3 store's ids, and those of P3's own journal the page sends, so an
			// entry there never brings back a shot the empty file left out (N1).
			const ids = new Set([...(await source.ids()), ...(req.known ?? [])]);
			recovery = { migrationSource: [...ids], lateBaseline: JSON.stringify({ writeSeq: view.writeSeq, rows: view.rows }) };
			if (kind === 'snapshot') {
				const name = from ?? SNAPSHOT_FILE;
				if (name !== SNAPSHOT_FILE && name !== SNAPSHOT_PREV_FILE) throw { code: 'refused', message: `${name} isn't a rows snapshot` };
				if (!files.includes(name)) throw { code: 'refused', message: `there is no ${name}` };
				const snap = await engine.open({ pool: 'db', file: name, role: 'authority', create: false, generation: t.generation, journal: t.journal });
				try {
					await snap.call('copyTo', { ...(engine.placeOf?.('db', file) ?? { place: 'db', file }), journal: t.journal });
				} finally {
					snap.close();
				}
				const db = await engine.open({ pool: 'db', file, role: 'authority', create: false, generation: t.generation, journal: t.journal });
				try {
					await db.call('setRecovery', { generation: n, recovery });
				} finally {
					db.close();
				}
			} else {
				const db = await engine.createRecovery({ file, generation: n, journal: t.journal, recovery });
				try {
					if (kind === 'oldCopy') {
						// The old copy's rows; their details are where P3 left them.
						let after: string | null = null;
						for (;;) {
							const rows = await source.rowsAfter(after, 200);
							if (rows.length === 0) break;
							await db.call('upsert', rows.map((r) => ({ rowJson: r.rowJson })));
							after = rows[rows.length - 1].id;
							if (rows.length < 200) break;
						}
					}
				} finally {
					db.close();
				}
			}
		} finally {
			try {
				source.close();
			} catch {
				// Best-effort.
			}
		}
		const made = await engine.open({ pool: 'db', file, role: 'authority', create: false, generation: t.generation, journal: t.journal });
		try {
			if ((await made.call('migrationState')) !== 'done') throw { code: 'notDone', message: `${file} isn't finished` };
		} finally {
			made.close();
		}
		await publishHistory(this.#d.records, { poolGeneration: t.generation, generation: n }, this.#now(), { log: f.log });
		this.#recovered = { from: t.file, generation: n };
		// This owner serves the new file now, so no Worker queued behind it opens
		// the lost one again; tabs follow the records to it (B1).
		this.#target = { ...t, file };
		await this.#open();
		if (!this.#releasing) this.#tell();
		return { generation: n };
	}

	#sameFile(req: Request): void {
		if (!req.expect || !acceptsOwner(req.stage, req.expect, this.info())) {
			throw { code: 'otherFile', message: `this owner has ${this.#target!.file} generation ${this.#target!.generation} open` };
		}
	}

	/**
	 * The pending journal's drain (M5, REVIEW-456 F2), each entry in one queued
	 * call, so no other write runs between its checks and its insert:
	 * - **An id already there** is left as it is (it may have been edited since),
	 *   but for a later edition of it (below).
	 * - **An entry with its write's `{tab, wseq}`** is applied *as that write*,
	 *   through `apply`. If the write already landed, that's `alreadyApplied`
	 *   and nothing is written, even when the shot has since been deleted, or
	 *   is held by an export (which `get` hides): the user's delete stands. If it
	 *   hadn't, the shot goes in now, under its seq, so the tab's own resend
	 *   lands as `alreadyApplied` and can't undo a later edit.
	 * - **A gap** (an earlier write of that tab hasn't landed) waits while the
	 *   tab lives, since its outbox will close it. A tab that's gone never will,
	 *   so its entry falls back to the next rule.
	 * - **An entry with no write** is inserted only if its id is absent, under
	 *   a seq of its own (`journal:<id>`, 1), so a second drain of the same
	 *   entry, after a crash between the insert and the key's removal, is
	 *   `alreadyApplied` and can't bring a deleted shot back.
	 * - **A later edition** (`rev`, #1343), edited while it waited, goes over the
	 *   row of an earlier one, once, under a seq of its own; its bag then takes
	 *   only the difference.
	 * - **A deletion** (`gone`, #1343) deletes the row, whichever edition landed.
	 * - **An entry that takes from a bag** (X70) waits while the library and
	 *   this file haven't agreed on the bags; the others go on.
	 */
	async #drain(db: EngineDb, entries: JournalEntry[]): Promise<Drained> {
		const out: Drained = { inserted: [], present: [], applied: [], waiting: [], refused: [] };
		let alive: Set<string> | null = null;
		const tabAlive = async (tab: string): Promise<boolean> => {
			if (!alive) {
				try {
					const q = await this.#d.locks.query?.();
					alive = new Set((q?.held ?? []).map((l) => l.name ?? ''));
				} catch {
					alive = null;
					return true;
				}
			}
			return alive.has(TAB_LOCK_PREFIX + tab);
		};
		const put = async (id: string, tab: string, seq: number, write: Write): Promise<Applied['outcome'] | 'notReady'> => {
			let a: Applied;
			try {
				a = (await db.call('apply', { tab, seq, atMs: this.#now(), write })) as Applied;
			} catch (e) {
				if (engineError(e).code !== 'bagsNotReady') throw e;
				out.waiting.push(id);
				out.bagsNotReady = true;
				return 'notReady';
			}
			if (a.outcome === 'done') {
				this.#notify(a.written.change);
				out.inserted.push(id);
			} else if (a.outcome === 'alreadyApplied') out.applied.push(id);
			else if (a.outcome === 'refused') out.refused.push(id);
			return a.outcome;
		};
		for (const e of entries) {
			let id: string;
			try {
				id = idOf(e);
			} catch {
				continue;
			}
			if (e.gone) {
				// The coffee first: once the shot is deleted, the store takes none for it.
				if (e.debit) {
					this.#seen.add(`debit:${id}`);
					if ((await put(id, `debit:${id}`, 1, { kind: 'addDebit', ...e.debit })) === 'notReady') continue;
				}
				const own = `gone:${id}:${e.gone.at}`;
				this.#seen.add(own);
				await put(id, own, 1, { kind: 'delete', ids: [id] });
				continue;
			}
			const write: Write = e.debit ? { kind: 'addDebit', ...e.debit } : { kind: 'upsert', rows: [{ rowJson: e.row! }] };
			// A shot with a row has paid: the store knows, for a debit too.
			const have = (await db.call('get', [id])) as unknown[];
			const edited = e.row !== undefined && (e.rev ?? 1) > 1;
			if (have.length > 0 && !edited) {
				out.present.push(id);
				continue;
			}
			if (e.tab && e.wseq) {
				this.#seen.add(e.tab);
				const outcome = await put(id, e.tab, e.wseq, write);
				if (outcome !== 'gap') continue;
				if (await tabAlive(e.tab)) {
					out.waiting.push(id);
					continue;
				}
			}
			const own = `${e.debit ? 'debit' : 'journal'}:${id}${edited ? `:${e.rev}` : ''}`;
			this.#seen.add(own);
			if ((await put(id, own, 1, write)) === 'gap') out.waiting.push(id);
		}
		return out;
	}

	/** Posts `change` once: a write that changed nothing carries a seq already posted (S14). */
	#notify(change: ChangeSet): void {
		if (!change || typeof change.seq !== 'number' || change.seq <= this.#posted) return;
		this.#posted = change.seq;
		this.#changes?.postMessage({ t: 'change', owner: this.info(), change });
	}
}

/** Runs the Worker's side: wire it with `serveWorker({ scope: self, engine: wasmEngine(), … })`. */
export function serveWorker(deps: OwnerDeps): void {
	const owner = new Owner(deps);
	deps.scope.onmessage = (e) => owner.onPage(e.data as PageToWorker);
}
