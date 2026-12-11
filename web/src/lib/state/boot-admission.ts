/**
 * Which writer admission this page takes at load (PR 1c). An ordinary page
 * holds shared admission (`holdOrdinaryRecipeWriter`) for its whole life;
 * the recipe app must not, or its own exclusive capture lease is never
 * available. So `+layout.ts` decides before it takes any admission, from the
 * history marker alone (`crema.history.sqlite` says `done`: stage 2 is the
 * truth):
 *
 * - **ordinary**: admission is taken at load, as before.
 * - **recipes**: none is taken at load. The recipe boot runs under its own
 *   leases. If the history store turns out unavailable on this load, the
 *   facade boots instead and takes admission late (`takeOrdinaryAdmission`).
 */
import { readMarker, type MarkerStorage } from '#lib/history-db/marker.js';
import { holdOrdinaryRecipeWriter } from '#lib/history-db/recipe-capture.js';
import { stagedBootActive } from '#lib/history-db/start.js';

export type BootAdmission = 'recipes' | 'ordinary';

export interface BootAdmissionDeps {
	storage: MarkerStorage | null;
	staged: boolean;
}

function defaultDeps(): BootAdmissionDeps {
	let storage: MarkerStorage | null = null;
	try { storage = globalThis.localStorage ?? null; } catch { storage = null; }
	return { storage, staged: stagedBootActive() };
}

/** The admission this page takes at load. Never throws: anything unknown is ordinary. */
export function decideBootAdmission(deps: BootAdmissionDeps = defaultDeps()): BootAdmission {
	if (!deps.staged || !deps.storage) return 'ordinary';
	return readMarker(deps.storage)?.state === 'done' ? 'recipes' : 'ordinary';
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
