/**
 * `#lib/history/opening.js` — opens the shot history, and tries again while
 * it can't be used (#1343). Crema starts whatever becomes of it: only
 * recipes, past shots and bag weights wait for it.
 *
 * **One operation per page** ({@link HistoryOpening.try}): the start, the
 * timer, coming to the front and the Try again button all join the one that
 * runs. In this order:
 * 1. The file is open: a known one by the same Worker again; one that couldn't
 *    be told is looked for again.
 * 2. Under the recipe lock, alone: the library and history.db agree on the
 *    bags, and a waiting recipe change is written.
 * 3. The shots that wait go in, by an ordinary drain, which needs that lock
 *    shared.
 * 4. The rows load.
 *
 * A step that fails leaves the rest for the next try; the shots stay in their
 * entries. {@link HistoryOpening.recovered}: nothing is left of 2 and 3.
 *
 * **The app is built once.** One that couldn't wait ({@link HistoryOpening.startWithout})
 * runs without recipes until the next start.
 */
import { getBeanLibraryStoreForRecovery, runGrinderMigration } from '#lib/bean/store.svelte.js';
import { toast } from '#lib/components/shared/toast.svelte.js';
import { loadCore } from '#lib/core/index.js';
import type { HistoryDbClient } from '#lib/history-db/client.js';
import { recipeCapturePending, recipeInbox, watchRecipeChanges } from '#lib/history-db/recipe-capture.js';
import { bootHistoryDb, searchHistoryAgain, stage2Of, type HistoryBoot } from '#lib/history-db/start.js';
import { appBoot, RECIPE_BOOT_ENABLED } from '#lib/state/app-boot.svelte.js';
import { HistoryBags, waitingDebits } from './history-bags.js';
import { RecipeCaptureCoordinator } from './recipe-capture.js';
import { getHistoryStore, type Stage2 } from './store.svelte.js';

/**
 * - `opening`: the first try runs.
 * - `open`: the rows are in and the bags agree.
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
	agree(client: HistoryDbClient, bags: HistoryBags | null): Promise<void>;
	/** Step 4. */
	rows(next: Stage2 | null): Promise<boolean>;
	/** The page's own agreement on the bags, where the app started without the history. */
	pageBags(client: HistoryDbClient): HistoryBags;
	/** Whether a recipe change waits to be written. */
	changeWaits(): Promise<boolean>;
	visible(): boolean;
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
	rows: (next) => getHistoryStore().openAgain(next),
	pageBags: (client) => new HistoryBags(client, getBeanLibraryStoreForRecovery(), async () => waitingDebits(await recipeInbox.entries())),
	changeWaits: recipeCapturePending,
	visible: () => typeof document === 'undefined' || document.visibilityState !== 'hidden'
};

export class HistoryOpening {
	readonly #d: OpeningDeps;
	#phase = $state<OpeningPhase>('opening');
	#recovered = $state(false);
	#running: Promise<boolean> | null = null;
	#timer: ReturnType<typeof setTimeout> | null = null;
	#failures = 0;
	#tried = false;
	/** The app runs without recipes: the bags are kept in step by this page. */
	#without = false;
	/** The recipe app runs: its own coordinator does step 2, and holds the lock. */
	#recipes = false;
	#bags: HistoryBags | null = null;
	/** The history's client, once which file it is was known. */
	#client: HistoryDbClient | null = null;
	#stopped = false;

	constructor(deps: Partial<OpeningDeps> = {}) {
		this.#d = { ...defaultDeps, ...deps };
	}

	get phase(): OpeningPhase {
		return this.#phase;
	}

	/** The history is open and nothing waits for it: no recipe change, no shot. */
	get recovered(): boolean {
		return this.#recovered;
	}

	/** Open it, or join the try that runs. Whether it is open, with the bags agreed. */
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
				if (again) await this.#d.rows(null);
				return false;
			}
			const { client } = boot;
			if (!client) throw new Error(boot.choice.unavailable);
			this.#client = client;
			const health = await opened(client, again);
			if (health !== 'ok') {
				this.#phase = health === 'lost' ? 'lost' : health === 'too_new' ? 'newer' : 'closed';
				return false;
			}
			if (this.#without) this.#bags ??= this.#d.pageBags(client);
			const bags = this.#bags;
			if (!this.#recipes) await this.#d.agree(client, bags);
			const drained = await client.drain();
			if (!(await this.#d.rows(stage2Of(boot)))) throw new Error('The rows did not load');
			// The app started without the history meanwhile.
			if (this.#bags !== bags) await this.#bags?.reconcile();
			this.#phase = 'open';
			// One the store refuses for good stays in its entry: nothing to wait for.
			this.#recovered = drained !== null && drained.waiting.length === 0;
			return true;
		} catch (e) {
			console.warn('[Crema] The history did not open:', e);
			this.#phase = 'closed';
			return false;
		} finally {
			await this.#watchChange();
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
		if (this.#client && !this.#bags) {
			this.#bags = this.#d.pageBags(this.#client);
			if (this.#phase === 'open') this.#bags.reconcile().catch(() => { /* The next write asks again. */ });
		}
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
		this.#recovered = false;
		this.#schedule();
	}

	#schedule(): void {
		this.#stopTimer();
		const done = this.#phase === 'open' ? this.#recovered : this.#phase !== 'closed';
		if (this.#stopped) return;
		if (done) {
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
		if (this.#phase === 'closed' || (this.#phase === 'open' && !this.#recovered)) void this.try();
	}

	stop(): void {
		this.#stopped = true;
		this.#stopTimer();
	}
}

/** The Worker's answer on its file: asked again when `again`. No answer in time is `unavailable`. */
function opened(client: Client, again: boolean): Promise<'ok' | 'lost' | 'too_new' | 'unavailable'> {
	const now = () => {
		const { health } = client.status;
		return health === 'ok' || health === 'lost' || health === 'too_new' ? health : null;
	};
	if (again && client.status.health !== 'ok') client.acquire();
	const at = again && client.status.health !== 'ok' ? null : now();
	if (at) return Promise.resolve(at);
	return new Promise((resolve) => {
		const end = (health: 'ok' | 'lost' | 'too_new' | 'unavailable') => {
			clearTimeout(timer);
			off();
			resolve(health);
		};
		const timer = setTimeout(() => end(now() ?? 'unavailable'), OPEN_TRY_MS);
		const off = client.onStatus(() => {
			const health = now();
			if (health) end(health);
			// The Worker tried, and says no.
			else if (client.status.health === 'unavailable' && client.status.reason.startsWith('owner:')) end('unavailable');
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
			const store = getHistoryStore();
			store.reopen = () => historyOpening().try();
			store.onClosed = () => historyOpening().closed();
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
export function recipesOffLine(o: Pick<HistoryOpening, 'phase' | 'recovered'> = historyOpening()): string | null {
	if (appBoot.kind !== 'facade' || appBoot.held) return null;
	switch (o.phase) {
		case 'open':
			return o.recovered
				? 'Your shot history is open again. Reload Crema to run recipes.'
				: 'Recipes can’t run until your last shots are in your history. Crema keeps trying.';
		case 'notMoved':
			return 'Recipes can’t run until your shot history is upgraded. Crema tries that when it starts.';
		case 'cantRun':
			return 'Recipes can’t run in this browser window.';
		default:
			return 'Recipes can’t run until your shot history opens.';
	}
}
