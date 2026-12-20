/** Local-only wire contracts: row bodies and capture plans are produced by Rust. */
export interface CaptureAuthority { generation: number; epoch: string }
export interface CaptureRevision { authority: CaptureAuthority; lineage: string; revision: number }
export interface CaptureCheckpoint { stamp: CaptureRevision; openRun: unknown; sessionJson: string }
export interface CaptureGroupEvidence { stamp: CaptureRevision; runId: string; hasLinkedRows: boolean }
export interface CaptureMarker { stamp: CaptureRevision; fingerprint: number[] }
export interface BagWeight { remaining: number; bagSize: number }
export interface CaptureBag { beanId: string; weight: BagWeight }
export interface BagUpdate { beanId: string; before: BagWeight; remaining: number; emptied: boolean }
export interface LibraryFacts { marker: CaptureMarker | null; bags: CaptureBag[] }
export interface LocalFacts extends LibraryFacts {
	authority: CaptureAuthority;
	expected: CaptureRevision | null;
	fallbackDoseG: number | null;
}
export interface CaptureCommit {
	checkpoint: CaptureCheckpoint;
	rows: { row_json: string }[];
	closed_run_json?: string | null;
	replaced_shots?: unknown[];
	released_shots?: unknown[];
	brew_debit?: unknown;
	component_debit?: { doseG?: number | null } | null;
	aborted_ground?: unknown;
	prior_abort?: unknown;
	session_only?: boolean;
}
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
export interface PlainPart { rowJson: string | null; debit: UnownedDebit | null }
export interface UnownedItem { tab: string; seq: number; atMs: number; unowned: UnownedDelivery }
/** The journal holds one envelope of either kind. */
export type RecipeJournalItem = CaptureItem | UnownedItem;
export const UNOWNED_JOURNAL_TAB = 'unowned:';
export function isUnownedItem(item: RecipeJournalItem): item is UnownedItem {
	return item.tab.startsWith(UNOWNED_JOURNAL_TAB) && 'unowned' in item;
}
/** `refused`: the store will never take it, as definite as a refused apply. */
export type Delivery = { state: 'ready' | 'committed' } | { state: 'refused' | 'blocked'; reason: string };
export type LibraryEffects = { state: 'noChange' | 'alreadyApplied' } |
	{ state: 'apply'; marker: CaptureMarker; updates: BagUpdate[] } |
	{ state: 'blocked'; reason: string };

/** Separate from ordinary captures and the client's skip-able write sequence. */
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
	// A newly created file can be empty after death before the atomic close.
	// No history call may have occurred before that close succeeds.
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
	write: (text) => writeWhole(name, text)
});

export const recipeJournal = {
	read: readRecipeJournal,
	async save(item: RecipeJournalItem): Promise<void> {
		const existing = await readRecipeJournal();
		if (existing) {
			if (JSON.stringify(existing) !== JSON.stringify(item)) throw new Error('Unresolved local recipe journal');
			return;
		}
		await writeWhole(RECIPE_JOURNAL_NAME, JSON.stringify(item));
	},
	async retire(item: RecipeJournalItem): Promise<void> {
		const existing = await readRecipeJournal();
		if (!existing || JSON.stringify(existing) !== JSON.stringify(item)) throw new Error('Local recipe journal changed');
		await (await navigator.storage.getDirectory()).removeEntry(RECIPE_JOURNAL_NAME);
	},
	/** A refused capture becomes its plain shot (#1187) in one write: a kill
	 * leaves one or the other, never neither. The same from that shot, once
	 * it has landed, to the capture's next one. */
	async replace(item: RecipeJournalItem, next: UnownedItem): Promise<void> {
		const existing = await readRecipeJournal();
		if (!existing || JSON.stringify(existing) !== JSON.stringify(item)) throw new Error('Local recipe journal changed');
		await writeWhole(RECIPE_JOURNAL_NAME, JSON.stringify(next));
	}
};

export const RECIPE_REFUSED_NAME = 'crema-recipe-refused.v1.json';
/** An entry history refused, kept as it was, for a report. `entry` is a
 * journal item or an inbox entry. */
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

/**
 * One completion taken from the native FIFO, stored before the core lets it
 * go (`recipe_ack_entry_json`). `core` is the core's exact entry; the rest
 * is what the shell froze at its completion: the event facts and the
 * fallback dose. `id` is the head's native identity (the core entry's own
 * `id`), so storing a head the inbox already holds is a no-op. Delivery
 * journals it under that id and removes it once that journal item is
 * durable; it never takes an entry whose head the core still holds.
 * `plain`: a shot that ended once recipe input had stopped (#1187), kept
 * without its recipe.
 */
