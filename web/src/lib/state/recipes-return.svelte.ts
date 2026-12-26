/**
 * `#lib/state/recipes-return.js` — recipes come back with one reload (#1343).
 * A page that started without them never opens them itself: that would be a
 * second way to start them. Once a start from here would have them
 * ({@link HistoryOpening.recipesReady}), it starts Crema again:
 *
 * - **By itself, once**, when a reload costs nothing: no DE1 or scale is
 *   connected, nothing runs, nothing is unsaved and nothing is open.
 * - **Until then** one line says "Recipes are ready", with a Reload that needs
 *   the same, but for the connection and what is merely open.
 * - **Never in a loop.** A note in `sessionStorage` survives the reload and
 *   stops a second one, until recipes have started. Where it can't be kept,
 *   only the button reloads.
 *
 * **The first visit** uses the same reload and the same note, before Crema
 * shows ({@link setUp}): the first start makes the older store and the service
 * worker, and the second one moves to history.db.
 */
import { stagedBootActive } from '#lib/history-db/start.js';
import { LEGACY_KEY } from '#lib/history/migrate.js';
import { recipesOffLine, type HistoryOpening } from '#lib/history/opening.svelte.js';
import { readStoreMarker } from '#lib/history/store-marker.js';
import { readStored } from '#lib/utils/storage.js';
import { RECIPE_BOOT_ENABLED } from './app-boot.svelte.js';
import type { BootAdmission } from './boot-admission.js';

export const RECIPES_RELOAD_KEY = 'crema.recipesReload.v1';

/** How long the first visit's setup may keep Crema from showing. */
export const SETUP_WAIT_MS = 10_000;

/** What keeps a reload for recipes waiting. */
export interface ReturnHolds {
	/** Something runs or isn't saved: no reload at all. */
	readonly busy: boolean;
	/** A DE1 or a scale is connected, or connecting. */
	readonly linked: boolean;
	/** Something is open that a person may be using: no reload by itself. */
	readonly open: boolean;
}

export interface ReturnDeps {
	ready(): boolean;
	holds(): ReturnHolds;
	reload(): void;
	storage?: Pick<Storage, 'getItem' | 'setItem' | 'removeItem'>;
}

export class RecipesReturn {
	readonly #d: ReturnDeps;
	#offered = $state(false);
	#reloading = false;
	/** It was ready at the last look too: what opened the history has had time to say so. */
	#settled = false;

	constructor(deps: ReturnDeps) {
		this.#d = deps;
	}

	/** The line shows. */
	get offered(): boolean {
		return this.#offered;
	}

	/** Look whether it can reload by itself now; asked again and again while the page has no recipes. */
	check(): void {
		if (this.#reloading) return;
		if (!this.#d.ready()) {
			this.#offered = this.#settled = false;
			return;
		}
		if (!this.#settled) {
			this.#settled = true;
			return;
		}
		const { busy, linked, open } = this.#d.holds();
		if (!busy && !linked && !open && this.reloadOnce()) return;
		this.#offered = true;
	}

	/** Reload by itself, unless it did already: whether it does. */
	reloadOnce(): boolean {
		if (this.#reloading) return true;
		try {
			const storage = this.#d.storage ?? sessionStorage;
			if (storage.getItem(RECIPES_RELOAD_KEY) !== null) return false;
			storage.setItem(RECIPES_RELOAD_KEY, '1');
			if (storage.getItem(RECIPES_RELOAD_KEY) === null) return false;
		} catch {
			return false;
		}
		this.#go();
		return true;
	}

	/** The Reload button; false when it has to wait. */
	tap(): boolean {
		if (this.#d.holds().busy) return false;
		this.#go();
		return true;
	}

	/** Recipes run: a later outage may reload by itself again. */
	started(): void {
		try { (this.#d.storage ?? sessionStorage).removeItem(RECIPES_RELOAD_KEY); }
		catch { /* It stays: only the button reloads. */ }
	}

	#go(): void {
		this.#reloading = true;
		this.#d.reload();
	}
}

/**
 * The first visit's setup, before Crema shows: opens the history as any start
 * does, waits until the next start can move to history.db, and reloads. True
 * when it does; Crema starts here otherwise, without recipes, and they come
 * back as after an outage.
 */
export async function setUp(opening: Pick<HistoryOpening, 'try' | 'nextStartMoves'>, recipes: Pick<RecipesReturn, 'reloadOnce'>): Promise<boolean> {
	let timer: ReturnType<typeof setTimeout> | undefined;
	const late = new Promise<boolean>((resolve) => { timer = setTimeout(() => resolve(false), SETUP_WAIT_MS); });
	try {
		const moves = await Promise.race([opening.try().then(() => opening.nextStartMoves()), late]);
		return moves && recipes.reloadOnce();
	} finally { clearTimeout(timer); }
}

/**
 * Whether this is a new person's first visit, where {@link setUp} helps: no
 * history of any kind yet, on a screen of the app itself. A reload of it that
 * still has no recipes goes on without.
 */
export function firstVisit(data: { coreError: string | null; elsewhere: boolean; admission: BootAdmission }, route: string | null): boolean {
	if (!RECIPE_BOOT_ENABLED || !stagedBootActive() || data.coreError !== null || data.elsewhere || data.admission !== 'ordinary') return false;
	if (!route || /^\/(auth|privacy|terms)/.test(route)) return false;
	if (!import.meta.env.DEV && !navigator.serviceWorker) return false;
	return readStoreMarker().kind === 'none' && readStored(LEGACY_KEY).kind === 'absent';
}

/** The screens without an editor or a longer task of their own. */
const QUIET_ROUTES = new Set(['/', '/history', '/profiles', '/beans', '/scale']);

/** Whether a person may be in the middle of something on `route`: a dialog, a field, a notice, an editor or Settings. */
export function somethingOpen(route: string | null, notices: number, doc: Document = document): boolean {
	if (!route || !QUIET_ROUTES.has(route) || notices > 0) return true;
	// A closed sheet stays in the page, inert.
	const dialogs = [...doc.querySelectorAll('[role="dialog"], [role="alertdialog"], dialog[open]')];
	if (dialogs.some((d) => !d.closest('[inert]'))) return true;
	return !!doc.activeElement?.matches('input, textarea, select, [contenteditable="true"]');
}

/** Whether this page started without recipes that it could have. */
export function recipesMissing(): boolean {
	return recipesOffLine() !== null;
}
