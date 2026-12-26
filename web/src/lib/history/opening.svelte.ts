/**
 * `#lib/history/opening.js` — opens the shot history, and tries again while
 * it can't be used (#1343). Crema starts whatever becomes of it: only
 * recipes, past shots and bag weights wait for it.
 *
 * **One operation per page** ({@link HistoryOpening.try}): the start, the
 * timer, coming to the front and the Try again button all join the one that
 * runs. Nothing else opens the file: the store waits for it, and shots wait in
 * the store's journal, until the last step. In this order:
 * 1. The file is open: a known one by the same Worker again; one that couldn't
 *    be told is looked for again.
 * 2. Under the recipe lock, alone: the library and history.db agree on the
 *    bags, and a waiting recipe change is written.
 * 3. The shots that wait go in, by an ordinary drain, which needs that lock
 *    shared.
 * 4. The rows load.
 *
 * A step that fails leaves the rest for the next try; the shots stay in their
 * entries. So an open history is a recovered one: past shots show, and recipes
 * may start, only once nothing is left of 2 and 3. Every result, a lost file
 * too, goes to the store the same way ({@link HistoryStore.openWith}).
 *
 * **The app is built once.** One that couldn't wait ({@link HistoryOpening.startWithout})
 * runs without recipes until the next start, which {@link HistoryOpening.recipesReady}
 * says is worth a reload (`state/recipes-return.svelte.ts`).
 */
import { getBeanLibraryStoreForRecovery, runGrinderMigration } from '#lib/bean/store.svelte.js';
import { toast } from '#lib/components/shared/toast.svelte.js';
import { loadCore } from '#lib/core/index.js';
import type { HistoryDbClient } from '#lib/history-db/client.js';
import { recipeCapturePending, recipeInbox, watchRecipeChanges } from '#lib/history-db/recipe-capture.js';
import { NO_FLIP } from '#lib/history-db/stage.js';
import { bootHistoryDb, searchHistoryAgain, stage2Of, type HistoryBoot } from '#lib/history-db/start.js';
import { appBoot, RECIPE_BOOT_ENABLED } from '#lib/state/app-boot.svelte.js';
import { HistoryBags, waitingDebits } from './history-bags.js';
import { RecipeCaptureCoordinator } from './recipe-capture.js';
import { getHistoryStore, type HistoryHealth, type HistoryStore, type Stage2 } from './store.svelte.js';

/**
 * - `opening`: the first try runs.
 * - `open`: nothing waits for it, the bags agree and the rows are in.
 * - `closed`: it can't be used now; tried again by itself.
 * - `lost`: missing or damaged; waits for the person's choice.
 * - `newer`: written by a newer Crema.
 * - `notMoved`: this start runs on the store from before history.db.
 * - `cantRun`: this browser can't run history.db.
 */
export type OpeningPhase = 'opening' | 'open' | 'closed' | 'lost' | 'newer' | 'notMoved' | 'cantRun';

/** The waits before each next try; the last one repeats. */
export const RETRY_MS = [15_000, 30_000, 60_000];
/** How long one try waits for the Worker to open the file. */
export const OPEN_TRY_MS = 15_000;

type Client = Pick<HistoryDbClient, 'status' | 'onStatus' | 'acquire' | 'drain'>;

export interface OpeningDeps {
	/** The stage this page boots on; `again` looks for the file once more where that wasn't known. */
	boot(again: boolean): Promise<HistoryBoot | null>;
	/** Step 2. */
	agree(client: HistoryDbClient, bags: HistoryBags): Promise<void>;
	/** The store opens on `next`: {@link HistoryOpening.prepare}, then step 4. How it stands then. */
	rows(next: Stage2 | null): Promise<HistoryHealth>;
	/** The page's one agreement on the bags. */
	pageBags(client: HistoryDbClient): HistoryBags;
	/** Whether a recipe change waits to be written. */
	changeWaits(): Promise<boolean>;
	visible(): boolean;
	/** Whether the service worker, which the move to history.db asks, runs: settles once it does. */
	serviceWorker(): Promise<boolean>;
}

