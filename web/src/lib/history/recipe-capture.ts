import { RecipeShotHandoff, recipeEntrySessionCaptureJson, recipeEntryUnownedJson, recipeStillSaving, shotEffectsJson, type CremaBridge } from '#lib/wasm/de1_wasm.js';
import { ShotDisposition } from '#lib/core/crema-core.js';
import type { CoreOutput, DeviceRole, HeadlessSource, PickRequest, PickVerdict, QuickSaveRecipe, RecipeFacts, RecipeRunView, RecipeStatus, RunAction, RunNow, ShotCaptureContext, ShotEffects } from '#lib/core/crema-core.js';
import type { BeanLibraryStore } from '#lib/bean/store.svelte.js';
import type { HistoryDbClient } from '#lib/history-db/client.js';
import {
	recipeInbox, recipeJournal, recipeRefused, isUnownedItem, journalSourceId, RECIPE_CAPTURE_LOCK, enterLibraryWriter, requireLocalRecipeWriterAdmission,
	recipeBacklog, recipeCommitRows, watchRecipeChanges, withOrdinaryRecipeWriter,
	type RecipeInbox, type RecipeInboxEntry, type RecipeRefused,
	type CaptureAuthority, type CaptureCheckpoint, type CaptureCommit, type CaptureMarker, type EntryProgress,
	type DebitPlan, type EntryTaken, type PlainCapture, type PlainPart, type UnownedDelivery
} from '#lib/history-db/recipe-capture.js';
import type { BagMoves } from '#lib/history-db/protocol.js';
import type { DebitNow } from './model.js';
import { HistoryBags, isBagsNotReady, waitingDebits } from './history-bags.js';

type At = RunNow;
export type RecipeCore = Pick<CremaBridge, 'recipe_attributed_active' | 'recipe_set_local_capture' | 'panic_recoveries' | 'recipe_pending_kind' | 'recipe_pending_capture' | 'recipe_pending_head_id' | 'recipe_run_view_json' |
	'recipe_open_route_json' | 'recipe_reopen_route_json' | 'recipe_refused_line' | 'recipe_waiting' | 'recipe_set_saves_failing' |
	'recipe_arm_local_outcome_json' | 'recipe_arm_headless_json' | 'recipe_status_json' | 'recipe_checkpoint_local_json' | 'recipe_hand_input_outcome_json' | 'recipe_action_outcome_json' | 'recipe_set_steam_step_json' | 'recipe_quick_save_json' | 'recipe_done_save_json' | 'recipe_saved_json' | 'commit_pick_json' | 'recipe_detach_local_outcome_json' | 'recipe_keep_discard_json' |
	'recipe_head_entry_json' | 'recipe_ack_entry_json' | 'recipe_head_companion_json' | 'recipe_ack_pair_json'>;
export type RecipeHandInput = { kind: 'action'; action: RunAction } | { kind: 'reading'; role: DeviceRole; weightG: number; flowGS?: number } | { kind: 'tick' };
/** What a Steam step is set to for one cup (`SteamSetTo`): grams of milk or seconds. */
export type SteamSetTo = { milkG: number } | { steamS: number };
/** `note`: for the app's log. */
export interface RecipeHandResult { output: CoreOutput; events: unknown[]; note?: string }
/** The core's typed, expected refusal of an action (`RecipeActionError::Refused`): it changed nothing, so it is only a message. */
export interface RecipeRefusal { refused: string }
/** What Brew's selection gives the Shot steps of recipe `recipeId` as a start is tapped. */
export interface StartProfiles { recipeId: string; shotProfiles: Record<string, unknown> }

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

/** `row`, which takes from its bag when it lands: `doseG` when it has no dose. */
function taking(row: Record<string, unknown>, doseG: number | null): Record<string, unknown> {
	return { ...row, debitNow: { kind: 'new', doseG } satisfies DebitNow };
}

/** One shot of a refused capture. Without a row it is the aborted `ground`, unless the store charged it already. */
function plainPart({ rowJson, debit }: PlainPart, doseG: number | null, ground?: DebitPlan): PlainPart {
	if (rowJson !== null) return { rowJson: JSON.stringify(taking(JSON.parse(rowJson) as Record<string, unknown>, doseG)), debit: null };
	const take = debit && ground?.rowId ? { shotId: ground.rowId, beanId: debit.beanId, doseG: ground.doseG ?? null } : undefined;
	return { rowJson, debit: null, ...(take ? { take } : {}) };
}

