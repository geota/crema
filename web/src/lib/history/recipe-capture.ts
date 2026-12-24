import { RecipeShotHandoff, recipeEntrySessionCaptureJson, recipeEntryUnownedJson, recipeStillSaving, shotEffectsJson, type CremaBridge } from '#lib/wasm/de1_wasm.js';
import { ShotDisposition } from '#lib/core/crema-core.js';
import type { CoreOutput, DeviceRole, PickRequest, PickVerdict, RecipeFacts, RecipeRunView, RunAction, RunNow, ShotCaptureContext, ShotEffects } from '#lib/core/crema-core.js';
import type { BeanLibraryStore } from '#lib/bean/store.svelte.js';
import type { HistoryDbClient } from '#lib/history-db/client.js';
import {
	recipeInbox, recipeJournal, recipeRefused, isUnownedItem, journalSourceId, RECIPE_CAPTURE_LOCK, enterLocalRecipeWriter, runCommittedLibraryEffect, requireLocalRecipeWriterAdmission,
	ordinaryLibraryWritable, recipeBacklog, recipeCommitRows, watchRecipeChanges, whenOrdinaryLibraryWritable, withOrdinaryRecipeWriter,
	type RecipeInbox, type RecipeInboxEntry, type RecipeRefused,
	type CaptureAuthority, type CaptureCheckpoint, type CaptureCommit, type CaptureMarker, type EntryProgress, type EntryWrite,
	type LibraryEffects, type PlainCapture, type PlainPart, type UnownedDelivery
} from '#lib/history-db/recipe-capture.js';
import { restoreFrozen } from '#lib/restore/tab-safety.js';

type At = RunNow;
export type RecipeCore = Pick<CremaBridge, 'recipe_attributed_active' | 'recipe_pending_kind' | 'recipe_pending_capture' | 'recipe_pending_head_id' | 'recipe_run_view_json' |
	'recipe_open_route_json' | 'recipe_reopen_route_json' | 'recipe_refused_line' | 'recipe_waiting' | 'recipe_set_saves_failing' |
	'recipe_arm_local_outcome_json' | 'recipe_checkpoint_local_json' | 'recipe_hand_input_outcome_json' | 'recipe_action_outcome_json' | 'commit_pick_json' | 'recipe_detach_local_outcome_json' | 'recipe_keep_discard_json' |
	'recipe_head_entry_json' | 'recipe_ack_entry_json' | 'recipe_head_companion_json' | 'recipe_ack_pair_json'>;
export type RecipeHandInput = { kind: 'action'; action: RunAction } | { kind: 'reading'; role: DeviceRole; weightG: number; flowGS?: number } | { kind: 'tick' };
/** `note`: for the app's log. */
export interface RecipeHandResult { output: CoreOutput; events: unknown[]; note?: string }
/** The core's typed, expected refusal of an action (`RecipeActionError::Refused`): it changed nothing, so it is only a message. */
export interface RecipeRefusal { refused: string }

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
/** A physical completion as the core announced it: its context and fallback
 * dose, both frozen then, and the native identity of the handoff it belongs
 * to (`ShotCompleted.recipe_capture`). */
export type RecipeCompletion = { ctx: ShotCaptureContext; capture: number; content: RecipeCompletionContent; fallbackDoseG: number | null };
/** A written change. An unowned shot has no recipe capture, only its own
 * delivery; `physical` and `undo` are the shot's in the page that pulled it. */
export type KeptCapture = {
	capture: CaptureCommit | null;
	unowned: UnownedDelivery | null;
	physical: Record<string, unknown> | null;
	undo: DiscardUndo | null;
	emptied: string[];
};
/** Shows a written change: its effects beyond the row and its debit. */
export type RecipePresenter = (kept: KeptCapture) => void | Promise<void>;

type Library = Pick<BeanLibraryStore, 'recipeCaptureFacts' | 'saveRecipeCaptureEffects' | 'unownedDebitPlan' | 'takesUnownedDebit' | 'applyUnownedDebit'>;
type History = Pick<HistoryDbClient, 'once' | 'capture'>;
type Built = { id: string; handle: RecipeShotHandoff; physical: Record<string, unknown> };

const nothingKept: KeptCapture = { capture: null, unowned: null, physical: null, undo: null, emptied: [] };
const message = (e: unknown): string => (e instanceof Error ? e.message : String(e));

/**
 * The recipe app's write-behind (X66). The core answers every tap at once
 * and queues each durable change as a numbered entry; no tap waits for
 * anything here. {@link take} copies the core's entries into the inbox, the
 * crash-safe copy, and never waits on delivery. One consumer then writes the
 * inbox in order, its head only: build what it writes once and record it in
 * the entry, write it, settle its bag effects, remove it. A failure is tried
 * again by itself, and while saves fail the core refuses a new recipe and a
 * recipe's Start on the machine.
 *
 * Ordinary writers (the bean store, the history owner's writes) are fenced
 * while a change waits, in the core, here or in the inbox: this page asks
 * for the writer lock exclusively at the first one, keeps it until none is
 * left, and holds it shared otherwise.
 */
