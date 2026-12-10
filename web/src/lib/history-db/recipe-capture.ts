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
	aborted_ground?: unknown;
}
export interface CaptureItem { tab: string; seq: number; atMs: number; capture: CaptureCommit }
export type Delivery = { state: 'ready' | 'committed' } | { state: 'blocked'; reason: string };
export type LibraryEffects = { state: 'noChange' | 'alreadyApplied' } |
	{ state: 'apply'; marker: CaptureMarker; updates: BagUpdate[] } |
	{ state: 'blocked'; reason: string };

/** Separate from ordinary captures and the client's skip-able write sequence. */
export const RECIPE_JOURNAL_NAME = 'crema-recipe-capture.v1.json';
export const RECIPE_CAPTURE_LOCK = 'crema-recipe-local-writer';

/** Only absence is recoverable as no entry. Malformed/unreadable data blocks. */
export async function readRecipeJournal(): Promise<CaptureItem | null> {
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
	const item = JSON.parse(text) as CaptureItem;
	if (!item || typeof item.tab !== 'string' || !item.tab || !Number.isSafeInteger(item.seq) || item.seq < 1 ||
		!Number.isSafeInteger(item.atMs) || !item.capture?.checkpoint?.stamp) throw new Error('Invalid local recipe journal');
	return item;
}

/** The OPFS writable stream replaces the old file only on successful close. */
export const recipeJournal = {
	read: readRecipeJournal,
	async save(item: CaptureItem): Promise<void> {
		const existing = await readRecipeJournal();
		if (existing) {
			if (JSON.stringify(existing) !== JSON.stringify(item)) throw new Error('Unresolved local recipe journal');
			return;
		}
		const root = await navigator.storage.getDirectory();
		const file = await root.getFileHandle(RECIPE_JOURNAL_NAME, { create: true });
		const writer = await file.createWritable();
		try {
			await writer.write(JSON.stringify(item));
			await writer.close();
		} catch (e) {
			await writer.abort().catch(() => {});
			throw e;
		}
	},
	async retire(item: CaptureItem): Promise<void> {
		const existing = await readRecipeJournal();
		if (!existing || JSON.stringify(existing) !== JSON.stringify(item)) throw new Error('Local recipe journal changed');
		await (await navigator.storage.getDirectory()).removeEntry(RECIPE_JOURNAL_NAME);
	}
};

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
		void withOrdinaryRecipeWriter(readRecipeJournal, () => new Promise<void>((release) => resolve(release))).catch(reject);
	});
}

// Both boot modes opt into fail-closed admission. In particular, constructing
// an attributed coordinator cannot leave ordinary writes enabled between its
// leases, after a denied lease, or after abandoning a halted core.
let admissionRequired = false;
let ordinaryWriters = 0;
export function requireLocalRecipeWriterAdmission(): void { admissionRequired = true; }
function enterOrdinaryWriter(): () => void {
	ordinaryWriters++;
	let active = true;
	return () => { if (active) { active = false; ordinaryWriters--; } };
}

/** A short ordinary side effect uses the same checked shared admission as a
 * normal page, never the exclusive recipe lease. No legacy fallback here. */
export async function withOrdinaryRecipeWriter<T>(readJournal: () => Promise<CaptureItem | null>, work: () => T | Promise<T>): Promise<T> {
	requireLocalRecipeWriterAdmission();
	if (!navigator.locks) throw new Error('Local recipe writer requires Web Locks');
	return navigator.locks.request(RECIPE_CAPTURE_LOCK, { mode: 'shared', ifAvailable: true }, async (lock) => {
		if (!lock) throw new Error('Another tab is completing a local recipe. Reload when it is ready.');
		if (await readJournal()) throw new Error('A local recipe capture must be recovered before starting another writer.');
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
	return () => { localCapture = false; };
}
export function assertOrdinaryLibraryWriter(): void {
	if (localCapture && !committedLibraryEffect) throw new Error('Local recipe capture is committing; try again after it finishes');
	if (admissionRequired && !committedLibraryEffect && ordinaryWriters === 0) throw new Error('Local library writer admission required');
}
export function runCommittedLibraryEffect(effect: () => void): void {
	if (!localCapture || committedLibraryEffect) throw new Error('Committed effect requires the local recipe writer');
	committedLibraryEffect = true;
	try { effect(); }
	finally { committedLibraryEffect = false; }
}