const defaultDeps: OpeningDeps = {
	boot: (again) => (again ? searchHistoryAgain() : bootHistoryDb()),
	async agree(client, bags) {
		const core = await loadCore();
		if (!core.recipeCore) throw new Error('This core has no recipes');
		// The library singleton without its load migration, which goes in under the lock.
		const library = getBeanLibraryStoreForRecovery();
		const recipe = new RecipeCaptureCoordinator(core.recipeCore, client, library, undefined, undefined, undefined, bags);
		recipe.onRefused = (line) => { toast.error(line); };
		try { await recipe.deliverBacklog(() => { runGrinderMigration(library); }); }
		finally { await recipe.close(); }
	},
	rows: (next) => getHistoryStore().openWith(next),
	pageBags: (client) => new HistoryBags(client, getBeanLibraryStoreForRecovery(), async () => waitingDebits(await recipeInbox.entries())),
	changeWaits: recipeCapturePending,
	visible: () => typeof document === 'undefined' || document.visibilityState !== 'hidden',
	async serviceWorker() {
		// `vite dev` has none, and does without (`start.ts`).
		if (import.meta.env.DEV) return true;
		return !!(await navigator.serviceWorker?.ready);
	}
};

/** Why a start stayed on the older store, where the next one moves: the store, or the service worker, was only being made. */
const MOVES_NEXT = new Set(['waiting:noServiceWorker', 'skipped:p3NotReady']);

export class HistoryOpening {
	readonly #d: OpeningDeps;
	#phase = $state<OpeningPhase>('opening');
	#running: Promise<boolean> | null = null;
	#timer: ReturnType<typeof setTimeout> | null = null;
	#failures = 0;
	#tried = false;
	/** The app runs without recipes. */
	#without = false;
	/** The recipe app runs: its own coordinator does step 2, and holds the lock. */
	#recipes = false;
	#bags: HistoryBags | null = null;
	/** The history's client, once which file it is was known. */
	#client: HistoryDbClient | null = null;
	#stopped = false;
	/** On the older store: whether the next start moves it. */
	#next: Promise<boolean> | null = null;
	#nextMoves = $state(false);

	constructor(deps: Partial<OpeningDeps> = {}) {
		this.#d = { ...defaultDeps, ...deps };
	}

	get phase(): OpeningPhase {
		return this.#phase;
	}

	/** A start from here would have recipes, as far as this page can tell. */
	get recipesReady(): boolean {
		return this.#phase === 'open' || (this.#phase === 'notMoved' && this.#nextMoves);
	}

	/** Settles once this page has made all that the next start needs to move to history.db; false where that isn't what it lacks. */
	nextStartMoves(): Promise<boolean> {
		return this.#next ?? Promise.resolve(false);
	}