export class RecipeCaptureCoordinator {
	/** Each completion's facts and what shows it, kept for its own native identity alone. */
	#completions = new Map<number, { facts: RecipeCompletion; present: RecipePresenter; frozen: (shot: Record<string, unknown>) => void }>();
	/** What shows a commit numbered at once, by its entry's id. */
	#commits = new Map<string, RecipePresenter>();
	/** A commit numbered at once that the inbox doesn't hold yet. */
	#held: { id: string; commit: CaptureCommit } | null = null;
	/** Whether the inbox may hold an entry: set as one is stored, and by each
	 * round's own look. */
	#inInbox = false;
	/** The head's shot handle, built in this page: Undo keeps it. */
	#built: Built | null = null;
	/** After a verdict the core's run is ahead of the store's. */
	#reseed = false;

	#intake: Promise<unknown> = Promise.resolve();
	#nextTake: Promise<number> | null = null;
	#intakeFailed = false;
	/** A failed delivery: only a retry delivers again; a wake only takes in. */
	#blocked = false;
	#round: Promise<void> | null = null;
	#again = false;
	#retry = false;
	/** Failed rounds in a row, and the next try. A wake doesn't put it off. */
	#failures = 0;
	#retryTimer: ReturnType<typeof setTimeout> | null = null;
	#lastOutage: string | null = null;
	#closed = false;

	/** The recipe app's page holds shared admission while nothing waits (1c). */
	#admits = false;
	#shared: (() => void) | null = null;
	#exclusive: (() => Promise<void>) | null = null;
	#asking: { granted: Promise<void>; stop: AbortController } | null = null;
	#idleTimer: ReturnType<typeof setTimeout> | null = null;

	/** How long a round waits for this origin's other writers to finish: a
	 * short history write is waited out; longer, the round has failed, and
	 * delivery goes on as soon as the lock is granted. */
	static lockWaitMs = 2_000;
	/** How soon the idle hold, met by another writer, is asked for again. */
	static idleRetryMs = 250;
	/** The waits before a failed round is tried again; the last one repeats. */
	static retryDelaysMs = [3_000, 10_000, 30_000];

	constructor(
		private readonly core: RecipeCore,
		private readonly history: History,
		private readonly library: Library,
		private readonly inbox: RecipeInbox = recipeInbox,
		private readonly refused: RecipeRefused = recipeRefused,
		private readonly journal: Pick<typeof recipeJournal, 'read' | 'remove'> = recipeJournal
	) { requireLocalRecipeWriterAdmission(); }

	/** For the app's log: a verdict, or an outage. */
	onLog: (line: string) => void = (line) => {
		console.error('[Crema]', line);
		this.early.push(line);
	};
	/** Logged before the app was there to take it (at boot). */
	readonly early: string[] = [];
	/** Tells the person of a change history refused, in the core's words
	 * (#1323). Set before the boot delivers anything: one may be there. */
	onRefused: (line: string) => void = (line) => this.onLog(line);
	/** The app re-reads the rows a change wrote. */
	adopt: (ids: string[]) => Promise<void> = async () => {};
	/** After each round: the run may have been reopened from the store. */
	afterRound: () => void = () => {};

