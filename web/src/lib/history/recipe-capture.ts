import { RecipeShotHandoff, recipeEntrySessionCaptureJson, recipeEntryUnownedJson, shotEffectsJson, type CremaBridge } from '#lib/wasm/de1_wasm.js';
import { RunActionKind, ShotDisposition } from '#lib/core/crema-core.js';
import type { CoreOutput, DeviceRole, RecipeFacts, RecipeRunView, RunAction, RunNow, ShotCaptureContext, ShotEffects } from '#lib/core/crema-core.js';
import type { BeanLibraryStore } from '#lib/bean/store.svelte.js';
import type { HistoryDbClient } from '#lib/history-db/client.js';
import type { Applied } from '#lib/history-db/protocol.js';
import {
	recipeBacklog, recipeInbox, recipeJournal, recipeRefused, journalSourceId, RECIPE_CAPTURE_LOCK, UNOWNED_JOURNAL_TAB, enterLocalRecipeWriter, isUnownedItem, runCommittedLibraryEffect, requireLocalRecipeWriterAdmission, withOrdinaryRecipeWriter,
	type RecipeInbox, type RecipeInboxEntry, type RecipeRefused,
	type CaptureAuthority, type CaptureCheckpoint, type CaptureCommit, type CaptureGroupEvidence, type CaptureItem, type CaptureMarker, type CaptureRevision, type Delivery,
	type LibraryEffects, type LocalFacts, type BagUpdate, type PlainPart, type RecipeJournalItem, type UnownedDelivery, type UnownedItem
} from '#lib/history-db/recipe-capture.js';

type At = RunNow;
// Nested captures can arrive via serde's Value map (sorted object keys),
// whereas the checkpoint RPC serializes a struct. Compare identity fields.
function sameRevision(a: CaptureRevision | null, b: CaptureRevision | null): boolean {
	return a === null || b === null ? a === b : a.lineage === b.lineage && a.revision === b.revision &&
		a.authority.generation === b.authority.generation && a.authority.epoch === b.authority.epoch;
}
export type RecipeCore = Pick<CremaBridge, 'recipe_attributed_active' | 'recipe_pending_kind' | 'recipe_pending_capture' | 'recipe_run_view_json' |
	'recipe_arm_local_outcome_json' | 'recipe_checkpoint_local_json' | 'recipe_resume_local_json' | 'recipe_head_entry_json' | 'recipe_ack_entry_json' |
	'recipe_head_companion_json' | 'recipe_ack_pair_json' | 'recipe_pending_head_id' | 'recipe_hand_input_outcome_json' | 'recipe_action_outcome_json' | 'recipe_start_machine_outcome_json' | 'recipe_detach_local_outcome_json' | 'recipe_keep_discard_json' |
	'recipe_set_local_capture'>;
/** The core's refusal of a terminal transition that needs group evidence
 * (`GROUP_EVIDENCE_REQUIRED` in recipe_session.rs). */
const GROUP_EVIDENCE_REQUIRED = 'Exact durable linked group evidence is required';
export type RecipeHandInput = { kind: 'action'; action: RunAction } | { kind: 'reading'; role: DeviceRole; weightG: number; flowGS?: number } | { kind: 'tick' };
export interface RecipeHandResult { capture: CaptureCommit | null; output: CoreOutput; events: unknown[] };
/** The core's typed, expected refusal of an action (`RecipeActionError::Refused`): it changed nothing, so it is only a message. */
export interface RecipeRefusal { refused: string }
/** The history store refused this capture: a definite answer, in which it
 * changed nothing, unlike a lost reply. `reason` is the store's own. */
export class RecipeCaptureRefused extends Error {
	constructor(readonly reason: string) { super(`Recipe capture refused: ${reason}`); }
}
/** An input whose capture couldn't be saved, or whose save is uncertain. The
 * core had already answered: its `output` still has to reach the app. */
export class RecipeInputUnsaved extends Error {
	constructor(cause: unknown, readonly output: unknown) {
		super(cause instanceof Error ? cause.message : String(cause), { cause });
	}
}

/** A completion's facts from its own shot, for an entry stored without them. */
function contentOf(shot: Record<string, unknown>, kept: boolean): RecipeCompletionContent {
	const duration = (shot.record as { duration?: number } | undefined)?.duration ?? 0;
	return { duration, disposition: kept ? 'Record' : 'DiscardAborted' };
}

/** An inbox entry's shot as a plain row: without its recipe. */
function plainShot(core: string): Record<string, unknown> {
	if ((JSON.parse(core) as { kind: string }).kind === 'unowned') return JSON.parse(recipeEntryUnownedJson(core)) as Record<string, unknown>;
	const handle = RecipeShotHandoff.from_entry_json(core);
	try {
		const { shot } = JSON.parse(handle.snapshot_json()) as { shot: Record<string, unknown> };
		delete shot.run;
		delete shot.recipeName;
		return shot;
	} finally { handle.free(); }
}

export class DiscardUndo {
	constructor(public handle: RecipeShotHandoff | null, readonly proof: CaptureMarker) {}
	free(): void { this.handle?.free(); this.handle = null; }
}
/** What the completion event said, kept with an unowned shot's delivery. */
export type RecipeCompletionContent = { duration: number; final_weight?: number | null; disposition?: 'Record' | 'DiscardAborted' | 'SkipCleaning' };
/** A physical completion as the core announced it: its context and the native
 * identity of the handoff it belongs to (`ShotCompleted.recipe_capture`).
 * `fallbackDoseG` is the dose at its completion (the drain's when absent);
 * the inbox keeps both with its entry. */
export type RecipeCompletion = { ctx: ShotCaptureContext; capture: number | null; content?: RecipeCompletionContent; fallbackDoseG?: number | null };
/** A delivered head. `completion` is its native identity (none for a rowless
 * head); an unowned shot has no recipe capture, only its own delivery. */
export type KeptCapture = {
	completion: number | null;
	/** The event facts frozen with its completion (none for a session entry). */
	content: RecipeCompletionContent | null;
	capture: CaptureCommit | null;
	unowned: UnownedDelivery | null;
	physical: Record<string, unknown> | null;
	undo: DiscardUndo | null;
	emptied: string[];
};
/** `refused`: the store refused it (#1187). The old checkpoint stands; its
 * shot, if any, was saved as a plain one and the capture set aside. */
type Acknowledged = { marker: CaptureMarker | null; updates: BagUpdate[]; refused?: RecipeCaptureRefused };

type Journal = typeof recipeJournal;
type Library = Pick<BeanLibraryStore, 'recipeCaptureFacts' | 'saveRecipeCaptureEffects' | 'unownedDebitPlan' | 'takesUnownedDebit' | 'applyUnownedDebit'>;
/** A taken head, kept with everything its delivery and presentation need
 * until both are done: a failed journal save or delivery leaves it here,
 * and the next drain delivers that same envelope before any later head. */
type Retained = {
	/** The inbox entry it was cut from. */
	source: string;
	completion: number | null;
	content: RecipeCompletionContent | null;
	capture: CaptureCommit | null;
	unowned: UnownedDelivery | null;
	handle: RecipeShotHandoff | null;
	physical: Record<string, unknown> | null;
};
type History = Pick<HistoryDbClient, 'once' | 'capture'>;