/** Whether what `entry` writes can be built again from the core's own entry. */
function isBuilt(entry: RecipeInboxEntry): boolean {
	return (JSON.parse(entry.core) as { kind: string }).kind !== 'commit';
}

/** What presenting an unowned shot needs. */
type UnownedFacts = { shotJson: string; content: RecipeCompletionContent; doseG: number | null; beanId: string | null };

export class DiscardUndo {
	/** The plain row the core made of it, which it does only once: kept until
	 * it is stored. */
	plain: Record<string, unknown> | null = null;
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

type Library = Pick<BeanLibraryStore, 'recipeCaptureFacts'> & ConstructorParameters<typeof HistoryBags>[1];
type History = ConstructorParameters<typeof HistoryBags>[0];
type Built = { id: string; handle: RecipeShotHandoff; physical: Record<string, unknown> };

const nothingKept: KeptCapture = { capture: null, unowned: null, physical: null, undo: null, emptied: [] };
const message = (e: unknown): string => (e instanceof Error ? e.message : String(e));

/**
 * The recipe app's write-behind (X66). The core answers every tap at once
 * and queues each durable change as a numbered entry; no tap waits for
 * anything here. {@link take} copies the core's entries into the inbox, the
 * crash-safe copy, and never waits on delivery. One consumer then writes the
 * inbox in order, its head only: build what it writes once and record it in
 * the entry, write it, remove it. What it takes from a bag is in the write's
 * own transaction (X70, {@link HistoryBags}). A failure is tried
 * again by itself, and while saves fail the core refuses a new recipe and a
 * recipe's Start on the machine.
 *
 * The history owner's ordinary writes are fenced while a change waits, in
 * the core, here or in the inbox: this page asks for the writer lock
 * exclusively at the first one, keeps it until none is left, and holds it
 * shared otherwise. The bean library isn't: nothing here writes it (X70, D).
 */
export class RecipeCaptureCoordinator {
	/** Each completion's facts and what shows it, by the core's number for it,
	 * until its shot is in the inbox. A restarted core numbers from 1 again. */
	#completions = new Map<number, { facts: RecipeCompletion; present: RecipePresenter }>();
	/** What shows an entry once written, by the entry's id: never used twice. */
	#presenters = new Map<string, RecipePresenter>();
	/** Shots an Undo keeps that the inbox doesn't hold yet. */
	#keeping = 0;
	/** The core's restarts as last seen, and whether there was one: its run is
	 * gone, and only a reload brings it back. */
	#restarts: number;
	#restarted = false;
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
	/** This page's library writes, admitted until {@link close}. */
	#library: (() => void) | null = null;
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
		private readonly journal: Pick<typeof recipeJournal, 'read' | 'remove'> = recipeJournal,
		/** The page's own, where it has one: it outlives this. */
		private readonly pageBags: HistoryBags | null = null
	) {
		requireLocalRecipeWriterAdmission();
		this.#restarts = core.panic_recoveries();
		this.bags = pageBags ?? new HistoryBags(history, library, async () => waitingDebits(await inbox.entries()));
		if (!pageBags) this.bags.onLog = (line) => this.onLog(line);
	}

