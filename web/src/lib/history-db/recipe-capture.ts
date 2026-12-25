import type { BagDebit, BagMoves } from './protocol.js';

/** Local-only wire contracts: row bodies and capture plans are produced by Rust. */
export interface CaptureAuthority { generation: number; epoch: string }
export interface CaptureRevision { authority: CaptureAuthority; lineage: string; revision: number }
export interface CaptureCheckpoint { stamp: CaptureRevision; openRun: unknown; sessionJson: string }
export interface CaptureMarker { stamp: CaptureRevision; fingerprint: number[] }
export interface BagWeight { remaining: number; bagSize: number }
export interface CaptureBag { beanId: string; weight: BagWeight }
export interface BagUpdate { beanId: string; before: BagWeight; remaining: number; emptied: boolean }
export interface LibraryFacts { marker: CaptureMarker | null; bags: CaptureBag[] }
/** What a commit's shot takes from its bag, worked out against `bag`. */
export interface DebitPlan { rowId?: string; bag?: CaptureBag | null; doseG?: number | null; debit?: { remaining?: number | null } }
export interface CaptureCommit {
	checkpoint: CaptureCheckpoint;
	rows: { row_json: string }[];
	closed_run_json?: string | null;
	replaced_shots?: unknown[];
	released_shots?: { owner: { id: string } }[];
	brew_debit?: DebitPlan | null;
	component_debit?: DebitPlan | null;
	aborted_ground?: { plan: DebitPlan; shotJson?: string } | null;
	prior_abort?: unknown;
	session_only?: boolean;
}
/** The history rows `commit` writes or changes, by id. */
export function recipeCommitRows(commit: CaptureCommit): string[] {
	return [...new Set([...commit.rows.map((r) => String((JSON.parse(r.row_json) as { id: unknown }).id)),
		...(commit.released_shots ?? []).map((r) => r.owner.id)])];
}
/** An older version's journal item. */
export interface CaptureItem { tab: string; seq: number; atMs: number; capture: CaptureCommit }
/** An unowned shot's exact bag update: the bag was at `before` when frozen. */
export interface UnownedDebit { beanId: string; before: number; remaining: number }
/**
 * An unowned (claimless) shot's frozen delivery: the exact native row with
 * its `bagDebit` (`null` when the shot isn't kept as a row, an aborted
 * pull's until its Undo), the exact bag update, and the shell's own
 * presentation facts. Android's `android-unowned:` envelope. `then`: the
 * refused capture's other shots (#1187), delivered one by one after it.
 */
export interface UnownedDelivery extends PlainPart { present: Record<string, unknown>; then?: PlainPart[] }
/** `debit`: an older version's, charged by the reconcile. `take`: what a shot
 * with no row takes; a row says so itself (`debitNow`). */
export interface PlainPart { rowJson: string | null; debit: UnownedDebit | null; take?: BagDebit }
export interface UnownedItem { tab: string; seq: number; atMs: number; unowned: UnownedDelivery }
/** The journal holds one envelope of either kind. */
export type RecipeJournalItem = CaptureItem | UnownedItem;
export const UNOWNED_JOURNAL_TAB = 'unowned:';
export function isUnownedItem(item: RecipeJournalItem): item is UnownedItem {
	return item.tab.startsWith(UNOWNED_JOURNAL_TAB) && 'unowned' in item;
}
/** The store's answer to one numbered entry (`write_recipe_entry`): `setAside`
 * and `discarded` are verdicts, `notYet` a retry. */
export type EntryWrite = { state: 'written' | 'alreadyWritten' | 'discarded' } | { state: 'notYet'; reason: string } |
	{ state: 'setAside'; reason: string; plain: PlainCapture };
/** The answer where history.db holds the bags (X70): the entry took from them
 * in its own transaction. `planAgain`: its plan was worked out from another
 * weight; nothing was written. `ground`: an aborted pull's proof, for its Undo. */
export type EntryTaken = { state: 'done'; write: EntryWrite; ground: CaptureMarker | null; bags: BagMoves } |
	{ state: 'planAgain'; bags: CaptureBag[] };
/** A capture's shots with no recipe, and why any was left out. */
/** `shotLost`: one of its new shots could not be kept. */
export interface PlainCapture { parts: PlainPart[]; leftOut: string[]; shotLost?: boolean }
export type LibraryEffects = { state: 'noChange' | 'alreadyApplied' } |
	{ state: 'apply'; marker: CaptureMarker; updates: BagUpdate[] } |
	{ state: 'blocked'; reason: string };

