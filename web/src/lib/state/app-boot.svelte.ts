/**
 * Which app this tab boots (recipes-unified R10). The one place the choice is
 * made:
 *
 * - **recipes**: the history store runs on its stage-2 authority (history.db
 *   is the truth after the flip, nearly every install). The tab boots
 *   `createLocalRecipeApp`, and the recipe runner is offered.
 * - **facade**: anything else (a flip that failed, with its banner; a store
 *   unavailable this boot; a browser that can't run it). The tab boots
 *   `createCremaApp` exactly as before: guided brews run on the old facade,
 *   and the recipe runner isn't offered. No new migration is started here.
 *
 * The recipe boot is behind a build-time switch, `VITE_RECIPE_BOOT`: on in
 * production builds (`.env.production`), off in dev and the unit tests
 * unless set to 1. With it on, `+layout.ts` takes no
 * ordinary admission on the recipe boot, the recipe app admits the page's
 * ordinary writers between its leases. While it's off, every tab boots the facade
 * exactly as before, and no history line is shown.
 *
 * Once `recipes` is chosen, a failure to boot it is the boot's failure: a
 * local recipe capture may be waiting to be recovered, and the old facade
 * must not write history around it.
 */
import type { AppRuntime } from '#lib/effect/runtime.js';
import type { RecipeRunView } from '#lib/core/crema-core.js';
import type { CremaApp } from './app.svelte.js';
import { OpenElsewhereError, releaseOrdinaryAdmission, takeAppOwner, takeOrdinaryAdmission } from './boot-admission.js';

export type AppBootKind = 'recipes' | 'facade';

/** What the history store's staged boot chose (`bootHistoryDb`), as far as this needs. */
export interface HistoryBootChoice {
	readonly client: unknown;
	readonly choice: { readonly stage: number; readonly unavailable?: string };
}

/** The build's switch for the recipe boot: on where `VITE_RECIPE_BOOT` is 1, as `.env.production` sets it. */
export const RECIPE_BOOT_ENABLED: boolean = import.meta.env.VITE_RECIPE_BOOT === '1';

/** The choice, from the switch and the history boot. */
export function chooseAppBoot(history: HistoryBootChoice | null, enabled: boolean = RECIPE_BOOT_ENABLED): AppBootKind {
	if (!enabled || !history || history.client == null) return 'facade';
	return history.choice.stage === 2 && !history.choice.unavailable ? 'recipes' : 'facade';
}

/**
 * The boot this tab chose, for the screens: null until it has. `held` when
 * the switch, not the history, chose the facade (no history line then).
 */
export const appBoot = $state<{ kind: AppBootKind | null; held: boolean }>({ kind: null, held: false });
let booted = $state.raw<CremaApp | null>(null);

/**
 * The recipe run as the core draws it, on the recipe boot; null on the
 * facade or before boot. For the holds and locks read outside a screen (the
 * pick lock, the reload gate, the screen hold).
 */
export function bootedRecipeView(): RecipeRunView | null {
	return booted?.localRecipeView ?? null;
}

/** The booted app on the recipe boot; `null` on the facade or before boot. */
export function bootedRecipeApp(): CremaApp | null {
	return appBoot.kind === 'recipes' ? booted : null;
}

export interface BootDeps {
	history: () => Promise<HistoryBootChoice | null>;
	recipes: (runtime: AppRuntime | null) => Promise<CremaApp>;
	/** `takes`: its shots take from their bags in history.db, as it is the truth here. */
	facade: (runtime: AppRuntime | null, takes: boolean) => Promise<CremaApp>;
	/** The switch; the build's when absent. */
	enabled?: boolean;
}

async function defaultDeps(): Promise<BootDeps> {
	const [{ bootHistoryDb }, app, bean] = await Promise.all([
		import('#lib/history-db/start.js'), import('./app.svelte.js'), import('#lib/bean/store.svelte.js')
	]);
	// The facade writes as an ordinary page: its admission was taken at load
	// unless the layout predicted the recipe boot, and is taken late then.
	// Its shots take in history.db too when that is only out of reach this
	// time: they wait in the journal for the start that reaches it (X70). Any
	// other facade debits its library, as before.
	const facade = async (runtime: AppRuntime | null, takes: boolean) => {
		await takeOrdinaryAdmission();
		const library = bean.getBeanLibraryStoreForRecovery();
		if (takes) library.bagsAreHistorys();
		else library.bagsAreOwn();
		return app.createCremaApp(runtime);
	};
	// A layout that predicted an ordinary boot lets its admission go first:
	// the app's own leases need it. The page keeps the app's lock whatever
	// becomes of the boot (#1334): a failed one still offers the history's
	// recovery, which writes.
	const recipes = async (runtime: AppRuntime | null) => {
		const owns = await takeAppOwner();
		releaseOrdinaryAdmission();
		if (!owns) throw new OpenElsewhereError();
		return app.createLocalRecipeApp(runtime);
	};
	return { history: () => bootHistoryDb(), recipes, facade };
}

/** Boot the app this tab's history allows. */
export async function createBootedApp(runtime: AppRuntime | null, deps?: BootDeps): Promise<CremaApp> {
	const d = deps ?? (await defaultDeps());
	const enabled = d.enabled ?? RECIPE_BOOT_ENABLED;
	const history = await d.history();
	const kind = chooseAppBoot(history, enabled);
	const app = await (kind === 'recipes' ? d.recipes(runtime) : d.facade(runtime, enabled && history?.choice.stage === 2));
	appBoot.kind = kind;
	appBoot.held = !enabled;
	booted = app;
	return app;
}

/** Tests: forget the boot. */
export function resetAppBootForTest(): void {
	appBoot.kind = null;
	appBoot.held = false;
	booted = null;
}
