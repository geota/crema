import { RecipeShotHandoff, recipeEntrySessionCaptureJson, recipeEntryUnownedJson, shotEffectsJson, type CremaBridge } from '#lib/wasm/de1_wasm.js';
import { RunActionKind, ShotDisposition } from '#lib/core/crema-core.js';
import type { CoreOutput, DeviceRole, RecipeFacts, RecipeRunView, RunAction, RunNow, ShotCaptureContext, ShotEffects } from '#lib/core/crema-core.js';
import type { BeanLibraryStore } from '#lib/bean/store.svelte.js';
import type { HistoryDbClient } from '#lib/history-db/client.js';
import {
	recipeInbox, recipeJournal, journalSourceId, RECIPE_CAPTURE_LOCK, UNOWNED_JOURNAL_TAB, enterLocalRecipeWriter, isUnownedItem, runCommittedLibraryEffect, requireLocalRecipeWriterAdmission, withOrdinaryRecipeWriter,
	type RecipeInbox, type RecipeInboxEntry,
	type CaptureAuthority, type CaptureCheckpoint, type CaptureCommit, type CaptureGroupEvidence, type CaptureMarker, type CaptureRevision, type Delivery,
	type LibraryEffects, type LocalFacts, type BagUpdate, type RecipeJournalItem, type UnownedDelivery, type UnownedItem
} from '#lib/history-db/recipe-capture.js';

type At = RunNow;
// Nested captures can arrive via serde's Value map (sorted object keys),
// whereas the checkpoint RPC serializes a struct. Compare identity fields.
function sameRevision(a: CaptureRevision | null, b: CaptureRevision | null): boolean {
	return a === null || b === null ? a === b : a.lineage === b.lineage && a.revision === b.revision &&
		a.authority.generation === b.authority.generation && a.authority.epoch === b.authority.epoch;
}
export type RecipeCore = Pick<CremaBridge, 'recipe_attributed_active' | 'recipe_pending_kind' | 'recipe_pending_capture' | 'recipe_run_view_json' |
	'recipe_arm_local_json' | 'recipe_checkpoint_local_json' | 'recipe_resume_local_json' | 'recipe_head_entry_json' | 'recipe_ack_entry_json' |
	'recipe_checkpoint_entry_json' | 'recipe_hand_input_json' | 'recipe_runner_action_json' | 'recipe_action_json' | 'recipe_detach_local_json' | 'recipe_keep_discard_json' |
	'recipe_set_local_capture'>;
/** The core's refusal of a terminal transition that needs group evidence
 * (`GROUP_EVIDENCE_REQUIRED` in recipe_session.rs). */
const GROUP_EVIDENCE_REQUIRED = 'Exact durable linked group evidence is required';
export type RecipeHandInput = { kind: 'action'; action: RunAction } | { kind: 'reading'; role: DeviceRole; weightG: number; flowGS?: number } | { kind: 'tick' };
export interface RecipeHandResult { capture: CaptureCommit | null; output: CoreOutput; events: unknown[] };
/** The core's expected refusal: it changed nothing, so it is only a message. */
export interface RecipeRefusal { refused: string }
/** The run actions whose refusal is an ordinary answer, never an uncertain mutation (#1057). */
const REFUSABLE: ReadonlySet<RunActionKind> = new Set([RunActionKind.Pause, RunActionKind.Resume, RunActionKind.Skip, RunActionKind.End]);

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
type Acknowledged = { marker: CaptureMarker | null; updates: BagUpdate[] };

type Journal = typeof recipeJournal;
type Library = Pick<BeanLibraryStore, 'recipeCaptureFacts' | 'saveRecipeCaptureEffects' | 'unownedDebitPlan' | 'applyUnownedDebit'>;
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
	input<T>(fallbackDoseG: number | null, perform: (facts: LocalFacts) => PreparedInput<T> | Promise<PreparedInput<T>>): Promise<T>;
	drain(completion: RecipeCompletion | readonly RecipeCompletion[] | null, fallbackDoseG: number | null, committed: (capture: KeptCapture) => void | Promise<void>): Promise<void>;
	keepDiscard(undo: DiscardUndo, at: At, fallbackDoseG: number | null): Promise<{ capture: CaptureCommit | null; ordinaryRowJson: string | null; output: unknown }>;
}