/** The one-item journal of the versions before X66. Boot moves what they left
 * into the inbox ([RecipeCaptureCoordinator]); nothing writes it now. */
export const RECIPE_JOURNAL_NAME = 'crema-recipe-capture.v1.json';
export const RECIPE_CAPTURE_LOCK = 'crema-recipe-local-writer';

/** Only absence is recoverable as no entry. Malformed/unreadable data blocks. */
export async function readRecipeJournal(): Promise<RecipeJournalItem | null> {
	const root = await navigator.storage.getDirectory();
	let handle: FileSystemFileHandle;
	try {
		handle = await root.getFileHandle(RECIPE_JOURNAL_NAME);
	} catch (e) {
		if ((e as DOMException)?.name === 'NotFoundError') return null;
		throw e;
	}
	const text = await (await handle.getFile()).text();
	// Created, but its writer died before the atomic close: never durable.
	if (text === '') return null;
	const item = JSON.parse(text) as RecipeJournalItem;
	if (!item || typeof item.tab !== 'string' || !item.tab || !Number.isSafeInteger(item.seq) || item.seq < 1 ||
		!Number.isSafeInteger(item.atMs) || !validPayload(item)) throw new Error('Invalid local recipe journal');
	return item;
}

function validPayload(item: RecipeJournalItem): boolean {
	if (!isUnownedItem(item)) return !!(item as Partial<CaptureItem>).capture?.checkpoint?.stamp;
	const { rowJson, debit } = item.unowned ?? {};
	return (rowJson === null || typeof rowJson === 'string') && (debit === null || (typeof debit === 'object' && typeof debit.beanId === 'string'));
}

/** The OPFS writable stream replaces the old file only on successful close. */
async function writeWhole(name: string, text: string): Promise<void> {
	const root = await navigator.storage.getDirectory();
	const writer = await (await root.getFileHandle(name, { create: true })).createWritable();
	try {
		await writer.write(text);
		await writer.close();
	} catch (e) {
		await writer.abort().catch(() => {});
		throw e;
	}
}

/** A whole OPFS text file; absent reads as `null`. */
const opfsFile = (name: string): InboxFile => ({
	async read() {
		const root = await navigator.storage.getDirectory();
		try { return await (await (await root.getFileHandle(name)).getFile()).text(); }
		catch (e) {
			if ((e as DOMException)?.name === 'NotFoundError') return null;
			throw e;
		}
	},
	write(text) {
		if (writesStopped) return Promise.reject(new Error('Crema is being erased'));
		const write = writeWhole(name, text);
		const flight = write.catch(() => {}).finally(() => { writesInFlight.delete(flight); });
		writesInFlight.add(flight);
		return write;
	}
});

let writesStopped = false;
const writesInFlight = new Set<Promise<void>>();
/** An erase: refuse later inbox writes, and wait for the ones in flight, so
 * nothing puts a change back once its file is removed (X66). */
export async function stopRecipeWrites(): Promise<void> {
	writesStopped = true;
	await Promise.all(writesInFlight);
}
/** Test seam: writes go again. */
export function resumeRecipeWritesForTest(): void { writesStopped = false; }

export const recipeJournal = {
	read: readRecipeJournal,
	async remove(): Promise<void> {
		try { await (await navigator.storage.getDirectory()).removeEntry(RECIPE_JOURNAL_NAME); }
		catch (e) { if ((e as DOMException)?.name !== 'NotFoundError') throw e; }
	}
};

export const RECIPE_REFUSED_NAME = 'crema-recipe-refused.v1.json';
/** An entry history refused, kept as it was, for a report. */
export interface RefusedEntry { id: string; at: number; reason: string; entry: unknown; stateOnly: boolean }
export type RecipeRefused = ReturnType<typeof createRecipeRefused>;

/** How many refused entries are kept. */
export const RECIPE_REFUSED_LIMIT = 20;

/** The entries set aside (#1187): nothing reads them back or waits on them.
 * Past [RECIPE_REFUSED_LIMIT] the oldest one goes, first of those that held
 * only the session's state: a refused state can be refused again at every
 * cup change. */