	/** Open it, or join the try that runs. Whether it is open. */
	try(): Promise<boolean> {
		return (this.#running ??= this.#once().finally(() => {
			this.#running = null;
			this.#schedule();
		}));
	}

	async #once(): Promise<boolean> {
		this.#stopTimer();
		const again = this.#tried;
		this.#tried = true;
		try {
			const boot = await this.#d.boot(again);
			if (boot?.choice.stage !== 2) {
				this.#phase = !boot || boot.choice.reason.startsWith('noPrivateFiles') ? 'cantRun' : 'notMoved';
				if (again && boot?.choice.reason === NO_FLIP) {
					// There never was one. This page's store waits for a file, so it
					// opens nothing: the next start is a first one.
					this.#movesNext(Promise.resolve('ok'));
					return false;
				}
				const rows = this.#d.rows(null);
				if (boot && MOVES_NEXT.has(boot.choice.reason)) this.#movesNext(rows);
				// The app doesn't wait for the older store.
				if (again) await rows;
				return false;
			}
			const { client } = boot;
			if (client) {
				this.#client = client;
				await opened(client, again);
			}
			const health = await this.#d.rows(stage2Of(boot));
			this.#stands(health, client);
			return health === 'ok';
		} catch (e) {
			console.warn('[Crema] The history did not open:', e);
			this.#phase = 'closed';
			return false;
		} finally {
			await this.#watchChange();
		}
	}

	/** The next start moves on, once `rows` are in and the service worker runs. */
	#movesNext(rows: Promise<HistoryHealth>): void {
		this.#next ??= rows.then(async (health) => {
			const moves = health === 'ok' && (await this.#d.serviceWorker());
			this.#nextMoves = moves;
			return moves;
		}).catch(() => false);
	}

	#stands(health: HistoryHealth, client: Client | null): void {
		this.#phase = health === 'ok' ? 'open' : health === 'lost' ? 'lost' : client?.status.health === 'too_new' ? 'newer' : 'closed';
	}

	/** The store is on the file the person's choice made, and stands so: tried again from here if it isn't open. */
	recovered(health: HistoryHealth): void {
		this.#stands(health, this.#client);
		this.#schedule();
	}

	/** Steps 2 and 3, on the file that opened: rejects while anything still waits for it. */
	async prepare(client: HistoryDbClient): Promise<void> {
		try {
			this.#client = client;
			this.#bags ??= this.#d.pageBags(client);
			if (!this.#recipes) await this.#d.agree(client, this.#bags);
			const drained = await client.drain();
			// One the store refuses for good stays in its entry: nothing to wait for.
			if (!drained || drained.waiting.length > 0) throw new Error('Shots still wait to go into the history');
		} catch (e) {
			console.warn('[Crema] The history opened, but what waits for it did not go in:', e);
			throw e;
		}
	}

	/** While a recipe change waits with no recipe app to say so, this page says it. */
	async #watchChange(): Promise<void> {
		if (!this.#without) return;
		// One that can't be read says nothing.
		const waits = await this.#d.changeWaits().catch(() => false);
		watchRecipeChanges(waits ? { holdsChanges: false, waits: true } : null);
	}

	/**
	 * The app starts without recipes. A shot takes in history.db all the same,
	 * so the bags are kept in step from here. Nothing here is waited for.
	 */
	startWithout(): void {
		this.#without = true;
		this.#recipes = false;
		if (this.#client) this.#bags ??= this.#d.pageBags(this.#client);
		void this.#watchChange();
	}

	/** The recipe app starts: it writes its own changes from here. */
	startWithRecipes(): void {
		this.#recipes = true;
	}

	/** The history closed while the page ran. */
	closed(): void {
		if (this.#running || this.#phase !== 'open') return;
		this.#phase = 'closed';
		this.#schedule();
	}

	#schedule(): void {
		this.#stopTimer();
		if (this.#stopped) return;
		if (this.#phase !== 'closed') {
			this.#failures = 0;
			return;
		}
		const wait = RETRY_MS[Math.min(this.#failures++, RETRY_MS.length - 1)];
		this.#timer = setTimeout(() => {
			this.#timer = null;
			// Coming to the front tries it then.
			if (this.#d.visible()) void this.try();
		}, wait);
	}

	#stopTimer(): void {
		if (this.#timer) clearTimeout(this.#timer);
		this.#timer = null;
	}

	/** The page is in front again. */
	resume(): void {
		if (this.#phase === 'closed') void this.try();
	}

	stop(): void {
		this.#stopped = true;
		this.#stopTimer();
	}
}

/** Settles once the Worker has answered on its file, asked again when `again`, or hasn't in time. */
function opened(client: Client, again: boolean): Promise<void> {
	const known = () => ['ok', 'lost', 'too_new'].includes(client.status.health);
	const ask = again && client.status.health !== 'ok';
	if (ask) client.acquire();
	else if (known()) return Promise.resolve();
	return new Promise((resolve) => {
		const end = () => {
			clearTimeout(timer);
			off();
			resolve();
		};
		const timer = setTimeout(end, OPEN_TRY_MS);
		const off = client.onStatus(() => {
			// `owner:`: the Worker tried, and says no.
			if (known() || (client.status.health === 'unavailable' && client.status.reason.startsWith('owner:'))) end();
		});
	});
}

let opening: HistoryOpening | null = null;

/** This page's one opener. */
export function historyOpening(): HistoryOpening {
	if (!opening) {
		opening = new HistoryOpening();
		// With the switch off the store opens by itself, as before.
		if (RECIPE_BOOT_ENABLED) {
			const store: HistoryStore = getHistoryStore();
			store.prepare = (client) => historyOpening().prepare(client as HistoryDbClient);
			store.reopen = () => historyOpening().try();
			store.onClosed = () => historyOpening().closed();
			store.onRecovered = (health) => historyOpening().recovered(health);
		}
	}
	return opening;
}

/** Tests: another page. */
export function setHistoryOpeningForTest(o: HistoryOpening | null): void {
	opening?.stop();
	opening = o;
}

/** Why a recipe can't run in this page: it started without them. Null where one can, or the build's switch is off. */
export function recipesOffLine(o: Pick<HistoryOpening, 'phase' | 'recipesReady'> = historyOpening()): string | null {
	if (appBoot.kind !== 'facade' || appBoot.held) return null;
	if (o.recipesReady) return 'Recipes are ready. Reload Crema to use them.';
	switch (o.phase) {
		case 'notMoved':
			return 'Recipes can’t run until your shot history is upgraded. Crema tries that when it starts.';
		case 'cantRun':
			return 'Recipes can’t run in this browser window.';
		default:
			return 'Recipes can’t run until your shot history opens.';
	}
}
