/**
 * Which writer admission this page takes at load (PR 1c). An ordinary page
 * holds shared admission (`holdOrdinaryRecipeWriter`) for its whole life;
 * the recipe app must not, or its own exclusive capture lease is never
 * available. So `+layout.ts` decides before it takes any admission, from the
 * history marker alone (`crema.history.sqlite` says `done`: stage 2 is the
 * truth):
 *
 * - **ordinary**: admission is taken at load, as before. Always, while the
 *   recipe boot's switch (`VITE_RECIPE_BOOT`) is off.
 * - **recipes**: none is taken at load. The recipe boot runs under its own
 *   leases. If the history store turns out unavailable on this load, the
 *   facade boots instead and takes admission late (`takeOrdinaryAdmission`).
 */
import { readMarker, type MarkerStorage } from '#lib/history-db/marker.js';
import { holdOrdinaryRecipeWriter } from '#lib/history-db/recipe-capture.js';
import { stagedBootActive } from '#lib/history-db/start.js';
import { RECIPE_BOOT_ENABLED } from './app-boot.svelte.js';

export type BootAdmission = 'recipes' | 'ordinary';

export interface BootAdmissionDeps {
	storage: MarkerStorage | null;
	staged: boolean;
	/** The recipe boot's build switch ([RECIPE_BOOT_ENABLED]): off, every page is ordinary. */
	enabled: boolean;
}

function defaultDeps(): BootAdmissionDeps {
	let storage: MarkerStorage | null = null;
	try { storage = globalThis.localStorage ?? null; } catch { storage = null; }
	return { storage, staged: stagedBootActive(), enabled: RECIPE_BOOT_ENABLED };
}

/** The admission this page takes at load. Never throws: anything unknown is ordinary. */
export function decideBootAdmission(deps: BootAdmissionDeps = defaultDeps()): BootAdmission {
	if (!deps.enabled || !deps.staged || !deps.storage) return 'ordinary';
	return readMarker(deps.storage)?.state === 'done' ? 'recipes' : 'ordinary';
}

/** The recipe app's owner: one recipe tab per origin (1c). */
export const APP_OWNER_LOCK = 'crema-recipe-app-owner';

/** Another tab owns the recipe app: this one shows so and writes nothing. */
export class OpenElsewhereError extends Error {
	constructor() { super('Crema is open in another tab'); }
}

let owner: Promise<boolean> | null = null;
let releaseOwner: (() => void) | null = null;

/** Own the recipe app for this page's life, once. False: another tab owns it. */
export function takeAppOwner(): Promise<boolean> {
	owner ??= new Promise<boolean>((resolve, reject) => {
		if (!navigator.locks) throw new Error('The recipe app requires Web Locks');
		navigator.locks.request(APP_OWNER_LOCK, { mode: 'exclusive', ifAvailable: true }, (lock) => {
			resolve(lock !== null);
			return lock ? new Promise<void>((release) => { releaseOwner = release; }) : undefined;
		}).catch(reject);
	}).catch((e: unknown) => {
		owner = null;
		throw e;
	});
	return owner;
}

/** Tests and a hot reload: let the ownership go. */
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