	get attributed(): boolean { return this.core.recipe_attributed_active(); }
	get view(): RecipeRunView | null { return JSON.parse(this.core.recipe_run_view_json()) as RecipeRunView | null; }
	/** Whether this page holds its ordinary admission now. */
	get holdingIdle(): boolean { return this.#shared !== null; }

	// ── The core's inputs: answered at once ────────────────────────────────

	/** `shotProfiles`: each Shot step's profile body by step id, frozen at arm (§3.5); a Start on a Shot step without one is refused.
	 * The core's expected refusal (a shot still settling, a recipe already running, saves that keep failing) changed nothing: it is only a message. */
	arm(at: At, recipeJson: string, arm: unknown, validation: RecipeFacts, shotProfiles: Record<string, unknown> = {}): RecipeRefusal | null {
		return this.#refusedNow(JSON.parse(this.core.recipe_arm_local_outcome_json(JSON.stringify({ at, recipe: JSON.parse(recipeJson), arm, validation, shotProfiles }))) as RecipeRefusal | null);
	}

	checkpoint(at: At): void { this.core.recipe_checkpoint_local_json(JSON.stringify({ at })); }

	/** A hand step's input, or an action there. */
	hand(at: At, input: RecipeHandInput): RecipeHandResult | RecipeRefusal {
		return JSON.parse(this.core.recipe_hand_input_outcome_json(JSON.stringify({ at, input }))) as RecipeHandResult | RecipeRefusal;
	}

	/** Any other action (§3.10): Back, Redo, Mark done, and a machine step's
	 * own, its Start included. */
	action(at: At, action: RunAction): RecipeHandResult | RecipeRefusal {
		return this.#refusedNow(JSON.parse(this.core.recipe_action_outcome_json(JSON.stringify({ at, action }))) as RecipeHandResult | RecipeRefusal);
	}

	/** Make a pick (X69): the core's gate decides it, and an allowed one has
	 * ended the run it leaves, its entry queued. Refused, nothing changed. */
	commitPick(at: At, request: PickRequest): { verdict: PickVerdict; output: CoreOutput } | RecipeRefusal {
		return JSON.parse(this.core.commit_pick_json(JSON.stringify({ request, at }))) as { verdict: PickVerdict; output: CoreOutput } | RecipeRefusal;
	}

	/** Take a shot out of the run. It edits stored rows, so the core refuses
	 * it while anything of its own waits. */
	detach(at: At, action: RunAction, shotId: string): RecipeRefusal | null {
		if (this.#held) return { refused: recipeStillSaving() };
		const result = JSON.parse(this.core.recipe_detach_local_outcome_json(JSON.stringify({ at, action, shotId }))) as CaptureCommit | RecipeRefusal;
		if ('refused' in result) return result;
		this.#hold(result);
		return null;
	}

	/** Keep a discarded shot after all, from its original handle and proof
	 * only; `present` shows it once written. Refused, with the Undo still
	 * good, while a change waits, in the inbox too: the library's facts it
	 * takes here are what its effects must still find. When the run has moved
	 * on it is a plain row (`ordinary`, once written) on the ordinary path,
	 * with no second debit. */
	keepDiscard(undo: DiscardUndo, at: At, present: RecipePresenter): { output: CoreOutput; ordinary: Promise<Record<string, unknown>> | null } | RecipeRefusal {
		if (!undo.handle) throw new Error('Discard Undo already consumed');
		if (this.waits) return { refused: recipeStillSaving() };
		let raw: string;
		try { raw = this.core.recipe_keep_discard_json(undo.handle, JSON.stringify({ at, proof: undo.proof, facts: this.library.recipeCaptureFacts() })); }
		catch (e) {
			if (message(e) === recipeStillSaving()) return { refused: message(e) };
			throw e;
		}
		undo.free();
		const result = JSON.parse(raw) as { capture: CaptureCommit | null; ordinaryRowJson: string | null; output: CoreOutput };
		if (result.capture) this.#commits.set(this.#hold(result.capture), present);
		return { output: result.output, ordinary: result.ordinaryRowJson === null ? null : this.#keepOrdinary(result.ordinaryRowJson) };
	}

	async #keepOrdinary(rowJson: string): Promise<Record<string, unknown>> {
		const row = JSON.parse(rowJson) as Record<string, unknown>;
		if (row.run != null) throw new Error('Attributed row requires its exact recipe capture');
		await this.history.capture(rowJson);
		await this.adopt([String(row.id)]);
		return row;
	}

	/** Saves that fail refuse an arm and a Start: that tap tries them at once. */
	#refusedNow<T extends object | null>(result: T): T {
		if (result && 'refused' in result && (this.#blocked || this.#intakeFailed)) this.retryNow();
		return result;
	}

	#hold(commit: CaptureCommit): string {
		const { lineage, revision } = commit.checkpoint.stamp;
		const id = `commit-${lineage}-${revision}`;
		this.#held = { id, commit };
		return id;
	}

	/** A finished shot: `present` shows it once written, `frozen` keeps it as
	 * a plain one if a restore in another tab has frozen this one. */
	completed(facts: RecipeCompletion, present: RecipePresenter, frozen: (shot: Record<string, unknown>) => void): void {
		this.#completions.set(facts.capture, { facts, present, frozen });
	}

	// ── Intake ─────────────────────────────────────────────────────────────

	/** Whether a change is only in this page's memory. */
	get holdsChanges(): boolean { return this.#held !== null || this.core.recipe_waiting() > 0; }
	/** Whether a change waits anywhere, as last seen. */
	get waits(): boolean { return this.holdsChanges || this.#inInbox; }
	#backlog(): Promise<boolean> { return recipeBacklog(() => this.journal.read(), () => this.inbox.entries(), () => this.holdsChanges); }

	/**
	 * Store every sealed entry in the inbox, oldest first, and only then let
	 * the core release it; how many. A shot is stored with the facts of its
	 * own completion; one whose completion hasn't come yet stops intake
	 * until it does. Never rejects: an outage leaves them in the core, and
	 * the next round tries again.
	 */
	take(): Promise<number> {
		return (this.#nextTake ??= this.#inIntake(async () => {
			this.#nextTake = null;
			try {
				const taken = await this.#takeAll();
				this.#intakeFailed = false;
				return taken;
			} catch (e) {
				this.#intakeFailed = true;
				this.#outage(e);
				return 0;
			}
		}));
	}

	#inIntake<T>(work: () => Promise<T>): Promise<T> {
		const next = this.#intake.then(work);
		this.#intake = next.catch(() => {});
		return next;
	}

	async #takeAll(): Promise<number> {
		let taken = 0;
		if (this.#held) {
			await this.inbox.appendCommit(this.#held.id, this.#held.commit);
			this.#inInbox = true;
			this.#held = null;
			taken++;
		}
		while (this.core.recipe_pending_kind()) {
			const capture = this.core.recipe_pending_capture() ?? null;
			const shot = capture === null ? null : this.#completions.get(capture);
			if (shot === undefined) break;
			const entry = this.core.recipe_head_entry_json(capture ?? undefined, shot ? JSON.stringify(shot.facts.ctx) : undefined);
			if (entry === 'null') break; // not sealed yet
			if (shot && restoreFrozen()) {
				// Its history is being replaced: kept for after the reload, as any shot.
				const row = plainShot(entry);
				this.core.recipe_ack_entry_json(entry);
				this.#completions.delete(capture!);
				shot.frozen(row);
				continue;
			}
			const head = { core: entry, fallbackDoseG: shot?.facts.fallbackDoseG ?? null, content: shot?.facts.content ?? null };
			// An unowned shot's checkpoint is stored with it in one write and
			// released with it: a kill keeps both or neither (#1047 R4).
			const companion = this.core.recipe_head_companion_json();
			if (companion === 'null') {
				await this.inbox.append(head);
				this.#inInbox = true;
				this.core.recipe_ack_entry_json(entry);
				taken++;
			} else {
				await this.inbox.append(head, { core: companion, fallbackDoseG: null, content: null });
				this.#inInbox = true;
				this.core.recipe_ack_pair_json(entry, companion);
				taken += 2;
			}
		}
		return taken;
	}

	#outage(e: unknown): void {
		const line = `Recipe capture outage: ${message(e)}`;
		if (line !== this.#lastOutage) this.onLog(line);
		this.#lastOutage = line;
	}

	// ── The consumer ───────────────────────────────────────────────────────

	/** After an input: store and write what it queued, if anything. */
	wake(): void {
		if (!this.holdsChanges) return;
		this.#fence();
		void this.take();
		void this.#run(false);
	}

	/** Try what waits now, not at the consumer's own next retry. */
	retryNow(): void { void this.#run(true); }

	/** One round at a time; asked for during one, another follows. */
	#run(retry: boolean): Promise<void> {
		this.#again = true;
		this.#retry ||= retry;
		return (this.#round ??= this.#rounds());
	}

	async #rounds(): Promise<void> {
		await Promise.resolve();
		while (this.#again && !this.#closed) {
			const retry = this.#retry;
			this.#again = this.#retry = false;
			await this.#oneRound(retry);
		}
		this.#round = null;
	}

	/** Intake, then delivery, until neither moves (#1040 review 3): a full
	 * inbox stores nothing, delivery makes room, and the next intake takes
	 * the head that waited. Then the core is told how saving goes. */
	async #oneRound(retry: boolean): Promise<void> {
		let deliver = !this.#blocked || retry;
		for (;;) {
			const taken = await this.take();
			let delivered = 0;
			if (deliver) {
				try {
					delivered = await this.#deliver();
					this.#blocked = false;
				} catch (e) {
					if (this.#closed) return;
					this.#blocked = true;
					deliver = false;
					this.#outage(e);
				}
			}
			if (this.#closed || !((taken || delivered) && this.holdsChanges)) break;
		}
		let reopened = true;
		if (!this.#blocked && this.#reseed) {
			try { reopened = await this.#reopenRoute(); }
			catch (e) {
				reopened = false;
				this.#outage(e);
			}
		}
		const failing = this.#blocked || this.#intakeFailed;
		// In intake's turn, so nothing is stored between the look and the note.
		const inInbox = await this.#inIntake(async () => {
			const count = await this.inbox.entries().then((list) => list.length, () => null);
			this.#inInbox = count !== 0;
			return count;
		});
		if (this.#closed) return;
		try { this.core.recipe_set_saves_failing(failing, this.core.recipe_waiting() + (this.#held ? 1 : 0) + (inInbox ?? 0)); }
		catch (e) { this.#outage(e); }
		if (!failing && reopened) {
			this.#failures = 0;
			this.#lastOutage = null;
			this.#stopRetry();
		} else if (retry || !this.#retryTimer) {
			this.#stopRetry();
			const delays = RecipeCaptureCoordinator.retryDelaysMs;
			this.#retryTimer = setTimeout(() => {
				this.#retryTimer = null;
				this.retryNow();
			}, delays[Math.min(this.#failures++, delays.length - 1)]);
		}
		if (await this.#backlog()) this.#fence();
		else await this.#admitOrdinary();
		this.afterRound();
	}

	#stopRetry(): void {
		if (this.#retryTimer) clearTimeout(this.#retryTimer);
		this.#retryTimer = null;
	}

	/** Write the inbox's entries in order, the head only each time; how
	 * many. An entry whose head the core still holds (its acknowledgement
	 * failed) waits for intake to acknowledge it: never delivered twice. */
	async #deliver(): Promise<number> {
		let delivered = 0;
		while (!this.#closed) {
			if (!this.#exclusive) {
				if (!(await this.inbox.entries()).length) break;
				await this.#own();
			}
			// Read under the lock: another tab may have written it meanwhile.
			const [entry] = await this.inbox.entries();
			if (!entry || entry.id === (this.core.recipe_pending_head_id() ?? null)) break;
			const kept = await this.#deliverHead(entry);
			await this.inbox.remove(entry.id);
			delivered++;
			await this.#present(entry, kept);
		}
		return delivered;
	}

	async #deliverHead(entry: RecipeInboxEntry): Promise<KeptCapture> {
		const fresh = !entry.progress;
		const progress = entry.progress ?? await this.#build(entry);
		if (fresh) await this.inbox.update(entry.id, progress);
		if ('unowned' in progress) return this.#landUnowned(entry, progress.unowned);
		const { commit } = progress;
		const written = await this.history.once<EntryWrite>('recipeEntryWrite', commit);
		if (written.state === 'notYet') throw new Error(written.reason);
		if (written.state === 'discarded') {
			// A history that is gone: nothing of it is kept (X66 item 8).
			this.#reseed = true;
			this.onLog('Recipe change from a history that is gone was discarded');
			this.#letBuiltGo();
			return nothingKept;
		}
		if (written.state === 'setAside') return this.#setAside(entry, commit, written.reason, written.plain);
		if (written.state === 'alreadyWritten' && fresh) {
			// Built just now, so never sent: another tab used its number for a
			// change of its own. This one's shot is kept as a plain one.
			// Asked without the number, or the store takes it for the other's.
			const { checkpoint } = commit;
			const capture = { ...commit, checkpoint: { ...checkpoint, stamp: { ...checkpoint.stamp, revision: 0 } } };
			const plain = await this.history.once<PlainCapture>('recipeCapturePlain', { tab: `recipe:${entry.id}`, seq: 1, atMs: Date.now(), capture });
			return this.#setAside(entry, commit, 'Its number was already used', plain);
		}
		const facts = this.library.recipeCaptureFacts();
		const effects = await this.history.once<LibraryEffects>('recipeEntryEffects', { commit, ...facts });
		if (effects.state === 'blocked') throw new Error(effects.reason);
		let marker = facts.marker;
		if (effects.state === 'apply') {
			this.library.saveRecipeCaptureEffects(facts, effects.marker, effects.updates);
			marker = effects.marker;
		}
		let undo: DiscardUndo | null = null;
		const built = this.#built?.id === entry.id ? this.#built : null;
		// A spent ground is acknowledged, unless the store says none landed.
		if (commit.aborted_ground && effects.state !== 'noChange') {
			if (!marker) throw new Error('Missing durable abort marker');
			await this.history.once('recipeEntryAckGround', { commit, marker });
			if (built) {
				undo = new DiscardUndo(built.handle, marker);
				this.#built = null;
			}
		}
		this.#letBuiltGo();
		return {
			capture: commit, unowned: null, physical: built?.physical ?? null, undo,
			emptied: effects.state === 'apply' ? effects.updates.filter((u) => u.emptied).map((u) => u.beanId) : []
		};
	}

	#letBuiltGo(): void {
		this.#built?.handle.free();
		this.#built = null;
	}

	/** What the head writes, built once against the library now. */
	async #build(entry: RecipeInboxEntry): Promise<EntryProgress> {
		const { kind, revision } = JSON.parse(entry.core) as { kind: string; revision?: unknown };
		if (kind === 'unowned' || entry.plain) return { unowned: this.#unownedDelivery(entry) };
		if (kind !== 'shot' && kind !== 'session') throw new Error('Unknown recipe handoff');
		const facts: Record<string, unknown> = { ...this.library.recipeCaptureFacts(), fallbackDoseG: entry.fallbackDoseG };
		// An older version's entry has no number: it takes the store's next.
		if (!revision) {
			facts.authority = await this.history.once<CaptureAuthority>('recipeCaptureAuthority');
			facts.expected = (await this.history.once<CaptureCheckpoint | null>('recipeCaptureCheckpoint'))?.stamp ?? null;
		}
		this.#letBuiltGo();
		try {
			if (kind === 'session') return { commit: JSON.parse(recipeEntrySessionCaptureJson(entry.core, JSON.stringify(facts))) as CaptureCommit };
			const handle = RecipeShotHandoff.from_entry_json(entry.core);
			this.#built = { id: entry.id, handle, physical: (JSON.parse(handle.snapshot_json()) as { shot: Record<string, unknown> }).shot };
			return { commit: JSON.parse(handle.prepare_capture_json(JSON.stringify(facts))) as CaptureCommit };
		} catch (e) {
			this.#letBuiltGo();
			// A numbered one waits: without it no later number is written.
			// One with none is set aside, its shot kept (#1187).
			if (revision) throw e;
			await this.#keepRefused(entry.id, entry, message(e), kind === 'session');
			return { unowned: kind === 'session' ? { rowJson: null, debit: null, present: {} } : this.#unownedDelivery(entry) };
		}
	}

	async #keepRefused(id: string, entry: unknown, reason: string, stateOnly: boolean): Promise<void> {
		this.onLog(`Recipe capture refused: ${reason}`);
		// Only for a report: nothing waits on it.
		await this.refused.keep({ id, at: Date.now(), reason, entry, stateOnly }).catch((e: unknown) => this.onLog(`The refused recipe capture wasn't kept: ${message(e)}`));
	}

	/** The store's definite no (#1187): the change is set aside, never
	 * deleted, and each shot it holds lands as a plain one. The store wrote
	 * their rows with its verdict; their debits follow, one by one. */
	async #setAside(entry: RecipeInboxEntry, commit: CaptureCommit, reason: string, plain: PlainCapture): Promise<KeptCapture> {
		const { parts, leftOut } = plain;
		this.#reseed = true;
		await this.#keepRefused(entry.id, commit, reason, !parts.length && !leftOut.length);
		for (const why of leftOut) this.onLog(why);
		const [first, ...then] = parts;
		const unowned: UnownedDelivery = { ...this.#ownDebit(first ?? { rowJson: null, debit: null }), present: {}, ...(then.length ? { then } : {}) };
		const physical = this.#built?.id === entry.id ? this.#built.physical : null;
		if (physical) {
			const row = unowned.rowJson === null ? null : JSON.parse(unowned.rowJson) as Record<string, unknown>;
			const own = row?.id === physical.id;
			const { debit } = unowned;
			unowned.present = this.#presentation(own ? row! : physical, (entry.content as RecipeCompletionContent | null) ?? contentOf(physical, own), commit.component_debit?.doseG ?? null,
				(own || !row) && debit !== null && debit.before > 0 && debit.remaining <= 0);
		}
		await this.inbox.update(entry.id, { unowned });
		this.#sayRefused(commit, plain);
		this.#letBuiltGo();
		return this.#landUnowned(entry, unowned);
	}

	/** Tell the person, in the core's words and once per recipe (#1323). */
	#sayRefused(commit: CaptureCommit, plain: PlainCapture): void {
		try {
			const line = this.core.recipe_refused_line(JSON.stringify({ commit, plain }));
			if (line) this.onRefused(line);
		} catch (e) { this.onLog(`Refused recipe change not shown: ${message(e)}`); }
	}

	/** A refused capture's shot with its debit, as long as its bag still
	 * stands where the debit found it; else the shot, with nothing taken. */
	#ownDebit({ rowJson, debit }: PlainPart): PlainPart {
		this.library.recipeCaptureFacts();
		if (!debit || this.library.takesUnownedDebit(debit)) return { rowJson, debit };
		this.onLog("Recipe shot saved without its bag update: the bag's weight had changed");
		return { rowJson: rowJson && JSON.stringify({ ...JSON.parse(rowJson) as object, bagDebit: 0 }), debit: null };
	}

	/** What presenting an unowned shot needs, frozen with its delivery. */
	#presentation(shot: Record<string, unknown>, content: RecipeCompletionContent, fallbackDoseG: number | null, emptied: boolean): Record<string, unknown> {
		return {
			shotJson: JSON.stringify(shot), content, emptied,
			doseG: (shot.metadata as { dose?: number | null } | undefined)?.dose ?? fallbackDoseG,
			beanId: (shot.bean as { beanId?: string | null } | null | undefined)?.beanId || null
		};
	}

	/** A shot with no recipe: its debit, then its row, each idempotent. A
	 * refused capture's other shots follow one by one, each recorded in its
	 * turn: the next one's debit starts where this one's ends. */
	async #landUnowned(entry: RecipeInboxEntry, first: UnownedDelivery): Promise<KeptCapture> {
		for (let unowned = first; ;) {
			const { debit, rowJson, present, then: [next, ...then] = [] } = unowned;
			if (debit) this.library.applyUnownedDebit(debit);
			if (rowJson !== null) await this.history.once('recipeUnownedRow', { rowJson });
			if (!next) break;
			unowned = { ...this.#ownDebit(next), present, ...(then.length ? { then } : {}) };
			await this.inbox.update(entry.id, { unowned });
		}
		return { ...nothingKept, unowned: first };
	}

	/** An unowned shot's exact delivery: its own bag debit by the core's
	 * rule, the row with its `bagDebit` (none while an aborted pull waits for
	 * its Undo), and the facts its presentation needs. */
	#unownedDelivery(entry: RecipeInboxEntry): UnownedDelivery {
		const shot = plainShot(entry.core);
		const content = (entry.content as RecipeCompletionContent | null) ?? contentOf(shot, true);
		const disposition = content.disposition ?? 'Record';
		const effects = JSON.parse(shotEffectsJson(JSON.stringify({ disposition: ShotDisposition[disposition], recordedHere: true, replay: false }))) as ShotEffects;
		const dose = (shot.metadata as { dose?: number | null } | undefined)?.dose ?? entry.fallbackDoseG;
		const beanId = (shot.bean as { beanId?: string | null } | null | undefined)?.beanId || null;
		const planned = beanId ? this.library.unownedDebitPlan(beanId, dose, effects.debit) : null;
		const row = planned?.plan.bagDebit != null ? { ...shot, bagDebit: planned.plan.bagDebit } : shot;
		return {
			rowJson: effects.record && !effects.offerUndo ? JSON.stringify(row) : null,
			debit: planned?.debit ?? null,
			present: this.#presentation(row, content, dose, planned?.plan.emptied === true)
		};
	}