/**
 * Local-only ordered recipe persistence. Not activated by the legacy shot path.
 * All competing input, ordinary history writes and library writers must share
 * the exclusive writer lease before activation. Never use the generic write
 * outbox or its row-only fallback for these captures.
 */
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

	constructor(
		private readonly core: RecipeCore,
		private readonly history: History,
		private readonly library: Library,
		private readonly journal: Journal = recipeJournal,
		private readonly inbox: RecipeInbox = recipeInbox
	) { requireLocalRecipeWriterAdmission(); }

	get attributed(): boolean { return this.core.recipe_attributed_active(); }
	get halted(): boolean { return this.#halted; }
	get blocked(): boolean { return this.#blocked; }
	/** Every completion taken in and delivered: a checkpoint or hand input may run. */
	get settled(): boolean { return !this.#halted && !this.#blocked && !this.#retained && !this.core.recipe_pending_kind(); }
	get view(): RecipeRunView | null { return JSON.parse(this.core.recipe_run_view_json()) as RecipeRunView | null; }

	/** `shotProfiles`: each Shot step's profile body by step id, frozen at arm (§3.5); a Start on a Shot step without one is refused. */
	async arm(lease: RecipeCaptureLease, at: At, recipeJson: string, arm: unknown, validation: RecipeFacts, fallbackDoseG: number | null, shotProfiles: Record<string, unknown> = {}): Promise<CaptureCommit> {
		return lease.input(fallbackDoseG, (facts) => {
			const capture = JSON.parse(this.core.recipe_arm_local_json(JSON.stringify({ facts, at, recipe: JSON.parse(recipeJson), arm, validation, shotProfiles }))) as CaptureCommit;
			return { capture, output: capture };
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
			this.#refusable(input.kind === 'action' ? input.action.action : null, (groupEvidence) =>
				JSON.parse(this.core.recipe_hand_input_json(JSON.stringify({ facts, at, input, groupEvidence }))) as RecipeHandResult
			)
		);
	}

	/**
	 * Send `send`, with this cut's group proof when the core asks for it.
	 * Pause, Resume, Skip and End are refused before the core changes
	 * anything ("Recipe input requires a quiet ordered local run" while a
	 * flow runs, "It's paused · Resume first"): when the run is exactly as it
	 * was, that refusal is an ordinary answer, not a halt. Any other error,
	 * or a run that moved, stays an uncertain mutation.
	 */
	async #refusable(action: RunActionKind | null, send: (groupEvidence: CaptureGroupEvidence | null) => RecipeHandResult): Promise<{ capture: CaptureCommit | null; output: RecipeHandResult | RecipeRefusal }> {
		const before = action != null && REFUSABLE.has(action) ? this.#runState() : null;
		const attempt = (groupEvidence: CaptureGroupEvidence | null): RecipeHandResult | RecipeRefusal => {
			try {
				return send(groupEvidence);
			} catch (e) {
				const message = e instanceof Error ? e.message : String(e);
				if (message !== GROUP_EVIDENCE_REQUIRED && before !== null && this.#runState() === before) return { refused: message };
				throw e;
			}
		};
		let result: RecipeHandResult | RecipeRefusal;
		try {
			result = attempt(null);
		} catch (e) {
			if ((e instanceof Error ? e.message : String(e)) !== GROUP_EVIDENCE_REQUIRED) throw e;
			result = attempt(await this.history.once<CaptureGroupEvidence | null>('recipeCaptureGroupEvidence'));
		}
		return { capture: 'refused' in result ? null : result.capture, output: result };
	}

	/** The run as the core holds it, and its pending capture: unchanged means nothing happened. */
	#runState(): string {
		return `${this.core.recipe_run_view_json()}|${this.core.recipe_pending_kind() ?? ''}`;
	}

	/**
	 * Pause, Resume, Skip or End while the current step is a machine step:
	 * the runner's on that step, not the hand input's (§3.10), through the
	 * core's one action entry. Group proof as for {@link hand}.
	 */
	async machineStepAction(lease: RecipeCaptureLease, at: At, action: RunAction, fallbackDoseG: number | null): Promise<RecipeHandResult | RecipeRefusal> {
		return lease.input<RecipeHandResult | RecipeRefusal>(fallbackDoseG, (facts) =>
			this.#refusable(action.action, (groupEvidence) =>
				JSON.parse(this.core.recipe_action_json(JSON.stringify({ facts, at, action, groupEvidence }))) as RecipeHandResult
			)
		);
	}

	/**
	 * Start a machine step's flow (`startMachine`, §3.7, #808): the core's own
	 * start for its Shot (on the step's frozen profile) or Hot water. It
	 * changes no checkpoint; the run moves when the machine reports the flow.
	 * A refusal ("Finish the current shot first") changes nothing and sends
	 * nothing in the core, so it is only a message here: `refused`, never a
	 * halt.
	 */
	async startMachine(lease: RecipeCaptureLease, at: At, action: RunAction, fallbackDoseG: number | null): Promise<RecipeHandResult | { refused: string }> {
		return lease.input<RecipeHandResult | { refused: string }>(fallbackDoseG, (facts) => {
			let result: RecipeHandResult;
			try {
				result = JSON.parse(this.core.recipe_action_json(JSON.stringify({ facts, at, action }))) as RecipeHandResult;
			} catch (e) {
				const refused = { refused: e instanceof Error ? e.message : String(e) };
				return { capture: null, output: refused };
			}
			if (result.capture) throw new Error('A machine Start changed the recipe checkpoint');
			return { capture: null, output: result };
		});
	}

	/** The group proof belongs to this exact cut: obtain it after recovery
	 * and facts, before invoking MarkDone, without releasing the lease. */
	async runnerAction(lease: RecipeCaptureLease, at: At, action: RunAction, fallbackDoseG: number | null): Promise<RecipeHandResult> {
		return lease.input(fallbackDoseG, async (facts) => {
			const groupEvidence = action.action === RunActionKind.MarkDone
				? await this.history.once<CaptureGroupEvidence | null>('recipeCaptureGroupEvidence') : null;
			const result = JSON.parse(this.core.recipe_runner_action_json(JSON.stringify({ facts, at, action, groupEvidence }))) as RecipeHandResult;
			if (!result.capture) throw new Error('Missing discrete recipe runner capture');
			return { capture: result.capture, output: result };
		});
	}

	async detach(lease: RecipeCaptureLease, at: At, action: RunAction, shotId: string, fallbackDoseG: number | null): Promise<CaptureCommit> {
		return lease.input(fallbackDoseG, (facts) => {
			const capture = JSON.parse(this.core.recipe_detach_local_json(JSON.stringify({ facts, at, action, shotId }))) as CaptureCommit;
			return { capture, output: capture };
		});
	}

	/** Once an ordinary Undo row has been acknowledged outside the exclusive
	 * lock, admit its synchronous non-debit library side effects anew. The
	 * envelope may have changed while waiting for the row or its projection. */
	async ordinaryLibraryEffect(effect: () => void): Promise<void> {
		if (this.#ordinaryPending) throw new Error('Ordinary recipe row is awaiting acknowledgement');
		await withOrdinaryRecipeWriter(() => this.journal.read(), () => {
			this.library.recipeCaptureFacts();
			effect();
		});
	}

	/** Lease cannot be used after the cross-tab lock has been released. */
	async exclusive<T>(work: (lease: RecipeCaptureLease) => Promise<T>): Promise<T> {
		if (!navigator.locks) throw new Error('Local recipe capture requires Web Locks');
		const result = await navigator.locks.request(RECIPE_CAPTURE_LOCK, { mode: 'exclusive', ifAvailable: true }, async (lock) => {
			if (!lock) throw new Error('Another local writer is active');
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
			}
		});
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
		if (this.#staged) {
			if (JSON.stringify(item) !== JSON.stringify(this.#staged.item)) throw new Error('Local recipe journal changed; reload');
			this.#staged.durable = true;
		}
		// Its inbox entry goes before its journal does: never both absent.
		await this.inbox.remove(journalSourceId(item));
		return (await this.#deliver(item)).marker;
	}

	async #deliver(item: RecipeJournalItem): Promise<Acknowledged> {
		if (isUnownedItem(item)) return this.#deliverUnowned(item);
		let delivery = await this.history.once<Delivery>('recipeCaptureDelivery', item);
		if (delivery.state === 'ready') {
			// Even an AlreadyApplied reply isn't receipt evidence. Re-read the
			// exact original delivery; an uncertain reply leaves the journal.
			await this.history.once('recipeCaptureApply', item);
			delivery = await this.history.once<Delivery>('recipeCaptureDelivery', item);
		}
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

	/** An unowned shot: its debit, then its row, then retirement. Each step
	 * is idempotent, so a retry or a reload replays the same envelope. */
	async #deliverUnowned(item: UnownedItem): Promise<Acknowledged> {
		if (item.unowned.debit) this.library.applyUnownedDebit(item.unowned.debit);
		if (item.unowned.rowJson !== null) await this.history.once('recipeUnownedRow', item);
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
		this.#known = capture.checkpoint.stamp;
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
		if (!isUnownedItem(staged.item)) this.#known = staged.item.capture.checkpoint.stamp;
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
				if (capture) await this.#commit(capture);
				else this.#known = checkpoint.stamp;
			} else {
				if (this.core.recipe_attributed_active()) throw new Error('Local recipe authority lost; restore requires a fresh local session');
				this.#known = null;
			}
		} catch (e) {
			this.#halted = true;
			throw e;
		}
	}

	/** Actual arm/checkpoint/hand/detach binding inputs, not a parallel runner. */
	async #input<T>(fallbackDoseG: number | null, perform: (facts: LocalFacts) => PreparedInput<T> | Promise<PreparedInput<T>>): Promise<T> {
		await this.#recover();
		// A capture input commits after every completion already taken in.
		if (this.#halted || this.#ordinaryPending || this.#heldShot || this.core.recipe_pending_kind() || (await this.inbox.entries()).length) {
			throw new Error('Pending local recipe handoff');
		}
		const { facts } = await this.#facts(fallbackDoseG);
		try {
			const { capture, output } = await perform(facts);
			if (capture) await this.#commit(capture);
			return await output;
		} catch (e) {
			// Uncertain core mutation must not be rerun; reload from durable state.
			this.#halted = true;
			throw e;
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
	 */
	async #drain(completions: RecipeCompletion | readonly RecipeCompletion[] | null, fallbackDoseG: number | null, committed: (capture: KeptCapture) => void | Promise<void>): Promise<void> {
		for (const c of completions === null ? [] : Array.isArray(completions) ? completions : [completions as RecipeCompletion]) {
			if (c.capture !== null && !this.#contexts.has(c.capture)) this.#contexts.set(c.capture, { ...c, fallbackDoseG: c.fallbackDoseG ?? fallbackDoseG });
		}
		if (this.#halted || this.#ordinaryPending) throw new Error('Pending local recipe handoff');
		await this.#intake(fallbackDoseG);
		if (this.#blocked) return;
		try {
			if (this.#retained) await this.#land(this.#retained, committed);
			else {
				await this.#recover();
				if (this.#heldShot) throw new Error('Pending local recipe handoff');
			}
			await this.#deliverInbox(committed);
		} catch (e) {
			if (!this.#halted) this.#blocked = true;
			throw e;
		}
	}

	/** Store each sealed head, then let the core release it. A lost
	 * acknowledgement stores nothing new: the inbox already holds it. */
	async #intake(fallbackDoseG: number | null): Promise<void> {
		while (this.core.recipe_pending_kind()) {
			const head = this.core.recipe_pending_capture();
			const completion = head == null ? undefined : this.#contexts.get(head);
			if (head != null && !completion) throw new Error('Physical recipe handoff has no matching completion event');
			const entry = this.core.recipe_head_entry_json(head ?? undefined, completion ? JSON.stringify(completion.ctx) : undefined);
			if (entry === 'null') return; // not sealed yet
			await this.inbox.append(entry, completion ? completion.fallbackDoseG ?? null : fallbackDoseG, completion?.content ?? null);
			this.core.recipe_ack_entry_json(entry);
			if (head == null) continue;
			this.#contexts.delete(head);
			// An unowned shot carries no session: the cup change its
			// completion made is checkpointed by the entry behind it.
			if ((JSON.parse(entry) as { kind: string }).kind === 'unowned' && !this.core.recipe_pending_kind()) {
				const at: At = { monoMs: Math.floor(performance.now()), wallMs: Date.now() };
				const checkpoint = this.core.recipe_checkpoint_entry_json(JSON.stringify(at));
				if (checkpoint !== 'null') await this.inbox.append(checkpoint, fallbackDoseG, null);
			}
		}
	}

	async #deliverInbox(committed: (capture: KeptCapture) => void | Promise<void>): Promise<void> {
		for (let [entry] = await this.inbox.entries(); entry; [entry] = await this.inbox.entries()) {
			await this.#land(await this.#cut(entry), committed);
		}
	}

	/** An entry cut against the current durable facts: what the take did. */
	async #cut(entry: RecipeInboxEntry): Promise<Retained> {
		const { facts } = await this.#facts(entry.fallbackDoseG);
		const { kind, captureId } = JSON.parse(entry.core) as { kind: string; captureId?: number };
		const content = entry.content as RecipeCompletionContent | null;
		const head = { source: entry.id, completion: captureId ?? null, content, unowned: null, handle: null, physical: null };
		if (kind === 'session') {
			return { ...head, capture: JSON.parse(recipeEntrySessionCaptureJson(entry.core, JSON.stringify(facts))) as CaptureCommit };
		}
		if (kind === 'shot') {
			const handle = RecipeShotHandoff.from_entry_json(entry.core);
			this.#heldShot = handle;
			try {
				const capture = JSON.parse(handle.prepare_capture_json(JSON.stringify(facts))) as CaptureCommit;
				const physical = JSON.parse(handle.snapshot_json()).shot as Record<string, unknown>;
				return { ...head, capture, handle, physical };
			} catch (e) {
				handle.free();
				this.#heldShot = null;
				throw e;
			}
		}
		if (kind !== 'unowned') throw new Error('Unknown recipe handoff');
		// A claimless completion: the native row the ordinary take would
		// assemble, with its debit cut here and delivered in its envelope.
		const shot = JSON.parse(recipeEntryUnownedJson(entry.core)) as Record<string, unknown>;
		return { ...head, capture: null, unowned: this.#unownedDelivery(shot, content, entry.fallbackDoseG), physical: shot };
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
			present: { shotJson: rowJson, content, doseG: dose, beanId, emptied: planned?.plan.emptied === true }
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
	dispose(): void { this.#heldShot?.free(); this.#heldShot = null; }
}