type PreparedInput<T> = { capture: CaptureCommit | null; output: T | Promise<T> };

export interface RecipeCaptureLease {
	libraryEffect(effect: () => void): void;
	/** A live core input (BLE, tick, scale lifecycle). It needs no delivery:
	 * its completions queue in the core until a drain takes them in. */
	feed<T>(perform: () => T | Promise<T>): Promise<T>;
	exclusiveLibraryEffect(effect: () => void): Promise<void>;
	stageOrdinary(rowJson: string): void;
	recover(): Promise<CaptureMarker | null>;
	retry(): Promise<void>;
	resume(at: At, fallbackDoseG: number | null): Promise<void>;
	/** Boot recovery on any page: deliver the journal and the inbox a
	 * killed recipe page left, with no core input and no run restored. */
	deliverBacklog(): Promise<number>;
	input<T>(fallbackDoseG: number | null, perform: (facts: LocalFacts) => PreparedInput<T> | Promise<PreparedInput<T>>): Promise<T>;
	drain(completion: RecipeCompletion | readonly RecipeCompletion[] | null, fallbackDoseG: number | null, committed: (capture: KeptCapture) => void | Promise<void>): Promise<void>;
	keepDiscard(undo: DiscardUndo, at: At, fallbackDoseG: number | null): Promise<{ capture: CaptureCommit | null; ordinaryRowJson: string | null; output: unknown }>;
}

/** A lease that was never granted (#1063 review 2): another writer held the
 * lock past [RecipeCaptureCoordinator.leaseWaitMs], for example the daily
 * history snapshot's copy. Its work never ran and nothing changed, so it is
 * not a failure: live input waits in order and asks again. */
export class RecipeLeaseUnavailable extends Error {
	constructor() { super('Another local writer is active'); }
}

/**
 * Local-only ordered recipe persistence. Not activated by the legacy shot path.
 * All competing input, ordinary history writes and library writers must share
 * the exclusive writer lease before activation. Never use the generic write
 * outbox or its row-only fallback for these captures.
 */
/** A Start while the core still holds a completion (the core's own words for hand input). */
export const STILL_SAVING = 'Still saving what just finished · Try again in a moment';

export class RecipeCaptureCoordinator {
	#staged: { item: RecipeJournalItem; durable: boolean } | null = null;
	#heldShot: RecipeShotHandoff | null = null;
	#retained: Retained | null = null;
	/** Each completion's context, kept for its own native identity alone. */
	#contexts = new Map<number, RecipeCompletion>();
	/** An uncertain core mutation: reload. */
	#halted = false;
	/** A failed delivery: intake goes on, delivery waits for retry or reload. */
	#blocked = false;
	#known: CaptureRevision | null = null;
	#ordinaryPending: string | null = null;
	#ordinaryFlight: Promise<unknown> | null = null;
	#postCommitEffect = false;
	/** The recipe boot's ordinary admission while no lease is held (1c):
	 * null until [holdWhileIdle]; `release` while held. */
	#idle: { release: (() => void) | null } | null = null;
	/** Leases of this coordinator asked for and not yet over. */
	#leases = 0;
	/** The idle hold met another writer: asked again after [idleRetryMs]. */
	#idleRetry: ReturnType<typeof setTimeout> | null = null;
	/** The exclusive fence while a capture is held only in memory (#1063
	 * review 4): `stop` lets it go, `gone` settles once it is let go. */
	#fence: { stop: () => void; gone: Promise<unknown> } | null = null;

	/** How long a lease waits for this origin's other writers to finish (1c):
	 * a bounded wait, so this page's own idle hold and a short ordinary
	 * history write are waited out, a writer that never ends is not. */
	static leaseWaitMs = 2_000;
	/** How soon an idle hold that met another writer asks again. */
	static idleRetryMs = 250;

	constructor(
		private readonly core: RecipeCore,
		private readonly history: History,
		private readonly library: Library,
		private readonly journal: Journal = recipeJournal,
		private readonly inbox: RecipeInbox = recipeInbox,
		private readonly refused: RecipeRefused = recipeRefused
	) { requireLocalRecipeWriterAdmission(); }

	/** The store refused a capture, or what was kept of it isn't all of it:
	 * say why. Nothing waits on it. */
	onRefused: (e: Error) => void = (e) => {
		console.error('[Crema]', e.message);
		this.refusals.push(e);
	};
	/** Refused before the app was there to log it (at boot). */
	readonly refusals: Error[] = [];

	get attributed(): boolean { return this.core.recipe_attributed_active(); }
	get halted(): boolean { return this.#halted; }
	get blocked(): boolean { return this.#blocked; }
	/** Every completion taken in and delivered: a checkpoint or hand input may run. */
	get settled(): boolean { return !this.#halted && !this.#blocked && !this.#retained && !this.core.recipe_pending_kind(); }
	get view(): RecipeRunView | null { return JSON.parse(this.core.recipe_run_view_json()) as RecipeRunView | null; }

	/** `shotProfiles`: each Shot step's profile body by step id, frozen at arm (§3.5); a Start on a Shot step without one is refused.
	 * The core's expected refusal (a shot still settling, a recipe already running) changed nothing: it is only a message. */
	async arm(lease: RecipeCaptureLease, at: At, recipeJson: string, arm: unknown, validation: RecipeFacts, fallbackDoseG: number | null, shotProfiles: Record<string, unknown> = {}): Promise<CaptureCommit | RecipeRefusal> {
		return lease.input<CaptureCommit | RecipeRefusal>(fallbackDoseG, (facts) => {
			const result = JSON.parse(this.core.recipe_arm_local_outcome_json(JSON.stringify({ facts, at, recipe: JSON.parse(recipeJson), arm, validation, shotProfiles }))) as CaptureCommit | RecipeRefusal;
			return { capture: 'refused' in result ? null : result, output: result };
		});
	}

	async checkpoint(lease: RecipeCaptureLease, at: At, fallbackDoseG: number | null): Promise<void> {
		await lease.input(fallbackDoseG, (facts) => ({ capture: JSON.parse(this.core.recipe_checkpoint_local_json(JSON.stringify({ facts, at }))), output: null }));
	}

	/** A hand input that closes a shot-step recipe with no positive owner
	 * (a Redo whose replacement was lost) is refused, unchanged, until it
	 * carries this cut's group proof: fetch it then, inside the same lease. */
	async hand(lease: RecipeCaptureLease, at: At, input: RecipeHandInput, fallbackDoseG: number | null): Promise<RecipeHandResult | RecipeRefusal> {
		return lease.input<RecipeHandResult | RecipeRefusal>(fallbackDoseG, (facts) =>
			this.#refusable((groupEvidence) =>
				JSON.parse(this.core.recipe_hand_input_outcome_json(JSON.stringify({ facts, at, input, groupEvidence }))) as RecipeHandResult | RecipeRefusal
			)
		);
	}

	/**
	 * Send `send`, with this cut's group proof when the core asks for it.
	 * The core's typed refusal ("It's paused · Resume first", "Finish
	 * steaming first" while a flow runs) changed nothing: it is an ordinary
	 * answer, not a halt. A refused reading or tick (a shot from the group
	 * head still settles, #1187) is nothing at all. Every thrown error, a
	 * capture that couldn't be built or proven included, stays a failure,
	 * which halts recipe input.
	 */
	async #refusable(send: (groupEvidence: CaptureGroupEvidence | null) => RecipeHandResult | RecipeRefusal): Promise<{ capture: CaptureCommit | null; output: RecipeHandResult | RecipeRefusal }> {
		let result: RecipeHandResult | RecipeRefusal;
		try {
			result = send(null);
		} catch (e) {
			if ((e instanceof Error ? e.message : String(e)) !== GROUP_EVIDENCE_REQUIRED) throw e;
			result = send(await this.history.once<CaptureGroupEvidence | null>('recipeCaptureGroupEvidence'));
		}
		if ('refused' in result) return { capture: null, output: result };
		return { capture: result.capture, output: result };
	}

	/**
	 * Pause, Resume, Skip or End while the current step is a machine step:
	 * the runner's on that step, not the hand input's (§3.10), through the
	 * core's one action entry. Group proof as for {@link hand}.
	 */
	async machineStepAction(lease: RecipeCaptureLease, at: At, action: RunAction, fallbackDoseG: number | null): Promise<RecipeHandResult | RecipeRefusal> {
		return lease.input<RecipeHandResult | RecipeRefusal>(fallbackDoseG, (facts) =>
			this.#refusable((groupEvidence) =>
				JSON.parse(this.core.recipe_action_outcome_json(JSON.stringify({ facts, at, action, groupEvidence }))) as RecipeHandResult | RecipeRefusal
			)
		);
	}