	/** Show a written change. It is saved whatever happens here. */
	async #present(entry: RecipeInboxEntry, kept: KeptCapture): Promise<void> {
		const { captureId } = JSON.parse(entry.core) as { captureId?: number };
		const present = captureId === undefined ? this.#commits.get(entry.id) : this.#completions.get(captureId)?.present;
		this.#commits.delete(entry.id);
		if (captureId !== undefined) this.#completions.delete(captureId);
		try {
			const ids = kept.capture ? recipeCommitRows(kept.capture) : [kept.unowned, ...(kept.unowned?.then ?? [])]
				.flatMap((part) => (part?.rowJson ? [String((JSON.parse(part.rowJson) as { id: unknown }).id)] : []));
			if (ids.length) await this.adopt(ids);
		} catch (e) { this.onLog(`Recipe rows not read back: ${message(e)}`); }
		try {
			if (present && kept !== nothingKept) await present(kept);
			else kept.undo?.free();
		} catch (e) { this.onLog(`Recipe shot saved, but not all that follows was done: ${message(e)}`); }
	}

	/** After a verdict, open the route again from the store (X66 item 6),
	 * once nothing waits here: false until then. The last step is in
	 * intake's turn, so no change numbered on the old route is being stored
	 * meanwhile. */
	async #reopenRoute(): Promise<boolean> {
		if (this.holdsChanges || (await this.inbox.entries()).length) return false;
		await this.#own();
		const route = await this.#route();
		return this.#inIntake(async () => {
			if ((await this.inbox.entries()).length || this.#held) return false;
			if (!this.core.recipe_reopen_route_json(JSON.stringify({ ...route, at: { monoMs: Math.floor(performance.now()), wallMs: Date.now() } }))) return false;
			this.#reseed = false;
			this.onLog('Recipe route reopened from history after a change it refused');
			this.wake(); // for what the core queued on it
			return true;
		});
	}

	/** The store's identity and its last checkpoint: what the route opens from. */
	async #route(): Promise<{ authority: CaptureAuthority; checkpoint: CaptureCheckpoint | null }> {
		return {
			authority: await this.history.once<CaptureAuthority>('recipeCaptureAuthority'),
			checkpoint: await this.history.once<CaptureCheckpoint | null>('recipeCaptureCheckpoint')
		};
	}

	// ── Boot ───────────────────────────────────────────────────────────────

	/** The recipe app's boot: what an earlier page left is written first,
	 * then `migrate` (a library replacement) runs with every other writer
	 * shut out, then the route opens from the store. A failure leaves the
	 * route closed. */
	async open(at: At, migrate: () => void): Promise<void> {
		await this.deliverBacklog(migrate);
		this.core.recipe_open_route_json(JSON.stringify({ ...await this.#route(), at }));
		this.#reseed = false;
		this.#admits = true;
		watchRecipeChanges(this);
		await this.#run(false);
	}

	/** Write what a killed recipe page left, on any page's boot: no run is
	 * restored. Returns how many entries were written. */
	async deliverBacklog(migrate: () => void): Promise<number> {
		await this.#own();
		const legacy = await this.journal.read();
		if (legacy) await this.inbox.adopt(journalSourceId(legacy), isUnownedItem(legacy) ? { unowned: legacy.unowned } : { commit: legacy.capture });
		await this.journal.remove();
		const delivered = await this.#deliver();
		if ((await this.inbox.entries()).length) throw new Error('Pending local recipe handoff');
		const before = this.library.recipeCaptureFacts();
		runCommittedLibraryEffect(migrate);
		// Never a bag weight or capture marker: those belong to captures.
		if (JSON.stringify(this.library.recipeCaptureFacts()) !== JSON.stringify(before)) throw new Error('Library effect changed recipe facts');
		return delivered;
	}

	// ── The writer lock ────────────────────────────────────────────────────

	/** A non-debit library change that follows a written shot: under this
	 * page's own lock while it writes, else as any ordinary one. */
	libraryEffect(effect: () => void): void {
		if (this.#exclusive) runCommittedLibraryEffect(effect);
		else effect();
	}

	/** An ordinary library change, once nothing is being written. */
	async ordinaryLibraryEffect(effect: () => void): Promise<void> {
		while (!ordinaryLibraryWritable()) await whenOrdinaryLibraryWritable();
		this.library.recipeCaptureFacts();
		effect();
	}

	/** Shut ordinary writers out while a change waits, even one the inbox
	 * won't take: this page's at once, others as soon as the lock is asked
	 * for. Waits for nothing. */
	#fence(): void {
		if (!this.#admits || this.#closed || this.#exclusive || this.#asking) return;
		this.#own().catch(() => {}); // a round that needs the lock says why it can't
	}

	/** Hold the writer lock exclusively, until {@link #admitOrdinary}. A wait
	 * past [lockWaitMs] fails, but the request stays: once granted, delivery
	 * goes on at once. */
	async #own(): Promise<void> {
		if (this.#exclusive) return;
		if (!navigator.locks) throw new Error('Local recipe capture requires Web Locks');
		this.#shared?.();
		this.#shared = null;
		const { granted } = (this.#asking ??= this.#askForLock());
		let late = false;
		let timer: ReturnType<typeof setTimeout> | undefined;
		granted.then(() => { if (late) this.retryNow(); }, () => {});
		try {
			await Promise.race([granted, new Promise<never>((_, reject) => {
				timer = setTimeout(() => {
					late = true;
					reject(new Error('Another local writer is active'));
				}, RecipeCaptureCoordinator.lockWaitMs);
			})]);
		} finally { clearTimeout(timer); }
	}

	#askForLock(): { granted: Promise<void>; stop: AbortController } {
		const stop = new AbortController();
		const granted = new Promise<void>((resolve, reject) => {
			const gone: Promise<void> = navigator.locks.request(RECIPE_CAPTURE_LOCK, { mode: 'exclusive', signal: stop.signal }, () => {
				this.#asking = null;
				if (this.#closed) throw new Error('Crema is closing');
				const leave = enterLocalRecipeWriter();
				return new Promise<void>((over) => {
					this.#exclusive = async () => {
						this.#exclusive = null;
						leave();
						over();
						await gone;
					};
					resolve();
				});
			});
			gone.catch((e: unknown) => {
				this.#asking = null;
				reject(e as Error);
			});
		});
		return { granted, stop };
	}

	/** Nothing is left to write: ordinary writers again. Another writer met
	 * here is asked again shortly. */
	async #admitOrdinary(): Promise<void> {
		if (this.#idleTimer) clearTimeout(this.#idleTimer);
		this.#idleTimer = null;
		await this.#exclusive?.();
		if (!this.#admits || this.#shared || this.#closed || this.#asking) return;
		try {
			await new Promise<void>((resolve, reject) => {
				withOrdinaryRecipeWriter(() => this.#backlog(), () => new Promise<void>((leave) => {
					// A change came meanwhile, and asked for the lock.
					if (this.#asking) leave();
					else this.#shared = leave;
					resolve();
				})).catch(reject);
			});
		} catch {
			if (!this.#closed) this.#idleTimer = setTimeout(() => void this.#run(false), RecipeCaptureCoordinator.idleRetryMs);
		}
	}

	/** Torn down: store what the last input queued, end the round in hand,
	 * and let the lock go. What still waits is written at the next start. */
	async close(): Promise<void> {
		if (this.#closed) return;
		const last = this.holdsChanges ? this.take() : null;
		this.#closed = true;
		this.#stopRetry();
		if (this.#idleTimer) clearTimeout(this.#idleTimer);
		this.#asking?.stop.abort();
		watchRecipeChanges(null);
		await last;
		await this.#round;
		await this.#exclusive?.();
		this.#shared?.();
		this.#shared = null;
		this.#letBuiltGo();
	}
}