export function createRecipeRefused(file: InboxFile) {
	const entries = async (): Promise<RefusedEntry[]> => {
		const text = await file.read();
		try {
			const list = text ? (JSON.parse(text) as unknown) : [];
			return Array.isArray(list) ? (list as RefusedEntry[]) : [];
		} catch { return []; }
	};
	return {
		entries,
		async keep(entry: RefusedEntry): Promise<void> {
			const rest = (await entries()).filter((e) => e.id !== entry.id);
			while (rest.length >= RECIPE_REFUSED_LIMIT) rest.splice(Math.max(rest.findIndex((e) => e.stateOnly), 0), 1);
			await file.write(JSON.stringify([...rest, entry]));
		}
	};
}

/** What delivery made of an entry, recorded before it is written: a kill
 * then writes that same thing again, never a second one. */
export type EntryProgress = { commit: CaptureCommit } | { unowned: UnownedDelivery };
/**
 * One change taken from the core's FIFO, stored before the core lets it go
 * (`recipe_ack_entry_json`). `core` is the core's exact entry; `fallbackDoseG`
 * and `content` are what the shell froze at a shot's completion. `id` is the
 * head's native identity (the core entry's own `id`), so storing a head the
 * inbox already holds is a no-op. Delivery never takes an entry whose head
 * the core still holds. `plain`: a shot an older version kept without its
 * recipe (#1187).
 */
export interface RecipeInboxEntry { id: string; seq: number; core: string; fallbackDoseG: number | null; content: Record<string, unknown> | null; plain?: true; progress?: EntryProgress }
/** Past this many undelivered changes intake stops: a capture outage. */
export const RECIPE_INBOX_CAPACITY = 64;
export const RECIPE_INBOX_NAME = 'crema-recipe-inbox.v1.json';
/** The inbox file: absent reads as `null`. A write replaces it whole. */
export interface InboxFile { read(): Promise<string | null>; write(text: string): Promise<void> }
export type RecipeInbox = ReturnType<typeof createRecipeInbox>;

/** `capacity` is [RECIPE_INBOX_CAPACITY]; tests lower it to fill the inbox. */
export function createRecipeInbox(file: InboxFile, capacity = RECIPE_INBOX_CAPACITY) {
	const entries = async (): Promise<RecipeInboxEntry[]> => {
		const text = await file.read();
		if (text === null || text === '') return [];
		const list = JSON.parse(text) as RecipeInboxEntry[];
		if (!Array.isArray(list) || !list.every((e) => e && typeof e.id === 'string' && Number.isSafeInteger(e.seq) && typeof e.core === 'string' &&
			(e.fallbackDoseG === null || typeof e.fallbackDoseG === 'number'))) throw new Error('Invalid local recipe inbox');
		return list;
	};
	// Intake never waits on delivery, and both rewrite this one file: each
	// read and write goes after the one before it, or one would undo the other.
	let last: Promise<unknown> = Promise.resolve();
	const mutate = (change: (list: RecipeInboxEntry[]) => RecipeInboxEntry[]): Promise<void> => {
		const next = last.then(async () => {
			const list = await entries();
			const changed = change(list);
			if (changed !== list) await file.write(JSON.stringify(changed));
		});
		last = next.catch(() => {});
		return next;
	};
	const added = (list: RecipeInboxEntry[], entry: Omit<RecipeInboxEntry, 'seq'>): RecipeInboxEntry[] =>
		list.some((e) => e.id === entry.id) ? list : [...list, { ...entry, seq: (list.at(-1)?.seq ?? 0) + 1 }];
	const roomy = (list: RecipeInboxEntry[], next: RecipeInboxEntry[]): RecipeInboxEntry[] => {
		if (next.length > list.length && next.length > capacity) throw new Error('Local recipe inbox is full');
		return next;
	};
	return {
		entries,
		/** Store the core's entries under their native identities in one
		 * write: all of them or none (#1047 R4, an unowned shot and its
		 * checkpoint). One already filed under its id (an acknowledgement
		 * that didn't land) is kept as is: intake is idempotent. */
		append: (...heads: Pick<RecipeInboxEntry, 'core' | 'fallbackDoseG' | 'content'>[]): Promise<void> => mutate((list) => {
			let next = list;
			for (const head of heads) {
				const { id } = JSON.parse(head.core) as { id?: unknown };
				if (typeof id !== 'string' || !id) throw new Error('Recipe head has no native identity');
				next = added(next, { id, ...head });
			}
			return roomy(list, next);
		}),
		/** A commit the core numbered at once (a detach, a kept discard),
		 * behind what the inbox holds. */
		appendCommit: (id: string, commit: CaptureCommit): Promise<void> =>
			mutate((list) => roomy(list, added(list, { id, core: COMMIT_ENTRY, fallbackDoseG: null, content: null, progress: { commit } }))),
		/** A shot with no recipe that an Undo keeps, the same way. */
		appendUnowned: (id: string, unowned: UnownedDelivery): Promise<void> =>
			mutate((list) => roomy(list, added(list, { id, core: COMMIT_ENTRY, fallbackDoseG: null, content: null, progress: { unowned } }))),
		/** An older version's journal item to the head, for the entry it was
		 * made from (`source`): that version took it from the head. */
		adopt: (source: string, progress: EntryProgress): Promise<void> => mutate((list) => {
			const id = `journal-${source}`;
			const rest = list.filter((e) => e.id !== source);
			if (rest.some((e) => e.id === id)) return rest;
			return [{ id, seq: (rest[0]?.seq ?? 1) - 1, core: COMMIT_ENTRY, fallbackDoseG: null, content: null, progress }, ...rest];
		}),
		/** Record what is written for entry `id`. */
		update: (id: string, progress: EntryProgress): Promise<void> => mutate((list) => {
			if (!list.some((e) => e.id === id)) throw new Error('Local recipe inbox entry is gone');
			return list.map((e) => (e.id === id ? { ...e, progress } : e));
		}),
		remove: (id: string): Promise<void> => mutate((list) => (list.some((e) => e.id === id) ? list.filter((e) => e.id !== id) : list))
	};
}
/** The `core` of an entry the core never queued: its `progress` is all of it. */
const COMMIT_ENTRY = JSON.stringify({ kind: 'commit' });