	/** The library and history.db in step. */
	readonly bags: HistoryBags;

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
	/** The recipe armed or in progress, and the last one that closed, as MQTT publishes them. */
	get status(): RecipeStatus { return JSON.parse(this.core.recipe_status_json()) as RecipeStatus; }
	get view(): RecipeRunView | null { return JSON.parse(this.core.recipe_run_view_json()) as RecipeRunView | null; }
	/** Whether this page holds its ordinary admission now. */
	get holdingIdle(): boolean { return this.#shared !== null; }

	// ── The core's inputs: answered at once ────────────────────────────────

	/** `shotProfiles`: each Shot step's profile body by step id, frozen at arm (§3.5); a Start on a Shot step without one is refused.
	 * The core's expected refusal (a shot still settling, a recipe already running, saves that keep failing) changed nothing: it is only a message.
	 * `source`: a headless one, which goes through the core's arm-only entry (§3.8). */
	arm(at: At, recipeJson: string, arm: unknown, validation: RecipeFacts, shotProfiles: Record<string, unknown> = {}, source?: HeadlessSource): RecipeRefusal | null {
		const request = { at, recipe: JSON.parse(recipeJson), arm, validation, shotProfiles };
		const answer = source == null
			? this.core.recipe_arm_local_outcome_json(JSON.stringify(request))
			: this.core.recipe_arm_headless_json(JSON.stringify({ ...request, source }));
		return this.#refusedNow(JSON.parse(answer) as RecipeRefusal | null);
	}

	checkpoint(at: At): void { this.core.recipe_checkpoint_local_json(JSON.stringify({ at })); }

	/** A hand step's input, or an action there; `picked` as {@link action}'s. */
	hand(at: At, input: RecipeHandInput, picked?: StartProfiles): RecipeHandResult | RecipeRefusal {
		return JSON.parse(this.core.recipe_hand_input_outcome_json(JSON.stringify({ at, input, picked }))) as RecipeHandResult | RecipeRefusal;
	}

	/** Any other action (§3.10): Back, Redo, Mark done, and a machine step's
	 * own, its Start included, which brings `picked`: the pick itself may
	 * still wait its turn (#1488). */
	action(at: At, action: RunAction, picked?: StartProfiles): RecipeHandResult | RecipeRefusal {
		return this.#refusedNow(JSON.parse(this.core.recipe_action_outcome_json(JSON.stringify({ at, action, picked }))) as RecipeHandResult | RecipeRefusal);
	}

	/** Set a Steam step's milk or time for this cup; `null` goes back to the recipe's (#1207). */
	setSteamStep(at: At, runId: string, stepId: string, set: SteamSetTo | null): RecipeHandResult | RecipeRefusal {
		return this.#refusedNow(JSON.parse(this.core.recipe_set_steam_step_json(JSON.stringify({ at, runId, stepId, set }))) as RecipeHandResult | RecipeRefusal);
	}

	/** Stored recipe `recipe` with this cup's values in it (#1390); null when it isn't armed here or has none to take. */
	toSave(recipe: unknown): QuickSaveRecipe | null {
		return JSON.parse(this.core.recipe_quick_save_json(JSON.stringify({ recipe }))) as QuickSaveRecipe | null;
	}

	/** Stored recipe `recipe` with what the cup that is Done was made with (#1494); null for nothing to save. */
	toSaveDone(recipe: unknown): QuickSaveRecipe | null {
		return JSON.parse(this.core.recipe_done_save_json(JSON.stringify({ recipe }))) as QuickSaveRecipe | null;
	}

	/** `recipe`, as {@link toSave} gave it, is stored; or with `undo` the one from before it is again. */
	saved(at: At, recipe: unknown, shotProfiles: Record<string, unknown>, cup: unknown, undo: boolean): RecipeHandResult | RecipeRefusal {
		return this.#refusedNow(
			JSON.parse(this.core.recipe_saved_json(JSON.stringify({ at, recipe, validation: {}, shotProfiles, cup, undo }))) as RecipeHandResult | RecipeRefusal
		);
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
	 * good, while a change waits, in the inbox too. When the run has moved
	 * on it is a plain row ({@link keepPlain}: `ordinary`, once written), and
	 * the Undo is still good if that can't be stored. Either way history
	 * knows its coffee is paid. */
	keepDiscard(undo: DiscardUndo, at: At, present: RecipePresenter): { output: CoreOutput; ordinary: Promise<Record<string, unknown>> | null } | RecipeRefusal {
		if (undo.plain) return { output: { events: [], commands: [] }, ordinary: this.#keepOrdinary(undo.plain) };
		if (!undo.handle) throw new Error('Discard Undo already consumed');
		if (this.waits) return { refused: recipeStillSaving() };
		let raw: string;
		try { raw = this.core.recipe_keep_discard_json(undo.handle, JSON.stringify({ at, proof: undo.proof, facts: this.library.recipeCaptureFacts() })); }
		catch (e) {
			if (message(e) === recipeStillSaving()) return { refused: message(e) };
			throw e;
		}
		const result = JSON.parse(raw) as { capture: CaptureCommit | null; ordinaryRowJson: string | null; output: CoreOutput };
		if (result.capture) this.#presenters.set(this.#hold(result.capture), present);
		undo.free();
		if (result.ordinaryRowJson === null) return { output: result.output, ordinary: null };
		const row = JSON.parse(result.ordinaryRowJson) as Record<string, unknown>;
		if (row.run != null) throw new Error('Attributed row requires its exact recipe capture');
		undo.plain = row;
		return { output: result.output, ordinary: this.#keepOrdinary(row) };
	}

	async #keepOrdinary(row: Record<string, unknown>): Promise<Record<string, unknown>> {
		await this.keepPlain(row, null);
		return row;
	}

	/**
	 * Keep a discarded shot as a plain row: in the inbox first, and written
	 * from there as any shot, tried at once. Resolves once written;
	 * rejects when the inbox can't take it, and then nothing has it but the
	 * caller. Its coffee is taken once, by the shot's id: the row finds what
	 * the aborted pull paid, or pays and the pull's own debit finds the row.
	 */
	async keepPlain(shot: Record<string, unknown>, doseG: number | null): Promise<KeptCapture> {
		const id = `keep-${String(shot.id)}`;
		const written = new Promise<KeptCapture>((resolve) => { this.#presenters.set(id, resolve); });
		this.#keeping++;
		this.#fence();
		try {
			await this.#inIntake(() => this.inbox.appendUnowned(id, { rowJson: JSON.stringify(taking(shot, doseG)), debit: null, present: {} }));
			this.#inInbox = true;
		} catch (e) {
			this.#presenters.delete(id);
			throw e;
		} finally {
			this.#keeping--;
			this.retryNow();
		}
		return written;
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

	/**
	 * If the core restarted after an internal error, let the new one queue
	 * its finished shots here too, each with an identity: they are stored
	 * before anything lets go of them, as before. No recipe carries on: the
	 * new core has no route and no run. What the old core held and the inbox
	 * doesn't is gone, with its number's facts.
	 */
	noticeRestart(): void {
		this.core.recipe_waiting(); // the call after the failed one replaces the core
		const restarts = this.core.panic_recoveries();
		if (restarts === this.#restarts) return;
		this.#restarts = restarts;
		this.#restarted = true;
		this.#completions.clear();
		this.core.recipe_set_local_capture(true);
	}

	/** A finished shot: `present` shows it once written. */
	completed(facts: RecipeCompletion, present: RecipePresenter): void {
		this.#completions.set(facts.capture, { facts, present });
	}

	// ── Intake ─────────────────────────────────────────────────────────────

	/** Whether a change is only in this page's memory. */
	get holdsChanges(): boolean { return this.#held !== null || this.#keeping > 0 || this.core.recipe_waiting() > 0; }
	/** Whether it stays there because the last try to store it failed. */
	get cannotStore(): boolean { return this.#intakeFailed && this.holdsChanges; }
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
			const head = { core: entry, fallbackDoseG: shot?.facts.fallbackDoseG ?? null, content: shot?.facts.content ?? null };
			// An unowned shot's checkpoint is stored with it in one write and
			// released with it: a kill keeps both or neither (#1047 R4).
			const companion = this.core.recipe_head_companion_json();
			if (shot) this.#presenters.set((JSON.parse(entry) as { id: string }).id, shot.present);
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
			if (capture !== null) this.#completions.delete(capture); // its own: another core's head isn't acknowledged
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
			// The weights are safe in history; a copy that fails is made up for later.
			await this.bags.copy().catch((e: unknown) => this.onLog(`Bags not copied: ${message(e)}`));
			await this.inbox.remove(entry.id);
			delivered++;
			await this.#present(entry, kept);
		}
		return delivered;
	}

	async #deliverHead(entry: RecipeInboxEntry): Promise<KeptCapture> {
		// Bags the library got or lost since: a shot may take from one.
		await this.bags.agreed(() => this.bags.tell());
		const fresh = !entry.progress;
		let progress = entry.progress ?? await this.#build(entry);
		if (fresh) await this.inbox.update(entry.id, progress);
		let taken: EntryTaken;
		for (let tries = 0; ; tries++) {
			if ('unowned' in progress) return this.#landUnowned(progress.unowned);
			const take = () => this.history.once<EntryTaken>('recipeEntryTake', (progress as { commit: CaptureCommit }).commit);
			taken = await take();
			if (taken.state === 'done' && taken.write.state === 'notYet') {
				// What it answers too where history was opened again since the two agreed.
				await this.bags.reconcile();
				taken = await take();
			}
			if (taken.state === 'done') break;
			// Worked out from another weight: nothing was written. With the
			// weights as they are, build it again, its Undo's handle too.
			if (!isBuilt(entry) || tries >= 5) throw new Error('A recipe change no longer fits its bag');
			await this.bags.copy();
			progress = await this.#build(entry);
			await this.inbox.update(entry.id, progress);
		}
		const { commit } = progress;
		const { write: written, ground, bags } = taken;
		if (written.state === 'notYet') throw new Error(written.reason);
		if (written.state === 'discarded') {
			// A history that is gone: nothing of it is kept (X66 item 8).
			this.#reseed = true;
			this.onLog('Recipe change from a history that is gone was discarded');
			this.#letBuiltGo();
			return nothingKept;
		}
		if (written.state === 'setAside') return this.#setAside(entry, commit, written.reason, written.plain, bags.emptied);
		if (written.state === 'alreadyWritten' && fresh) {
			// Built just now, so never sent: another tab used its number for a
			// change of its own. This one's shot is kept as a plain one.
			// Asked without the number, or the store takes it for the other's.
			const { checkpoint } = commit;
			const capture = { ...commit, checkpoint: { ...checkpoint, stamp: { ...checkpoint.stamp, revision: 0 } } };
			const plain = await this.history.once<PlainCapture>('recipeCapturePlain', { tab: `recipe:${entry.id}`, seq: 1, atMs: Date.now(), capture });
			return this.#setAside(entry, commit, 'Its number was already used', plain);
		}
		let undo: DiscardUndo | null = null;
		const built = this.#built?.id === entry.id ? this.#built : null;
		if (ground && built) {
			undo = new DiscardUndo(built.handle, ground);
			this.#built = null;
		}
		this.#letBuiltGo();
		return { capture: commit, unowned: null, physical: built?.physical ?? null, undo, emptied: bags.emptied };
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
	 * deleted, and each shot it holds lands as a plain one, taking from its
	 * bag. With the store's own verdict they have already. */
	async #setAside(entry: RecipeInboxEntry, commit: CaptureCommit, reason: string, plain: PlainCapture, emptied: string[] = []): Promise<KeptCapture> {
		const { parts, leftOut } = plain;
		this.#reseed = true;
		await this.#keepRefused(entry.id, commit, reason, !parts.length && !leftOut.length);
		for (const why of leftOut) this.onLog(why);
		const doseG = commit.component_debit?.doseG ?? null;
		const [first = { rowJson: null, debit: null }, ...then] = parts.map((part) => plainPart(part, doseG, commit.aborted_ground?.plan));
		const unowned: UnownedDelivery = { ...first, present: {}, ...(then.length ? { then } : {}) };
		const physical = this.#built?.id === entry.id ? this.#built.physical : null;
		if (physical) {
			const row = unowned.rowJson === null ? null : JSON.parse(unowned.rowJson) as Record<string, unknown>;
			const own = row?.id === physical.id;
			unowned.present = this.#presentation(own ? row! : physical, (entry.content as RecipeCompletionContent | null) ?? contentOf(physical, own), doseG);
		}
		await this.inbox.update(entry.id, { unowned });
		this.#sayRefused(commit, plain);
		this.#letBuiltGo();
		const kept = await this.#landUnowned(unowned);
		return { ...kept, emptied: [...emptied, ...kept.emptied] };
	}

	/** Tell the person, in the core's words and once per recipe (#1323). */
	#sayRefused(commit: CaptureCommit, plain: PlainCapture): void {
		try {
			const line = this.core.recipe_refused_line(JSON.stringify({ commit, plain }));
			if (line) this.onRefused(line);
		} catch (e) { this.onLog(`Refused recipe change not shown: ${message(e)}`); }
	}

	/** What presenting an unowned shot needs, frozen with its delivery. */
	#presentation(shot: Record<string, unknown>, content: RecipeCompletionContent, fallbackDoseG: number | null): UnownedFacts {
		return {
			shotJson: JSON.stringify(shot), content,
			doseG: (shot.metadata as { dose?: number | null } | undefined)?.dose ?? fallbackDoseG,
			beanId: (shot.bean as { beanId?: string | null } | null | undefined)?.beanId || null
		};
	}

	/** Shots with no recipe, one by one: each row takes in its own write, and
	 * an aborted pull, with no row until its Undo, leaves a receipt. Each is
	 * charged once, however often it is sent. */
	async #landUnowned(unowned: UnownedDelivery): Promise<KeptCapture> {
		const emptied: string[] = [];
		for (const { rowJson, take } of [unowned, ...(unowned.then ?? [])]) {
			// An older version's row says nothing of its bag. History knows what it paid.
			const row = rowJson === null ? null : JSON.parse(rowJson) as Record<string, unknown>;
			const moves = row
				? await this.bags.agreed(() => this.history.once<BagMoves>('recipeUnownedRow', { rowJson: JSON.stringify(row.debitNow ? row : taking(row, null)) }))
				: take && await this.bags.agreed(() => this.history.once<BagMoves>('recipeUnownedDebit', take));
			if (moves) emptied.push(...moves.emptied);
		}
		return { ...nothingKept, unowned, emptied };
	}

	/** An unowned shot's exact delivery: the row that takes from its bag, or
	 * while an aborted pull waits for its Undo what it took, and the facts its
	 * presentation needs. */
	#unownedDelivery(entry: RecipeInboxEntry): UnownedDelivery {
		const shot = plainShot(entry.core);
		const content = (entry.content as RecipeCompletionContent | null) ?? contentOf(shot, true);
		const disposition = content.disposition ?? 'Record';
		const effects = JSON.parse(shotEffectsJson(JSON.stringify({ disposition: ShotDisposition[disposition], recordedHere: true, replay: false }))) as ShotEffects;
		const present = this.#presentation(shot, content, entry.fallbackDoseG);
		const { beanId, doseG } = present;
		const kept = effects.record && !effects.offerUndo;
		return {
			rowJson: kept ? JSON.stringify(effects.debit ? taking(shot, entry.fallbackDoseG) : shot) : null,
			debit: null,
			...(!kept && effects.debit ? { take: { shotId: String(shot.id), beanId, doseG } } : {}),
			present
		};
	}

	/** Show a written change. It is saved whatever happens here. */
	async #present(entry: RecipeInboxEntry, kept: KeptCapture): Promise<void> {
		const present = this.#presenters.get(entry.id);
		this.#presenters.delete(entry.id);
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
	 * meanwhile. Never on a restarted core: it would carry the run on
	 * without the person's settings, which only a reload brings back. */
	async #reopenRoute(): Promise<boolean> {
		this.noticeRestart();
		if (this.#restarted) return true;
		if (this.holdsChanges || (await this.inbox.entries()).length) return false;
		await this.#own();
		const route = await this.#route();
		return this.#inIntake(async () => {
			if ((await this.inbox.entries()).length || this.#held) return false;
			this.noticeRestart();
			if (this.#restarted) return true;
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
		await this.#openRoute(await this.#route(), at);
	}

	/** {@link open} where the history's opener has just written what waited,
	 * and migrated. `within`: the route's facts, or `late` once the page has
	 * waited long enough; nothing has changed in the core then. */
	async openRecovered(at: () => At, within: <T>(work: Promise<T>, late: null) => Promise<T | null>): Promise<void> {
		const route = await within(this.#own().then(() => this.#route()), null);
		if (!route) throw new Error('The history did not answer in time');
		// The route is open: the recipe app starts, whatever the first round waits for.
		await within(this.#openRoute(route, at()), null);
	}

	/** The core's route, and with it this page's admission: nothing here fails once the core has it. */
	#openRoute(route: { authority: CaptureAuthority; checkpoint: CaptureCheckpoint | null }, at: At): Promise<void> {
		this.core.recipe_open_route_json(JSON.stringify({ ...route, at }));
		this.#reseed = false;
		this.#admits = true;
		this.#library ??= enterLibraryWriter();
		watchRecipeChanges(this);
		return this.#run(false);
	}

	/** Write what a killed recipe page left, on any page's boot: no run is
	 * restored. Returns how many entries were written. */
	async deliverBacklog(migrate: () => void): Promise<number> {
		await this.#own();
		const legacy = await this.journal.read();
		if (legacy) await this.inbox.adopt(journalSourceId(legacy), isUnownedItem(legacy) ? { unowned: legacy.unowned } : { commit: legacy.capture });
		// Before anything takes, and with what that version left half done: its
		// journal is the inbox's head by now.
		await this.bags.reconcile();
		await this.journal.remove();
		const delivered = await this.#deliver();
		if ((await this.inbox.entries()).length) throw new Error('Pending local recipe handoff');
		const before = this.library.recipeCaptureFacts();
		migrate();
		// Never a bag weight or capture marker: those belong to captures.
		if (JSON.stringify(this.library.recipeCaptureFacts()) !== JSON.stringify(before)) throw new Error('Library effect changed recipe facts');
		return delivered;
	}

	// ── The writer lock ────────────────────────────────────────────────────

	/** Shut the history owner's ordinary writes out while a change waits, even
	 * one the inbox won't take. Waits for nothing. */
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
				const leave = enterLibraryWriter();
				return new Promise<void>((over) => {
					this.#exclusive = async () => {
						this.#exclusive = null;
						leave();
						over();
						await gone;
						// What history refused while this held the lock (`recipeBusy`).
						this.history.resendWrites?.();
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
		this.#library?.();
		this.#library = null;
		if (!this.pageBags) this.bags.close();
		this.#letBuiltGo();
	}
}
