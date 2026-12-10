import type { CremaBridge, RecipeShotHandoff } from '#lib/wasm/de1_wasm.js';
import { RunActionKind } from '#lib/core/crema-core.js';
import type { CoreOutput, DeviceRole, RecipeFacts, RecipeRunView, RunAction, RunNow, ShotCaptureContext } from '#lib/core/crema-core.js';
import type { BeanLibraryStore } from '#lib/bean/store.svelte.js';
import type { HistoryDbClient } from '#lib/history-db/client.js';
import {
	recipeJournal, RECIPE_CAPTURE_LOCK, enterLocalRecipeWriter, runCommittedLibraryEffect, requireLocalRecipeWriterAdmission, withOrdinaryRecipeWriter, type CaptureAuthority, type CaptureCheckpoint,
	type CaptureCommit, type CaptureGroupEvidence, type CaptureItem, type CaptureMarker, type CaptureRevision, type Delivery, type LibraryEffects, type LocalFacts, type BagUpdate
} from '#lib/history-db/recipe-capture.js';

type At = RunNow;
// Nested captures can arrive via serde's Value map (sorted object keys),
// whereas the checkpoint RPC serializes a struct. Compare identity fields.
function sameRevision(a: CaptureRevision | null, b: CaptureRevision | null): boolean {
	return a === null || b === null ? a === b : a.lineage === b.lineage && a.revision === b.revision &&
		a.authority.generation === b.authority.generation && a.authority.epoch === b.authority.epoch;
}
export type RecipeCore = Pick<CremaBridge, 'recipe_attributed_active' | 'recipe_pending_kind' | 'recipe_pending_capture' | 'recipe_run_view_json' |
	'recipe_arm_local_json' | 'recipe_checkpoint_local_json' | 'recipe_resume_local_json' | 'recipe_take_shot_json' |
	'recipe_take_session_json' | 'recipe_hand_input_json' | 'recipe_runner_action_json' | 'recipe_detach_local_json' | 'recipe_keep_discard_json'>;
/** The core's refusal of a terminal transition that needs group evidence
 * (`GROUP_EVIDENCE_REQUIRED` in recipe_session.rs). */
const GROUP_EVIDENCE_REQUIRED = 'Exact durable linked group evidence is required';
export type RecipeHandInput = { kind: 'action'; action: RunAction } | { kind: 'reading'; role: DeviceRole; weightG: number; flowGS?: number } | { kind: 'tick' };
export interface RecipeHandResult { capture: CaptureCommit | null; output: CoreOutput; events: unknown[] };

export class DiscardUndo {
	constructor(public handle: RecipeShotHandoff | null, readonly proof: CaptureMarker) {}
	free(): void { this.handle?.free(); this.handle = null; }
}
/** A physical completion as the core announced it: its context and the native
 * identity of the handoff it belongs to (`ShotCompleted.recipe_capture`). */
export type RecipeCompletion = { ctx: ShotCaptureContext; capture: number | null };
export type KeptCapture = { capture: CaptureCommit; physical: Record<string, unknown> | null; undo: DiscardUndo | null; emptied: string[] };
type Acknowledged = { marker: CaptureMarker | null; updates: BagUpdate[] };

type Journal = typeof recipeJournal;
type Library = Pick<BeanLibraryStore, 'recipeCaptureFacts' | 'saveRecipeCaptureEffects'>;
type History = Pick<HistoryDbClient, 'once' | 'capture'>;

type PreparedInput<T> = { capture: CaptureCommit | null; output: T | Promise<T> };

export interface RecipeCaptureLease {
	libraryEffect(effect: () => void): void;
	exclusiveLibraryEffect(effect: () => void): Promise<void>;
	stageOrdinary(rowJson: string): void;
	recover(): Promise<CaptureMarker | null>;
	retry(): Promise<void>;
	resume(at: At, fallbackDoseG: number | null): Promise<void>;
	input<T>(fallbackDoseG: number | null, perform: (facts: LocalFacts) => PreparedInput<T> | Promise<PreparedInput<T>>): Promise<T>;
	drain(completion: RecipeCompletion | null, fallbackDoseG: number | null, committed: (capture: KeptCapture) => void | Promise<void>): Promise<void>;
	keepDiscard(undo: DiscardUndo, at: At, fallbackDoseG: number | null): Promise<{ capture: CaptureCommit | null; ordinaryRowJson: string | null; output: unknown }>;
}