/** The OPFS inbox, replaced whole by a writable stream's close. */
export const recipeInbox = createRecipeInbox(opfsFile(RECIPE_INBOX_NAME));
/** The entries set aside, in the same storage. */
export const recipeRefused = createRecipeRefused(opfsFile(RECIPE_REFUSED_NAME));

/** The inbox id an older version's journal item was made from (its tab's suffix). */
export function journalSourceId(item: RecipeJournalItem): string {
	return item.tab.slice(item.tab.indexOf(':') + 1);
}

/**
 * Ordinary app pages hold shared admission before constructing any core input,
 * library or history writers, until the page dies. This keeps synchronous
 * library mutators out of another tab's exclusive capture without converting
 * their public APIs into promises. An attributed mode must boot separately;
 * it cannot upgrade a live ordinary page or write under it.
 * Browsers without OPFS/Web Locks cannot capture attributed recipes at all.
 */
export async function holdOrdinaryRecipeWriter(): Promise<() => void> {
	requireLocalRecipeWriterAdmission();
	if (typeof navigator === 'undefined' || !navigator.locks || !navigator.storage?.getDirectory) return enterOrdinaryWriter();
	return new Promise((resolve, reject) => {
		void withOrdinaryRecipeWriter(recipeCapturePending, () => new Promise<void>((release) => resolve(release))).catch(reject);
	});
}

/**
 * The one writer fence (#1040 review 2, as Android's `recipeBacklog`): a
 * recipe change is pending while the page's memory (`held`) or the inbox
 * holds one, or an older version's journal is still there. Every ordinary
 * writer waits for all three; an unreadable one counts as pending. The
 * history owner's Worker can't see the page's memory: the page keeps the
 * writer lock from it meanwhile.
 */
export async function recipeBacklog(journal: () => Promise<RecipeJournalItem | null>, inbox: () => Promise<readonly unknown[]>, held: () => boolean = () => false): Promise<boolean> {
	if (held()) return true;
	try { return (await journal()) !== null || (await inbox()).length > 0; }
	catch { return true; }
}

/** [recipeBacklog] over this origin's files and this page's recipe app. Backup
 * and restore ask it too (#1033 D). A storage whose OPFS root cannot be opened at
 * all (WebKit's private browsing and automation contexts) holds neither, and
 * no local capture can run on it: the page is admitted as an ordinary writer. */
export async function recipeCapturePending(): Promise<boolean> {
	if (recipeChangesHeld()) return true;
	try { await navigator.storage.getDirectory(); }
	catch { return false; }
	return recipeBacklog(readRecipeJournal, recipeInbox.entries, recipeChangesHeld);
}

/** What this page's recipe app still has to save, without reading a file:
 * `holdsChanges` in its memory alone, `waits` in the inbox too. */