export interface RecipeInboxEntry { id: string; seq: number; core: string; fallbackDoseG: number | null; content: Record<string, unknown> | null; plain?: true }
/** Past this many undelivered completions intake stops: a capture outage. */
export const RECIPE_INBOX_CAPACITY = 64;
export const RECIPE_INBOX_NAME = 'crema-recipe-inbox.v1.json';
/** The inbox file: absent reads as `null`. A write replaces it whole. */
export interface InboxFile { read(): Promise<string | null>; write(text: string): Promise<void> }
export type RecipeInbox = ReturnType<typeof createRecipeInbox>;

/** Every call reads the file: another coordinator may have delivered.
 * `capacity` is [RECIPE_INBOX_CAPACITY]; tests lower it to fill the inbox. */
export function createRecipeInbox(file: InboxFile, capacity = RECIPE_INBOX_CAPACITY) {
	const entries = async (): Promise<RecipeInboxEntry[]> => {
		const text = await file.read();
		if (text === null || text === '') return [];
		const list = JSON.parse(text) as RecipeInboxEntry[];
		if (!Array.isArray(list) || !list.every((e) => e && typeof e.id === 'string' && Number.isSafeInteger(e.seq) && typeof e.core === 'string' &&
			(e.fallbackDoseG === null || typeof e.fallbackDoseG === 'number'))) throw new Error('Invalid local recipe inbox');
		return list;
	};
	return {
		entries,
		/** Store the core's entries under their native identities in one
		 * write: all of them or none (#1047 R4, an unowned shot and its
		 * checkpoint). One already filed under its id (an acknowledgement
		 * that didn't land) is kept as is: intake is idempotent. */
		async append(...heads: Pick<RecipeInboxEntry, 'core' | 'fallbackDoseG' | 'content' | 'plain'>[]): Promise<void> {
			const list = await entries();
			const next = [...list];
			for (const { core, ...kept } of heads) {
				const { id } = JSON.parse(core) as { id?: unknown };
				if (typeof id !== 'string' || !id) throw new Error('Recipe head has no native identity');
				if (next.some((e) => e.id === id)) continue;
				next.push({ id, seq: (next.at(-1)?.seq ?? 0) + 1, core, ...kept });
			}
			if (next.length === list.length) return;
			if (next.length > capacity) throw new Error('Local recipe inbox is full');
			await file.write(JSON.stringify(next));
		},
		async remove(id: string): Promise<void> {
			const list = await entries();
			if (list.some((e) => e.id === id)) await file.write(JSON.stringify(list.filter((e) => e.id !== id)));
		}
	};
}

/** The OPFS inbox, replaced whole by a writable stream's close. */
export const recipeInbox = createRecipeInbox(opfsFile(RECIPE_INBOX_NAME));
/** The entries set aside, in the same storage. */
export const recipeRefused = createRecipeRefused(opfsFile(RECIPE_REFUSED_NAME));

/** The inbox id a journal item was cut from (its tab's suffix). */
export function journalSourceId(item: RecipeJournalItem): string {
	return item.tab.slice(item.tab.indexOf(':') + 1);
}

/**
 * Ordinary app pages hold shared admission before constructing any core input,
 * library or history writers, until the page dies. This keeps synchronous
 * library mutators out of another tab's exclusive capture without converting
 * their public APIs into promises. An attributed mode must boot separately;
 * it cannot upgrade a live ordinary page or take a lease under it.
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
 * The one writer fence (#1040 review 2): a local capture is pending while
 * its journal holds an item or its inbox holds a completion. Every ordinary
 * writer waits for both; an unreadable one counts as pending.
 */
export async function recipeBacklog(journal: () => Promise<RecipeJournalItem | null>, inbox: () => Promise<readonly unknown[]>): Promise<boolean> {
	try { return (await journal()) !== null || (await inbox()).length > 0; }
	catch { return true; }
}

/** [recipeBacklog] over this origin's journal and inbox. Backup and Replace
 * wait for it too (#1033 D). A storage whose OPFS root cannot be opened at
 * all (WebKit's private browsing and automation contexts) holds neither, and
 * no local capture can run on it: the page is admitted as an ordinary writer. */
export async function recipeCapturePending(): Promise<boolean> {
	try { await navigator.storage.getDirectory(); }
	catch { return false; }
	return recipeBacklog(readRecipeJournal, recipeInbox.entries);
}

// Both boot modes opt into fail-closed admission. In particular, constructing
// an attributed coordinator cannot leave ordinary writes enabled between its
// leases, after a denied lease, or after abandoning a halted core.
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
 * normal page, never the exclusive recipe lease. No legacy fallback here.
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

// In the attributed page the exclusive capture lease may span awaits. Its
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
export function runCommittedLibraryEffect(effect: () => void): void {
	if (!localCapture || committedLibraryEffect) throw new Error('Committed effect requires the local recipe writer');
	committedLibraryEffect = true;
	try { effect(); }
	finally { committedLibraryEffect = false; }
}