/**
 * Local-only ordered recipe persistence. Not activated by the legacy shot path.
 * All competing input, ordinary history writes and library writers must share
 * the exclusive writer lease before activation. Never use the generic write
 * outbox or its row-only fallback for these captures.
 */
export class RecipeCaptureCoordinator {
	#staged: { item: CaptureItem; durable: boolean } | null = null;
	#heldShot: RecipeShotHandoff | null = null;
	#halted = false;
	#known: CaptureRevision | null = null;
	#ordinaryPending: string | null = null;
	#ordinaryFlight: Promise<unknown> | null = null;
	#postCommitEffect = false;

	constructor(
		private readonly core: RecipeCore,
		private readonly history: History,
		private readonly library: Library,
		private readonly journal: Journal = recipeJournal
	) { requireLocalRecipeWriterAdmission(); }

	get attributed(): boolean { return this.core.recipe_attributed_active(); }
	get view(): RecipeRunView | null { return JSON.parse(this.core.recipe_run_view_json()) as RecipeRunView | null; }

	async arm(lease: RecipeCaptureLease, at: At, recipeJson: string, arm: unknown, validation: RecipeFacts, fallbackDoseG: number | null): Promise<CaptureCommit> {
		return lease.input(fallbackDoseG, (facts) => {
			const capture = JSON.parse(this.core.recipe_arm_local_json(JSON.stringify({ facts, at, recipe: JSON.parse(recipeJson), arm, validation }))) as CaptureCommit;
			return { capture, output: capture };
		});
	}

	async checkpoint(lease: RecipeCaptureLease, at: At, fallbackDoseG: number | null): Promise<void> {
		await lease.input(fallbackDoseG, (facts) => ({ capture: JSON.parse(this.core.recipe_checkpoint_local_json(JSON.stringify({ facts, at }))), output: null }));
	}

