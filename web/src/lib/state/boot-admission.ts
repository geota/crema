/**
 * Which writer admission this page takes at load (PR 1c). An ordinary page
 * holds shared admission (`holdOrdinaryRecipeWriter`) for its whole life;
 * the recipe app must not, or its own exclusive capture lock is never
 * available. So `+layout.ts` decides before it takes any admission, from the
 * history marker (`crema.history.sqlite` says `done`: stage 2 is the truth),
 * or with no such marker from the OPFS done-record the history boot would
 * find stage 2 from too (#1059):
 *
 * - **ordinary**: admission is taken at load, as before. Always, while the
 *   recipe boot's switch (`VITE_RECIPE_BOOT`) is off.
 * - **recipes**: none is taken at load. The recipe boot runs under its own
 *   lock. If the history store turns out unavailable on this load, the
 *   facade boots instead and takes admission late (`takeOrdinaryAdmission`).
 */
import { opfsDoneRecordReader, readDoneRecord, readMarker, type DoneRecordReader, type MarkerStorage } from '#lib/history-db/marker.js';
import { holdOrdinaryRecipeWriter } from '#lib/history-db/recipe-capture.js';
import { stagedBootActive } from '#lib/history-db/start.js';
import { RECIPE_BOOT_ENABLED } from './app-boot.svelte.js';

export type BootAdmission = 'recipes' | 'ordinary';

export interface BootAdmissionDeps {
	storage: MarkerStorage | null;
	/** The OPFS done-record, read only when the marker doesn't say `done`. */
	doneRecord: DoneRecordReader | null;
	staged: boolean;
	/** The recipe boot's build switch ([RECIPE_BOOT_ENABLED]): off, every page is ordinary. */
	enabled: boolean;
}

function defaultDeps(): BootAdmissionDeps {
	let storage: MarkerStorage | null = null;
	try { storage = globalThis.localStorage ?? null; } catch { storage = null; }
	return { storage, doneRecord: opfsDoneRecordReader(), staged: stagedBootActive(), enabled: RECIPE_BOOT_ENABLED };
}

/**
 * The admission this page takes at load. Never throws: anything unknown is
 * ordinary. With no `done` marker, the history boot still finds stage 2 from
 * a done-record, or scans for the file when one doesn't parse (`stage.ts`),
 * so either predicts the recipe boot too: this page then settles who owns
 * the recipe app before it recovers anything or takes ordinary admission
 * (#1059). A read that throws boots stage 1, so it predicts ordinary.
 */
export async function decideBootAdmission(deps: BootAdmissionDeps = defaultDeps()): Promise<BootAdmission> {
	if (!deps.enabled || !deps.staged || !deps.storage) return 'ordinary';
	if (readMarker(deps.storage)?.state === 'done') return 'recipes';
	const record = await readDoneRecord(deps.doneRecord);
	return record.kind === 'done' || record.kind === 'unreadable' ? 'recipes' : 'ordinary';
}

/**
 * The app's one tab per origin (#1334): every boot holds this lock for the
 * page's life, before it reads or recovers anything. The name is the recipe
 * boot's own from before (1c), so an older build's recipe tab counts too.
 */
export const APP_OWNER_LOCK = 'crema-recipe-app-owner';

/** Another tab has the app: this one shows so and writes nothing. */
export class OpenElsewhereError extends Error {
	constructor() { super('Crema is open in another tab'); }
}

let owner: Promise<boolean> | null = null;
let releaseOwner: (() => void) | null = null;

/** How long a page waits for the lock: a reload can start before the page it
 * replaces has let it go. */
export const APP_OWNER_WAIT_MS = 2_000;

/**
 * Own the app for this page's life, once. False: another tab has it, frozen
 * or stuck ones too. It is never taken from that tab, which may be running a
 * shot or hold one it hasn't saved; closing it lets the lock go.
 *
 * A browser with no Web Locks can't tell, so every page there owns the app.
 * It runs neither history.db nor the recipe app, which need them.
 */
export function takeAppOwner(): Promise<boolean> {
	owner ??= new Promise<boolean>((resolve, reject) => {
		if (!navigator.locks) return resolve(true);
		const giveUp = new AbortController();
		const timer = setTimeout(() => giveUp.abort(), APP_OWNER_WAIT_MS);
		navigator.locks.request(APP_OWNER_LOCK, { mode: 'exclusive', signal: giveUp.signal }, () => {
			clearTimeout(timer);
			resolve(true);
			return new Promise<void>((release) => { releaseOwner = release; });
		}).catch((e: unknown) => {
			clearTimeout(timer);
			if (giveUp.signal.aborted) resolve(false);
			else reject(e);
		});
	}).catch((e: unknown) => {
		owner = null;
		throw e;
	});
	return owner;
}

/**
 * A page the browser keeps for its Back button lets the app go, or a sign-in's
 * way back would be refused with no other tab to close. Shown again, it
 * starts over: another page may have had the app since.
 */
export function letAppGoWhenKept(reload: () => void = () => location.reload()): void {
	window.addEventListener('pagehide', (e) => { if (e.persisted) releaseAppOwner(); });
	window.addEventListener('pageshow', (e) => { if (e.persisted) reload(); });
}

/** A page that can't load or is left, a hot reload and tests: let the ownership go. */
export function releaseAppOwner(): void {
	owner = null;
	releaseOwner?.();
	releaseOwner = null;
}

let held: Promise<() => void> | null = null;

/** This page's ordinary admission, taken once: at load on an ordinary boot,
 * or late by the facade when the predicted recipe boot didn't happen. */
export function takeOrdinaryAdmission(): Promise<() => void> {
	held ??= holdOrdinaryRecipeWriter().catch((e: unknown) => {
		held = null;
		throw e;
	});
	return held;
}

/** Let the admission go (a hot reload of the layout, tests). */
export function releaseOrdinaryAdmission(): void {
	const h = held;
	held = null;
	void h?.then((release) => release()).catch(() => {});
}