export interface RecipeChanges { readonly holdsChanges: boolean; readonly waits: boolean }
let recipeChanges: RecipeChanges | null = null;
/** The recipe app's, for the fence; `null` once the app is gone. */
export function watchRecipeChanges(changes: RecipeChanges | null): void { recipeChanges = changes; }
/** Whether a change is only in this page's memory: a reload would lose it. */
export function recipeChangesHeld(): boolean { return recipeChanges?.holdsChanges ?? false; }
/** The fence for a caller that can't wait for a file: an update's reload. */
export function recipeChangesWaiting(): boolean { return recipeChanges?.waits ?? false; }

// Both boot modes opt into fail-closed admission. In particular, constructing
// an attributed coordinator cannot leave ordinary writes enabled while it
// writes, or once its page is torn down.
let admissionRequired = false;
let ordinaryWriters = 0;
export function requireLocalRecipeWriterAdmission(): void { admissionRequired = true; }
function enterOrdinaryWriter(): () => void {
	ordinaryWriters++;
	wakeWritable();
	let active = true;
	return () => { if (active) { active = false; ordinaryWriters--; } };
}

/** A short ordinary side effect uses the same checked shared admission as a
 * normal page, never the recipe app's exclusive lock. No legacy fallback here.
 * `pending` is the one fence, [recipeBacklog]. */
export async function withOrdinaryRecipeWriter<T>(pending: () => Promise<boolean>, work: () => T | Promise<T>): Promise<T> {
	requireLocalRecipeWriterAdmission();
	if (!navigator.locks) throw new Error('Local recipe writer requires Web Locks');
	return navigator.locks.request(RECIPE_CAPTURE_LOCK, { mode: 'shared', ifAvailable: true }, async (lock) => {
		if (!lock) throw new Error('Another tab is completing a local recipe. Reload when it is ready.');
		if (await pending()) throw new Error('A local recipe capture must be recovered before starting another writer.');
		const leave = enterOrdinaryWriter();
		try { return await work(); }
		finally { leave(); }
	});
}

// In the attributed page the exclusive capture lock spans awaits. Its
// ordinary synchronous library writers must not touch the envelope then. A
// committed non-debit effect may write synchronously with an explicit permit.
let localCapture = false;
let committedLibraryEffect = false;
export function enterLocalRecipeWriter(): () => void {
	if (localCapture) throw new Error('Local recipe writer already held');
	localCapture = true;
	return () => {
		localCapture = false;
		wakeWritable();
	};
}
export function assertOrdinaryLibraryWriter(): void {
	if (localCapture && !committedLibraryEffect) throw new Error('Local recipe capture is committing; try again after it finishes');
	if (admissionRequired && !committedLibraryEffect && ordinaryWriters === 0) throw new Error('Local library writer admission required');
}
/** Whether an ordinary library write is admitted now ([assertOrdinaryLibraryWriter]
 * would pass). A save that writes a history row and then the library checks
 * this first, in the same task, so it never leaves a row without its debit
 * (#1063 review 3). */
export function ordinaryLibraryWritable(): boolean {
	try { assertOrdinaryLibraryWriter(); }
	catch { return false; }
	return true;
}

const writableWaiters = new Set<() => void>();
function wakeWritable(): void {
	if (!writableWaiters.size || !ordinaryLibraryWritable()) return;
	const waiters = [...writableWaiters];
	writableWaiters.clear();
	for (const wake of waiters) wake();
}
/** Settles the next time an ordinary library write is admitted (at once
 * if one is now): a save that was refused asks again then (#1063 review
 * 2.3). It may be fenced again by the time it runs: check once more. */
export function whenOrdinaryLibraryWritable(): Promise<void> {
	if (ordinaryLibraryWritable()) return Promise.resolve();
	return new Promise((resolve) => { writableWaiters.add(resolve); });
}
/** Settles once no recipe change waits and ordinary library writes go again,
 * at once if so now: for a write that follows a pick. Right after the pick
 * the library may still look writable, as the fence comes up in a moment. */
export async function whenRecipeChangesSaved(): Promise<void> {
	while (recipeChangesWaiting() || !ordinaryLibraryWritable()) {
		if (ordinaryLibraryWritable()) await new Promise((r) => setTimeout(r, 0));
		else await whenOrdinaryLibraryWritable();
	}
}
export function runCommittedLibraryEffect(effect: () => void): void {
	if (!localCapture || committedLibraryEffect) throw new Error('Committed effect requires the local recipe writer');
	committedLibraryEffect = true;
	try { effect(); }
	finally { committedLibraryEffect = false; }
}