	/** A hand input that closes a shot-step recipe with no positive owner
	 * (a Redo whose replacement was lost) is refused, unchanged, until it
	 * carries this cut's group proof: fetch it then, inside the same lease. */
	async hand(lease: RecipeCaptureLease, at: At, input: RecipeHandInput, fallbackDoseG: number | null): Promise<RecipeHandResult> {
		return lease.input(fallbackDoseG, async (facts) => {
			const send = (groupEvidence: CaptureGroupEvidence | null) =>
				JSON.parse(this.core.recipe_hand_input_json(JSON.stringify({ facts, at, input, groupEvidence }))) as RecipeHandResult;
			let result: RecipeHandResult;
			try {
				result = send(null);
			} catch (e) {
				if ((e instanceof Error ? e.message : String(e)) !== GROUP_EVIDENCE_REQUIRED) throw e;
				result = send(await this.history.once<CaptureGroupEvidence | null>('recipeCaptureGroupEvidence'));
			}
			return { capture: result.capture, output: result };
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
					if (this.#halted || this.#staged || this.#ordinaryPending || this.#heldShot || this.core.recipe_pending_kind() || await this.journal.read()) {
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
		const item = await this.journal.read();
		if (!item) {
			if (this.#staged) throw new Error(this.#staged.durable ? 'Durable local recipe journal retired; reload' : 'Local recipe capture not yet durable');
			return null;
		}
		if (this.#staged) {
			if (JSON.stringify(item) !== JSON.stringify(this.#staged.item)) throw new Error('Local recipe journal changed; reload');
			this.#staged.durable = true;
		}
		return (await this.#deliver(item)).marker;
	}

	async #deliver(item: CaptureItem): Promise<Acknowledged> {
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

	/** Seal the exact payload once. Retrying must never call the core again. */
	async #commit(capture: CaptureCommit): Promise<Acknowledged> {
		if (this.#staged) throw new Error('Local recipe capture unresolved');
		const item = { tab: `recipe:${crypto.randomUUID()}`, seq: 1, atMs: Date.now(), capture };
		this.#staged = { item, durable: false };
		await this.journal.save(item);
		this.#staged.durable = true;
		const acknowledged = await this.#deliver(item);
		this.#known = capture.checkpoint.stamp;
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
		if (staged && !await this.journal.read()) {
			// A known-durable item may have been completed and retired by another
			// coordinator. Never recreate it, even if the receipt still matches.
			if (staged.durable) throw new Error('Durable local recipe journal retired; reload');
			// The original save's acknowledgement was uncertain. Only the Rust
			// authority's exact Ready proof (epoch, predecessor, RPC identity)
			// permits publishing this still-uncommitted item for the first time.
			const delivery = await this.history.once<Delivery>('recipeCaptureDelivery', staged.item);
			if (delivery.state !== 'ready') throw new Error('Local recipe capture predecessor changed; reload');
			await this.journal.save(staged.item);
			staged.durable = true;
		}
		await this.#recover();
		// If an actual core handle is still retained, never silently accept
		// another input: the caller must resolve its physical handoff first.
	}

	/** Before starting a new core input. Restores only the authority checkpoint. */
	async #resume(at: At, fallbackDoseG: number | null): Promise<void> {
		await this.#recover();
		if (this.#halted || this.#ordinaryPending || this.#heldShot || this.core.recipe_pending_kind()) throw new Error('Pending local recipe handoff');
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
		if (this.#halted || this.#ordinaryPending || this.#heldShot || this.core.recipe_pending_kind()) throw new Error('Pending local recipe handoff');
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

	/** The real FIFO: take the typed head, retain the original physical handle. */
	async #drain(completion: RecipeCompletion | null, fallbackDoseG: number | null, committed: (capture: KeptCapture) => void | Promise<void>): Promise<void> {
		await this.#recover();
		if (this.#halted || this.#ordinaryPending || this.#heldShot) throw new Error('Pending local recipe handoff');
		while (this.core.recipe_pending_kind()) {
			const { facts } = await this.#facts(fallbackDoseG);
			try {
				if (this.core.recipe_pending_kind() === 'session') {
					const capture = JSON.parse(this.core.recipe_take_session_json(JSON.stringify(facts))) as CaptureCommit;
					const { updates } = await this.#commit(capture);
					await this.#afterCommit({ capture, physical: null, undo: null, emptied: updates.filter((u) => u.emptied).map((u) => u.beanId) }, committed);
				} else if (this.core.recipe_pending_kind() === 'shot') {
					// Only the completion the core stamped with this head's identity
					// may consume it; any other context fails closed.
					const head = this.core.recipe_pending_capture();
					if (!completion || completion.capture === null || head !== completion.capture) {
						throw new Error('Physical recipe handoff has no matching completion event');
					}
					const handle = this.core.recipe_take_shot_json(head, JSON.stringify(completion.ctx));
					if (!handle) throw new Error('Missing physical recipe handoff');
					this.#heldShot = handle;
					const capture = JSON.parse(handle.prepare_capture_json(JSON.stringify(facts))) as CaptureCommit;
					const physical = JSON.parse(handle.snapshot_json()).shot as Record<string, unknown>;
					const { marker: proof, updates } = await this.#commit(capture);
					if (capture.aborted_ground && !proof) throw new Error('Missing acknowledged abort proof');
					const undo = capture.aborted_ground && proof ? new DiscardUndo(handle, proof) : null;
					if (!undo) { handle.free(); this.#heldShot = null; }
					await this.#afterCommit({ capture, physical, undo, emptied: updates.filter((u) => u.emptied).map((u) => u.beanId) }, committed);
					this.#heldShot = null;
				} else {
					// 'unowned' (a claimless recordable completion queued behind an
					// earlier handoff) needs a shell that drains asynchronously,
					// as Android does. This page drains every input before the
					// next, and a failed drain halts it, so it never reaches one.
					throw new Error('Unknown recipe handoff');
				}
			} catch (e) {
				this.#halted = true;
				throw e;
			}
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