	/**
	 * Start a machine step's flow (`startMachine`, §3.7, #808): the core's own
	 * start for its Shot (on the step's frozen profile) or Hot water. It
	 * changes no checkpoint; the run moves when the machine reports the flow.
	 * The core's typed refusal ("Finish the current shot first") changes
	 * nothing and sends nothing, so it is only a message here: `refused`,
	 * never a halt. A thrown error is a failure, as for any action.
	 *
	 * No lease and no history facts (X62): a Start moves no checkpoint and
	 * debits nothing, so it waits for no save and no other writer. It is
	 * refused while a capture couldn't be saved ([halted], [blocked]), and
	 * while the core still holds a completion this page hasn't stored (an
	 * intake that failed, its read refused): that shot isn't kept yet.
	 */
	startMachine(at: At, action: RunAction): RecipeHandResult | RecipeRefusal {
		if (this.#halted || this.#blocked) throw new Error('Recipe capture is waiting to be saved; reload to recover');
		if (this.core.recipe_pending_kind()) return { refused: STILL_SAVING };
		const result = JSON.parse(this.core.recipe_start_machine_outcome_json(JSON.stringify({ at, action }))) as RecipeHandResult | RecipeRefusal;
		if (!('refused' in result) && result.capture) throw new Error('A machine Start changed the recipe checkpoint');
		return result;
	}

	/** The group proof belongs to this exact cut: obtain it after recovery
	 * and facts, before invoking MarkDone, without releasing the lease. The
	 * core's refusal (a flow on the DE1) changed nothing: `refused`. */
	async runnerAction(lease: RecipeCaptureLease, at: At, action: RunAction, fallbackDoseG: number | null): Promise<RecipeHandResult | RecipeRefusal> {
		return lease.input<RecipeHandResult | RecipeRefusal>(fallbackDoseG, async (facts) => {
			const groupEvidence = action.action === RunActionKind.MarkDone
				? await this.history.once<CaptureGroupEvidence | null>('recipeCaptureGroupEvidence') : null;
			const result = JSON.parse(this.core.recipe_action_outcome_json(JSON.stringify({ facts, at, action, groupEvidence }))) as RecipeHandResult | RecipeRefusal;
			if ('refused' in result) return { capture: null, output: result };
			if (!result.capture) throw new Error('Missing discrete recipe runner capture');
			return { capture: result.capture, output: result };
		});
	}

	async detach(lease: RecipeCaptureLease, at: At, action: RunAction, shotId: string, fallbackDoseG: number | null): Promise<CaptureCommit | RecipeRefusal> {
		return lease.input<CaptureCommit | RecipeRefusal>(fallbackDoseG, (facts) => {
			const result = JSON.parse(this.core.recipe_detach_local_outcome_json(JSON.stringify({ facts, at, action, shotId }))) as CaptureCommit | RecipeRefusal;
			return { capture: 'refused' in result ? null : result, output: result };
		});
	}

	/** Once an ordinary Undo row has been acknowledged outside the exclusive
	 * lock, admit its synchronous non-debit library side effects anew. The
	 * envelope may have changed while waiting for the row or its projection. */
	async ordinaryLibraryEffect(effect: () => void): Promise<void> {
		if (this.#ordinaryPending) throw new Error('Ordinary recipe row is awaiting acknowledgement');
		await withOrdinaryRecipeWriter(() => recipeBacklog(() => this.journal.read(), () => this.inbox.entries()), () => {
			this.library.recipeCaptureFacts();
			effect();
		});
	}

	/**
	 * The recipe boot (1c): this page's synchronous ordinary writers (the bean
	 * store, the history owner's writes) are admitted whenever no lease is
	 * held. The coordinator holds the page's shared admission while idle, lets
	 * it go for each lease, and takes it back once the last lease ends. A
	 * backlog, a halted core or another writer leaves it unheld, and every
	 * ordinary writer fenced, until a later lease ends without them. True
	 * when it is held now.
	 */
	async holdWhileIdle(): Promise<boolean> {
		this.#idle ??= { release: null };
		await this.#retakeIdle();
		return this.#idle?.release != null;
	}

	/** Whether this page holds its idle admission now. */
	get holdingIdle(): boolean { return this.#idle?.release != null; }

	async #retakeIdle(): Promise<void> {
		const idle = this.#idle;
		if (!idle || idle.release || this.#leases) return;
		if (this.#heldInMemory()) {
			this.#takeFence();
			return; // fenced until a later lease ends
		}
		await this.#dropFence();
		if (this.#leases || this.#idle !== idle || idle.release) return;
		const pending = async () => this.#halted || this.#staged !== null || this.#retained !== null || this.#ordinaryPending !== null ||
			!!this.core.recipe_pending_kind() || await recipeBacklog(() => this.journal.read(), () => this.inbox.entries());
		let release: (() => void) | null = null;
		try {
			release = await new Promise<() => void>((resolve, reject) => {
				void withOrdinaryRecipeWriter(pending, () => new Promise<void>((leave) => resolve(leave))).catch(reject);
			});
		} catch {
			// A backlog: fenced until a later lease ends without one. Another
			// writer (#1063 review 2): ask again once it has finished.
			if (!(await pending().catch(() => true)) && !this.#leases && this.#idle === idle && !idle.release && !this.#idleRetry) {
				this.#idleRetry = setTimeout(() => {
					this.#idleRetry = null;
					void this.#retakeIdle();
				}, RecipeCaptureCoordinator.idleRetryMs);
			}
			return;
		}
		// A lease asked for meanwhile, or the coordinator was disposed: never hold under it.
		if (this.#leases || this.#idle !== idle || idle.release) release();
		else idle.release = release;
	}

	#letIdleGo(): void {
		if (this.#idleRetry) clearTimeout(this.#idleRetry);
		this.#idleRetry = null;
		this.#fence?.stop();
		this.#fence = null;
		const idle = this.#idle;
		const release = idle?.release;
		if (idle) idle.release = null;
		release?.();
	}

	/** A capture only this page's memory holds: the core's head, or a shot
	 * handle taken from it, that the inbox couldn't store yet. */
	#heldInMemory(): boolean {
		return this.#heldShot !== null || !!this.core.recipe_pending_kind();
	}

	/**
	 * While a capture is held only in memory, every ordinary writer is fenced
	 * (#1063 review 4) by the one check they all make: each asks for the
	 * shared writer lock only if it is available (the history owner's
	 * writes, [ordinaryLibraryEffect], another tab's admission). The fence
	 * is an exclusive request for that lock: queued or held, it makes the
	 * lock unavailable. Asked for while this page's lease still holds the
	 * lock, it follows that lease with no gap. Let go when a lease starts.
	 */
	#takeFence(): void {
		if (this.#fence || !this.#idle || !navigator.locks) return;
		const stop = new AbortController();
		let over = false;
		let leave: (() => void) | null = null;
		const gone = navigator.locks.request(RECIPE_CAPTURE_LOCK, { mode: 'exclusive', signal: stop.signal }, () => over ? undefined : new Promise<void>((done) => { leave = done; }))
			.catch(() => {});
		this.#fence = { stop: () => { over = true; stop.abort(); leave?.(); }, gone };
	}

	async #dropFence(): Promise<void> {
		const fence = this.#fence;
		this.#fence = null;
		fence?.stop();
		await fence?.gone;
	}

	/** Lease cannot be used after the cross-tab lock has been released. */
	async exclusive<T>(work: (lease: RecipeCaptureLease) => Promise<T>): Promise<T> {
		if (!navigator.locks) throw new Error('Local recipe capture requires Web Locks');
		this.#leases++;
		this.#letIdleGo();
		try { return await this.#exclusive(work); }
		finally {
			this.#leases--;
			if (!this.#leases) await this.#retakeIdle();
		}
	}

	async #exclusive<T>(work: (lease: RecipeCaptureLease) => Promise<T>): Promise<T> {
		const wait = new AbortController();
		const timer = setTimeout(() => wait.abort(), RecipeCaptureCoordinator.leaseWaitMs);
		let granted = false;
		const result = await navigator.locks.request(RECIPE_CAPTURE_LOCK, { mode: 'exclusive', signal: wait.signal }, async (lock) => {
			clearTimeout(timer);
			granted = lock !== null;
			if (!lock) throw new RecipeLeaseUnavailable();
			const leave = enterLocalRecipeWriter();
			let active = true;
			let pending: Promise<unknown> | null = null;
			const run = <R>(operation: () => Promise<R>): Promise<R> => {
				if (!active) throw new Error('Local recipe writer lease expired');
				if (pending) throw new Error('Local recipe writer lease already has an input');
				const result = operation().finally(() => { pending = null; });
				pending = result;
				return result;
			};
			const lease: RecipeCaptureLease = {
				libraryEffect: (effect) => {
					if (!active || !this.#postCommitEffect) throw new Error('No acknowledged local recipe effect');
					runCommittedLibraryEffect(effect);
				},
				// A non-debit library replacement (the load migration) with every
				// other writer excluded: ordinary pages hold shared admission for
				// their lifetime, so none is open while this lease is held, and
				// none can be admitted until the replacement has landed.
				exclusiveLibraryEffect: (effect) => run(async () => {
					if (this.#halted || this.#staged || this.#ordinaryPending || this.#heldShot || this.core.recipe_pending_kind() || await this.journal.read() ||
						(await this.inbox.entries()).length) {
						throw new Error('Pending local recipe handoff');
					}
					const before = this.library.recipeCaptureFacts();
					runCommittedLibraryEffect(effect);
					// Never a bag weight or capture marker: those belong to captures.
					if (JSON.stringify(this.library.recipeCaptureFacts()) !== JSON.stringify(before)) throw new Error('Library effect changed recipe facts');
				}),
				stageOrdinary: (rowJson) => {
					if (!active || pending || this.#halted || this.#staged || this.#ordinaryPending || this.core.recipe_pending_kind()) throw new Error('Cannot stage an ordinary local shot');
					this.#stageOrdinary(rowJson);
				},
				feed: (perform) => run(async () => {
					if (this.#halted) throw new Error('Pending local recipe handoff');
					try { return await perform(); }
					catch (e) {
						this.#halted = true;
						throw e;
					}
				}),
				recover: () => run(() => this.#recover()),
				retry: () => run(() => this.#retry()),
				resume: (...args) => run(() => this.#resume(...args)),
				deliverBacklog: () => run(() => this.#deliverBacklog()),
				input: (...args) => run(() => this.#input(...args)),
				drain: (...args) => run(() => this.#drain(...args)),
				keepDiscard: (...args) => run(() => this.#keepDiscard(...args))
			};
			try { return await work(lease); }
			finally {
				active = false;
				// Even a caller that forgets to await an input cannot release the
				// cross-tab lock while that input's journal is still in flight.
				if (pending) await (pending as Promise<unknown>).catch(() => {});
				leave();
				// A capture held only in memory: the fence is queued while this
				// lease still holds the lock, so no ordinary writer gets between.
				// An ordinary row still to be written goes first: its retake fences.
				if (!this.#ordinaryPending && this.#heldInMemory()) this.#takeFence();
			}
		}).catch((e: unknown) => {
			// Only a lease never granted is contention (#1063 review 2.2): an
			// abort inside a granted lease is that work's own failure.
			if (!granted && (e as DOMException)?.name === 'AbortError') throw new RecipeLeaseUnavailable();
			throw e;
		}).finally(() => clearTimeout(timer));
		// A genuinely unowned shot or stale Undo uses the ordinary row path. Never await
		// an ordinary history RPC while the exclusive writer lease is held.
		if (this.#ordinaryPending) {
			try {
				await (this.#ordinaryFlight ?? this.history.capture(this.#ordinaryPending));
				this.#ordinaryPending = null;
			} catch (e) {
				this.#halted = true;
				throw e;
			} finally { this.#ordinaryFlight = null; }
		}
		return result;
	}

	/** Only under the exclusive writer lease, before any core input. */
	async #recover(): Promise<CaptureMarker | null> {
		// A retained head's envelope is delivered by the drain that presents it.
		if (this.#retained) throw new Error('Pending local recipe handoff');
		const item = await this.journal.read();
		if (!item) {
			if (this.#staged) throw new Error(this.#staged.durable ? 'Durable local recipe journal retired; reload' : 'Local recipe capture not yet durable');
			return null;
		}
		const own = this.#staged;
		if (own) {
			if (JSON.stringify(item) !== JSON.stringify(own.item)) throw new Error('Local recipe journal changed; reload');
			own.durable = true;
		}
		// Its inbox entry goes before its journal does: never both absent.
		await this.inbox.remove(journalSourceId(item));
		const { marker, refused } = await this.#deliver(item);
		// This coordinator's own capture moves the revision it knows, as a
		// redelivery does; another coordinator's never does.
		if (own && !refused && !isUnownedItem(item)) this.#known = item.capture.checkpoint.stamp;
		return marker;
	}

	async #deliver(item: RecipeJournalItem): Promise<Acknowledged> {
		if (isUnownedItem(item)) return this.#deliverUnowned(item);
		let delivery = await this.history.once<Delivery>('recipeCaptureDelivery', item);
		// Refused before, perhaps by an older version (#1187): the store gives
		// its sequence back only when its receipt proves the item never landed.
		if (delivery.state === 'blocked' && await this.history.once<boolean>('recipeCaptureGiveBack', item)) {
			delivery = await this.history.once<Delivery>('recipeCaptureDelivery', item);
		}
		if (delivery.state === 'ready') {
			// Even an AlreadyApplied reply isn't receipt evidence. Re-read the
			// exact original delivery; an uncertain reply leaves the journal.
			const applied = await this.history.once<Applied>('recipeCaptureApply', item);
			if (applied.outcome === 'refused') {
				return this.#setAside(item, new RecipeCaptureRefused(applied.reason));
			}
			delivery = await this.history.once<Delivery>('recipeCaptureDelivery', item);
		}
		if (delivery.state === 'refused') return this.#setAside(item, new RecipeCaptureRefused(delivery.reason));
		if (delivery.state !== 'committed') throw new Error(delivery.state === 'blocked' ? delivery.reason : 'Recipe capture not committed');
		const facts = this.library.recipeCaptureFacts();
		const effects = await this.history.once<LibraryEffects>('recipeCaptureEffects', { item, ...facts });
		if (effects.state === 'blocked') throw new Error(effects.reason);
		let marker = facts.marker;
		if (effects.state === 'apply') {
			this.library.saveRecipeCaptureEffects(facts, effects.marker, effects.updates);
			marker = effects.marker;
		} else if (effects.state !== 'alreadyApplied' && effects.state !== 'noChange') {
			throw new Error('Unknown local recipe effects');
		}
		if (item.capture.aborted_ground) {
			if (!marker) throw new Error('Missing durable abort marker');
			await this.history.once('recipeCaptureAckGround', { item, marker });
		}
		await this.journal.retire(item);
		this.#staged = null;
		return { marker, updates: effects.state === 'apply' ? effects.updates : [] };
	}

	/** The store's definite no (#1187): the capture is set aside, never
	 * deleted, and each shot it holds lands as a plain one, through the
	 * unowned envelope that replaces it in the journal. Waiting on it would
	 * keep every later shot out of history, and the app from starting. */
	async #setAside(item: CaptureItem, refused: RecipeCaptureRefused): Promise<Acknowledged> {
		const { parts, leftOut } = await this.history.once<{ parts: PlainPart[]; leftOut: string[] }>('recipeCapturePlain', item);
		const stateOnly = !parts.length && !leftOut.length;
		await this.refused.keep({ id: item.tab, at: Date.now(), reason: refused.reason, entry: item, stateOnly });
		this.onRefused(refused);
		for (const why of leftOut) this.onRefused(new Error(why));
		const head = this.#retained;
		if (!parts.length && !head?.physical) {
			await this.journal.retire(item);
			this.#staged = null;
			return { marker: this.library.recipeCaptureFacts().marker, updates: [], refused };
		}
		const [first, ...then] = parts;
		const unowned: UnownedDelivery = { ...this.#ownDebit(first ?? { rowJson: null, debit: null }), present: {}, ...(then.length ? { then } : {}) };
		if (head?.physical) {
			const row = unowned.rowJson === null ? null : JSON.parse(unowned.rowJson) as Record<string, unknown>;
			const own = row?.id === head.physical.id;
			const { debit } = unowned;
			unowned.present = this.#presentation(own ? row! : head.physical, head.content ?? contentOf(head.physical, own), item.capture.component_debit?.doseG ?? null,
				(own || !row) && debit !== null && debit.before > 0 && debit.remaining <= 0);
		}
		const plain: UnownedItem = { tab: `${UNOWNED_JOURNAL_TAB}${journalSourceId(item)}`, seq: 1, atMs: item.atMs, unowned };
		await this.journal.replace(item, plain);
		this.#staged = { item: plain, durable: true };
		// From here the head is an unowned shot: a retry delivers and presents it so.
		if (head) Object.assign(head, { capture: null, unowned });
		return { ...await this.#deliverUnowned(plain), refused };
	}

	/** A refused capture's shot with its debit, as long as its bag still
	 * stands where the debit found it. The journal fences the bag since the
	 * capture was frozen; one that changed all the same keeps its weight, and
	 * the shot is kept as one nothing was taken for. */
	#ownDebit({ rowJson, debit }: PlainPart): PlainPart {
		this.library.recipeCaptureFacts();
		if (!debit || this.library.takesUnownedDebit(debit)) return { rowJson, debit };
		this.onRefused(new Error("Recipe shot saved without its bag update: the bag's weight had changed"));
		return { rowJson: rowJson && JSON.stringify({ ...JSON.parse(rowJson) as object, bagDebit: 0 }), debit: null };
	}

	/** What presenting an unowned shot needs, frozen with its envelope. */
	#presentation(shot: Record<string, unknown>, content: RecipeCompletionContent, fallbackDoseG: number | null, emptied: boolean): Record<string, unknown> {
		return {
			shotJson: JSON.stringify(shot), content, emptied,
			doseG: (shot.metadata as { dose?: number | null } | undefined)?.dose ?? fallbackDoseG,
			beanId: (shot.bean as { beanId?: string | null } | null | undefined)?.beanId || null
		};
	}

	/** An unowned shot: its debit, then its row, then retirement. Each step
	 * is idempotent, so a retry or a reload replays the same envelope. A
	 * refused capture's other shots follow one by one, each in the journal in
	 * its turn: the next one's debit starts where this one's ends. */
	async #deliverUnowned(item: UnownedItem): Promise<Acknowledged> {
		for (;;) {
			const { debit, rowJson, present, then: [next, ...then] = [] } = item.unowned;
			if (debit) this.library.applyUnownedDebit(debit);
			if (rowJson !== null) await this.history.once('recipeUnownedRow', item);
			if (!next) break;
			const following: UnownedItem = { ...item, seq: item.seq + 1, unowned: { ...this.#ownDebit(next), present, ...(then.length ? { then } : {}) } };
			await this.journal.replace(item, following);
			this.#staged = { item: following, durable: true };
			item = following;
		}
		await this.journal.retire(item);
		this.#staged = null;
		return { marker: null, updates: [] };
	}

	/** Seal the exact payload once. Retrying must never call the core again. */
	async #commit(capture: CaptureCommit, source: string = crypto.randomUUID()): Promise<Acknowledged> {
		if (this.#staged) throw new Error('Local recipe capture unresolved');
		const item = { tab: `recipe:${source}`, seq: 1, atMs: Date.now(), capture };
		this.#staged = { item, durable: false };
		await this.journal.save(item);
		this.#staged.durable = true;
		await this.inbox.remove(source);
		const acknowledged = await this.#deliver(item);
		if (!acknowledged.refused) this.#known = capture.checkpoint.stamp;
		return acknowledged;
	}

	/** An unowned shot's frozen row and debit, in their own envelope. */
	async #commitUnowned(unowned: UnownedDelivery, source: string): Promise<Acknowledged> {
		if (this.#staged) throw new Error('Local recipe capture unresolved');
		const item: UnownedItem = { tab: `${UNOWNED_JOURNAL_TAB}${source}`, seq: 1, atMs: Date.now(), unowned };
		this.#staged = { item, durable: false };
		await this.journal.save(item);
		this.#staged.durable = true;
		await this.inbox.remove(source);
		return this.#deliver(item);
	}

	/** The retained head's own staged envelope, never a new one: saved if
	 * its first save failed (a capture only at its original predecessor),
	 * then delivered. */
	async #redeliver(): Promise<Acknowledged> {
		const staged = this.#staged!;
		const item = await this.journal.read();
		if (!item) {
			if (staged.durable) throw new Error('Durable local recipe journal retired; reload');
			if (!isUnownedItem(staged.item)) {
				const delivery = await this.history.once<Delivery>('recipeCaptureDelivery', staged.item);
				if (delivery.state !== 'ready') throw new Error('Local recipe capture predecessor changed; reload');
			}
			await this.journal.save(staged.item);
		} else if (JSON.stringify(item) !== JSON.stringify(staged.item)) throw new Error('Local recipe journal changed; reload');
		staged.durable = true;
		const acknowledged = await this.#deliver(staged.item);
		if (!acknowledged.refused && !isUnownedItem(staged.item)) this.#known = staged.item.capture.checkpoint.stamp;
		return acknowledged;
	}

	async #facts(fallbackDoseG: number | null, restoring = false): Promise<{ facts: LocalFacts; checkpoint: CaptureCheckpoint | null }> {
		const authority = await this.history.once<CaptureAuthority>('recipeCaptureAuthority');
		const checkpoint = await this.history.once<CaptureCheckpoint | null>('recipeCaptureCheckpoint');
		if (!restoring && !sameRevision(checkpoint?.stamp ?? null, this.#known)) {
			throw new Error('Local recipe checkpoint changed; restore before input');
		}
		return { checkpoint, facts: { authority, expected: checkpoint?.stamp ?? null,
			...this.library.recipeCaptureFacts(), fallbackDoseG } };
	}

	/** Explicit recovery of a prepared in-memory item when its initial journal save failed. */
	async #retry(): Promise<void> {
		const staged = this.#staged;
		if (this.#retained) throw new Error('Pending local recipe handoff');
		if (staged && !await this.journal.read()) {
			// A known-durable item may have been completed and retired by another
			// coordinator. Never recreate it, even if the receipt still matches.
			if (staged.durable) throw new Error('Durable local recipe journal retired; reload');
			// The original save's acknowledgement was uncertain. Only the Rust
			// authority's exact Ready proof (epoch, predecessor, RPC identity)
			// permits publishing this still-uncommitted item for the first time.
			if (isUnownedItem(staged.item)) throw new Error('Pending local recipe handoff');
			const delivery = await this.history.once<Delivery>('recipeCaptureDelivery', staged.item);
			if (delivery.state !== 'ready') throw new Error('Local recipe capture predecessor changed; reload');
			await this.journal.save(staged.item);
			staged.durable = true;
		}
		await this.#recover();
		// If an actual core handle is still retained, never silently accept
		// another input: the caller must resolve its physical handoff first.
		// The next drain delivers the inbox again.
		this.#blocked = false;
	}

	/** Before starting a new core input. Restores only the authority checkpoint. */
	async #resume(at: At, fallbackDoseG: number | null): Promise<void> {
		await this.#recover();
		if (this.#halted || this.#ordinaryPending || this.#heldShot || this.core.recipe_pending_kind()) throw new Error('Pending local recipe handoff');
		// From here every recordable completion carries its own native
		// identity and queues for this one consumer, never the ordinary slot.
		this.core.recipe_set_local_capture(true);
		// Completions taken in before a reload land first, on the durable
		// checkpoint, before any writer or input is admitted.
		this.#known = (await this.history.once<CaptureCheckpoint | null>('recipeCaptureCheckpoint'))?.stamp ?? null;
		await this.#deliverInbox(() => {});
		const { facts, checkpoint } = await this.#facts(fallbackDoseG, true);
		try {
			if (checkpoint) {
				const capture = JSON.parse(this.core.recipe_resume_local_json(JSON.stringify({ facts, checkpoint, at }))) as CaptureCommit | null;
				// Refused: the core goes on from the durable checkpoint it has.
				if (!capture || (await this.#commit(capture)).refused) this.#known = checkpoint.stamp;
			} else {
				if (this.core.recipe_attributed_active()) throw new Error('Local recipe authority lost; restore requires a fresh local session');
				this.#known = null;
			}
		} catch (e) {
			this.#halted = true;
			throw e;
		}
	}

	/** Every completion a killed recipe page left, in delivery order, on the
	 * durable checkpoint (#1040 review 2). Nothing is restored into the core
	 * and no Undo survives: its handle is freed once the discard is durable. */
	async #deliverBacklog(): Promise<number> {
		if (this.core.recipe_pending_kind()) throw new Error('Pending local recipe handoff');
		await this.#recover();
		this.#known = (await this.history.once<CaptureCheckpoint | null>('recipeCaptureCheckpoint'))?.stamp ?? null;
		return this.#deliverInbox((capture) => { capture.undo?.free(); });
	}

	/** Actual arm/checkpoint/hand/detach binding inputs, not a parallel runner. */
	async #input<T>(fallbackDoseG: number | null, perform: (facts: LocalFacts) => PreparedInput<T> | Promise<PreparedInput<T>>): Promise<T> {
		await this.#recover();
		// A capture input commits after every completion already taken in.
		if (this.#halted || this.#ordinaryPending || this.#heldShot || this.core.recipe_pending_kind() || (await this.inbox.entries()).length) {
			throw new Error('Pending local recipe handoff');
		}
		const { facts } = await this.#facts(fallbackDoseG);
		let answered: { output: T } | null = null;
		try {
			const { capture, output } = await perform(facts);
			answered = { output: await output };
			// A refused one is an answer: the core goes on, unsaved until the
			// next capture the store takes.
			if (capture) await this.#commit(capture);
			return answered.output;
		} catch (e) {
			// Uncertain core mutation must not be rerun; reload from durable state.
			this.#halted = true;
			throw answered ? new RecipeInputUnsaved(e, answered.output) : e;
		}
	}

	/**
	 * The one consumer of every native head. Intake first: each sealed head
	 * is stored in the durable inbox, with the context and fallback dose
	 * frozen at its own completion, and only then let go by the core. A
	 * physical head is taken in only with the context of the completion the
	 * core stamped with its identity. Then delivery, in intake order: each
	 * entry is cut against the current durable facts, journaled under its
	 * own id, removed from the inbox once that journal item is durable,
	 * delivered and presented. A failed delivery blocks delivery (never
	 * intake) until a retry or reload; a cut that never became durable is
	 * dropped and cut again from its entry.
	 *
	 * Intake and delivery alternate until neither moves (#1040 review 3): a
	 * full inbox (or any intake outage) doesn't keep delivery from freeing
	 * room, and the head that waited is taken in on the next turn. The
	 * outage is reported only once nothing more moves.
	 */
	async #drain(completions: RecipeCompletion | readonly RecipeCompletion[] | null, fallbackDoseG: number | null, committed: (capture: KeptCapture) => void | Promise<void>): Promise<void> {
		for (const c of completions === null ? [] : Array.isArray(completions) ? completions : [completions as RecipeCompletion]) {
			if (c.capture !== null && !this.#contexts.has(c.capture)) this.#contexts.set(c.capture, { ...c, fallbackDoseG: c.fallbackDoseG ?? fallbackDoseG });
		}
		if (this.#halted || this.#ordinaryPending) throw new Error('Pending local recipe handoff');
		for (;;) {
			let outage: unknown = null;
			let taken = 0;
			try { taken = await this.#intake(fallbackDoseG); }
			catch (e) {
				if (this.#halted) throw e;
				outage = e;
			}
			if (this.#blocked) {
				if (outage) throw outage;
				return;
			}
			let delivered: number;
			try {
				if (this.#retained) await this.#land(this.#retained, committed);
				else {
					await this.#recover();
					if (this.#heldShot) throw new Error('Pending local recipe handoff');
				}
				delivered = await this.#deliverInbox(committed);
			} catch (e) {
				if (!this.#halted) this.#blocked = true;
				throw e;
			}
			// Another turn only while a head still waits in the core.
			if ((taken || delivered) && this.core.recipe_pending_kind()) continue;
			if (outage) throw outage;
			return;
		}
	}

	/**
	 * Recipe input has stopped, and this core may be behind the stored
	 * checkpoint (another tab moved it): every finished shot it still holds
	 * goes in as a plain one, out of its recipe, with no checkpoint check
	 * (#1187). `save` is the ordinary shot path, under ordinary admission.
	 * While an earlier capture is still to be delivered, which the bags wait
	 * for, the shot joins the inbox behind it instead and lands at the next
	 * start. Heads that only hold the session's state are let go: the
	 * stored checkpoint stands.
	 *
	 * Throws when a shot could be saved neither way. It stays with the core,
	 * with every later one: ask again.
	 */
	async saveStopped(completionOf: (capture: number) => RecipeCompletion | undefined, save: (capture: number, shot: Record<string, unknown>) => void): Promise<void> {
		const pending = () => recipeBacklog(() => this.journal.read(), () => this.inbox.entries());
		this.#leases++;
		try {
			while (this.core.recipe_pending_kind()) {
				// It guards what only memory holds, which is what is saved here.
				await this.#dropFence();
				this.#letIdleGo();
				const capture = this.core.recipe_pending_capture() ?? null;
				const completion = capture === null ? null : completionOf(capture);
				if (completion === undefined) throw new Error('Physical recipe handoff has no matching completion event');
				const entry = this.core.recipe_head_entry_json(capture ?? undefined, completion ? JSON.stringify(completion.ctx) : undefined);
				if (entry === 'null') return; // not sealed yet
				const id = this.core.recipe_pending_head_id();
				if (capture === null || (await this.inbox.entries()).some((e) => e.id === id)) {
					this.core.recipe_ack_entry_json(entry);
				} else if (await pending()) {
					await this.#exclusive(async () => {
						// Delivered while this waited for the lease: ask again.
						if (!await pending()) throw new RecipeLeaseUnavailable();
						await this.inbox.append({ core: entry, fallbackDoseG: completion?.fallbackDoseG ?? null, content: completion?.content ?? null, plain: true });
						this.core.recipe_ack_entry_json(entry);
					});
				} else {
					await withOrdinaryRecipeWriter(pending, () => {
						this.library.recipeCaptureFacts();
						const shot = plainShot(entry);
						// Once, as any ordinary shot: never a second debit.
						this.core.recipe_ack_entry_json(entry);
						save(capture, shot);
					});
				}
			}
		} finally {
			this.#leases--;
			if (!this.#leases) await this.#retakeIdle();
		}
	}

	/** Store each sealed head under its native identity, then let the core
	 * release it; returns how many were stored. A lost acknowledgement
	 * stores nothing new (the inbox already holds that id) and is retried
	 * here. An unowned shot's checkpoint is the core's own head behind it
	 * (#1040 review 4), stored with the shot in one write and released with
	 * it (#1047 R4): a kill keeps both or neither. */
	async #intake(fallbackDoseG: number | null): Promise<number> {
		if (!this.core.recipe_pending_kind()) return 0;
		await this.#requireKnownRevision();
		let taken = 0;
		while (this.core.recipe_pending_kind()) {
			const head = this.core.recipe_pending_capture();
			const completion = head == null ? undefined : this.#contexts.get(head);
			if (head != null && !completion) throw new Error('Physical recipe handoff has no matching completion event');
			const entry = this.core.recipe_head_entry_json(head ?? undefined, completion ? JSON.stringify(completion.ctx) : undefined);
			if (entry === 'null') break; // not sealed yet
			const own = { core: entry, fallbackDoseG: completion ? completion.fallbackDoseG ?? null : fallbackDoseG, content: completion?.content ?? null };
			const companion = this.core.recipe_head_companion_json();
			if (companion === 'null') {
				await this.inbox.append(own);
				this.core.recipe_ack_entry_json(entry);
				taken++;
			} else {
				await this.inbox.append(own, { core: companion, fallbackDoseG, content: null });
				this.core.recipe_ack_pair_json(entry, companion);
				taken += 2;
			}
			if (head != null) this.#contexts.delete(head);
		}
		return taken;
	}

	/** A completion follows the revision this core knows (#1040 review 5):
	 * when another coordinator has moved the durable checkpoint, this core
	 * is stale, and its completion is refused before it is stored or
	 * acknowledged. It halts: only a reload restores the core. An advance
	 * made by this coordinator's own outstanding journal item (committed,
	 * its library save not yet) is its own, not another's (#1047 R1). */
	async #requireKnownRevision(): Promise<void> {
		const checkpoint = await this.history.once<CaptureCheckpoint | null>('recipeCaptureCheckpoint');
		const stamp = checkpoint?.stamp ?? null;
		const own = this.#staged?.durable && !isUnownedItem(this.#staged.item) ? this.#staged.item.capture.checkpoint.stamp : null;
		if (!sameRevision(stamp, this.#known) && !(own && sameRevision(stamp, own))) {
			this.#halted = true;
			throw new Error('Local recipe checkpoint changed; reload before taking a completion');
		}
	}

	/** Deliver the inbox in order; returns how many entries were delivered.
	 * An entry whose head the core still holds (its acknowledgement failed)
	 * waits for intake to acknowledge it again: never delivered twice. */
	async #deliverInbox(committed: (capture: KeptCapture) => void | Promise<void>): Promise<number> {
		let delivered = 0;
		for (let [entry] = await this.inbox.entries(); entry; [entry] = await this.inbox.entries()) {
			if (entry.id === this.core.recipe_pending_head_id()) break;
			const head = await this.#cut(entry);
			if (head) await this.#land(head, committed);
			delivered++;
		}
		return delivered;
	}

	/** An entry cut against the current durable facts: what the take did.
	 * One the core can't cut never can be: it is set aside (#1187), its shot
	 * kept as a plain one; `null` when it holds none. */
	async #cut(entry: RecipeInboxEntry): Promise<Retained | null> {
		const { facts } = await this.#facts(entry.fallbackDoseG);
		const { kind, captureId } = JSON.parse(entry.core) as { kind: string; captureId?: number };
		const content = entry.content as RecipeCompletionContent | null;
		const head = { source: entry.id, completion: captureId ?? null, content, unowned: null, handle: null, physical: null };
		if (kind === 'session') {
			let capture: CaptureCommit;
			try { capture = JSON.parse(recipeEntrySessionCaptureJson(entry.core, JSON.stringify(facts))) as CaptureCommit; }
			catch (e) {
				await this.#keepRefused(entry, e, true);
				await this.inbox.remove(entry.id);
				return null;
			}
			return { ...head, capture };
		}
		if (kind === 'shot' && !entry.plain) {
			const handle = RecipeShotHandoff.from_entry_json(entry.core);
			this.#heldShot = handle;
			try {
				const capture = JSON.parse(handle.prepare_capture_json(JSON.stringify(facts))) as CaptureCommit;
				const physical = JSON.parse(handle.snapshot_json()).shot as Record<string, unknown>;
				return { ...head, capture, handle, physical };
			} catch (e) {
				handle.free();
				this.#heldShot = null;
				await this.#keepRefused(entry, e, false);
				const shot = plainShot(entry.core);
				return { ...head, capture: null, unowned: this.#unownedDelivery(shot, content ?? contentOf(shot, true), entry.fallbackDoseG), physical: shot };
			}
		}
		if (kind !== 'unowned' && kind !== 'shot') throw new Error('Unknown recipe handoff');
		// A claimless completion, or one kept without its recipe: the native
		// row the ordinary take would assemble, with its debit cut here and
		// delivered in its envelope.
		const shot = plainShot(entry.core);
		return { ...head, capture: null, unowned: this.#unownedDelivery(shot, content, entry.fallbackDoseG), physical: shot };
	}

	async #keepRefused(entry: RecipeInboxEntry, e: unknown, stateOnly: boolean): Promise<void> {
		const refused = new RecipeCaptureRefused(e instanceof Error ? e.message : String(e));
		await this.refused.keep({ id: entry.id, at: Date.now(), reason: refused.reason, entry, stateOnly });
		this.onRefused(refused);
	}

	/** Android's unowned delivery: the shot's own bag debit by the core's
	 * rule, the row with its `bagDebit` (none while an aborted pull waits for
	 * its Undo), and the facts its presentation needs. */
	#unownedDelivery(shot: Record<string, unknown>, content: RecipeCompletionContent | null, fallbackDoseG: number | null): UnownedDelivery {
		if (!content) throw new Error('Unowned completion has no event facts');
		const disposition = content.disposition ?? 'Record';
		const effects = JSON.parse(shotEffectsJson(JSON.stringify({ disposition: ShotDisposition[disposition], recordedHere: true, replay: false }))) as ShotEffects;
		const dose = (shot.metadata as { dose?: number | null } | undefined)?.dose ?? fallbackDoseG;
		const beanId = (shot.bean as { beanId?: string | null } | null | undefined)?.beanId || null;
		const planned = beanId ? this.library.unownedDebitPlan(beanId, dose, effects.debit) : null;
		const row = planned?.plan.bagDebit != null ? { ...shot, bagDebit: planned.plan.bagDebit } : shot;
		const rowJson = JSON.stringify(row);
		return {
			rowJson: effects.record && !effects.offerUndo ? rowJson : null,
			debit: planned?.debit ?? null,
			present: this.#presentation(row, content, dose, planned?.plan.emptied === true)
		};
	}

	/** Journal and deliver the retained head (its staged envelope, if it has
	 * one), then present it. Only an unsaved or undelivered envelope keeps it
	 * retained; any other failure is uncertain and halts. */
	async #land(head: Retained, committed: (capture: KeptCapture) => void | Promise<void>): Promise<void> {
		this.#retained = head;
		let acknowledged: Acknowledged;
		try {
			if (this.#staged) acknowledged = await this.#redeliver();
			else if (head.unowned) acknowledged = await this.#commitUnowned(head.unowned, head.source);
			else acknowledged = await this.#commit(head.capture!, head.source);
		} catch (e) {
			// A cut that never became durable proves nothing: drop it, and the
			// next delivery cuts its inbox entry again against fresh facts. A
			// durable one stays journaled and retained for its presentation.
			if (!this.#staged?.durable) {
				this.#staged = null;
				this.#retained = null;
				head.handle?.free();
				this.#heldShot = null;
			}
			throw e;
		}
		try {
			let undo: DiscardUndo | null = null;
			if (head.handle) {
				const { marker: proof } = acknowledged;
				if (head.capture?.aborted_ground && !proof) throw new Error('Missing acknowledged abort proof');
				undo = head.capture?.aborted_ground && proof ? new DiscardUndo(head.handle, proof) : null;
				if (!undo) { head.handle.free(); this.#heldShot = null; }
			}
			this.#retained = null;
			const present = head.unowned?.present;
			const emptied = present ? (present.emptied && typeof present.beanId === 'string' ? [present.beanId] : []) :
				acknowledged.updates.filter((u) => u.emptied).map((u) => u.beanId);
			await this.#afterCommit({ completion: head.completion, content: head.content, capture: head.capture, unowned: head.unowned, physical: head.physical, undo, emptied }, committed);
			this.#heldShot = null;
		} catch (e) {
			this.#halted = true;
			throw e;
		}
	}

	async #afterCommit(capture: KeptCapture, committed: (capture: KeptCapture) => void | Promise<void>): Promise<void> {
		this.#postCommitEffect = true;
		try { await committed(capture); }
		finally { this.#postCommitEffect = false; }
	}

	/** The original handle and acknowledged proof only. Stale Undo returns an
	 * ordinary row for the existing raw-row path, with no debit or run rewrite. */
	async #keepDiscard(undo: DiscardUndo, at: At, fallbackDoseG: number | null): Promise<{ capture: CaptureCommit | null; ordinaryRowJson: string | null; output: unknown }> {
		const result = await this.#input(fallbackDoseG, (facts) => {
			if (!undo.handle) throw new Error('Discard Undo already consumed');
			const result = JSON.parse(this.core.recipe_keep_discard_json(undo.handle, JSON.stringify({ facts, at, proof: undo.proof })));
			undo.free();
			return { capture: result.capture, output: result };
		});
		if (result.ordinaryRowJson) {
			// The sole ordinary fallback authorized by the core. It has no
			// run link and includes the original ground debit stamp. The
			// outer exclusive() waits for the ordinary RPC only after releasing
			// the lock. capture() journals synchronously before its first await.
			this.#stageOrdinary(result.ordinaryRowJson);
		}
		return result;
	}

	#stageOrdinary(rowJson: string): void {
		if (JSON.parse(rowJson).run != null) throw new Error('Attributed row requires its exact recipe capture');
		this.#ordinaryPending = rowJson;
		this.#ordinaryFlight = this.history.capture(rowJson);
		void this.#ordinaryFlight.catch(() => {});
	}

	/** Called when abandoning a halted core, not on an uncertain delivery. */
	dispose(): void {
		this.#letIdleGo();
		this.#idle = null;
		this.#heldShot?.free();
		this.#heldShot = null;
	}
}
