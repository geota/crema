/**
 * What each layout offers on a shot, a bag, a roaster, a profile, a recipe and
 * in Quick Controls, read off the mounted page and held against
 * `core/conformance/actions/` (#601; the format is in its README). Android's
 * half is `ScreenActionsTest.kt`.
 *
 * A control added to one layout fails here until the file says where it is on
 * the others, or why it isn't.
 */
import { vi } from 'vitest';
vi.hoisted(() => vi.stubEnv('VITE_RECIPE_BOOT', '1'));
const layout = vi.hoisted(() => ({ current: false }));
vi.mock('#lib/shell/phone.svelte.js', () => ({ phoneLayout: layout }));
// Signed in to Visualizer, so nothing is held back for want of an account.
vi.mock('#lib/shell/app-context.js', async (original) => {
	const real = await original<typeof import('#lib/shell/app-context.js')>();
	const tokens = { isConnected: async () => true, onConnectionChange: () => () => {} };
	return {
		...real,
		getCremaAppContext: () => {
			const get = real.getCremaAppContext();
			return () => ({ ...get(), services: { tokens } });
		}
	};
});

import '#lib/testing/dom-stubs.js';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { afterEach, beforeAll, expect, it } from 'vitest';
import { flushSync, mount, tick, unmount, type Component } from 'svelte';
import { page } from '$app/state';
import WithAppContext from '#lib/testing/WithAppContext.svelte';
import { initTestWasm } from '#lib/testing/test-init.js';
import { blankBean, blankRoaster, getBeanStore } from '#lib/bean/index.js';
import { builtinRecipes, getRecipeStore } from '#lib/brew/recipes.svelte.js';
import { getBrewSelectionStore } from '#lib/brew/selection.svelte.js';
import BrewDashboard from '#lib/components/brew/BrewDashboard.svelte';
import { CupField, RunPhase, SteamMilkStatus, SteamTimeSource, StepKindName, type SteamMilkView } from '#lib/core/crema-core.js';
import { loadCore } from '#lib/core/index.js';
import { getHistoryStore, type StoredShot } from '#lib/history/index.js';
import { blankProfile, getProfileStore } from '#lib/profiles/index.js';
import PhoneTopBar from '#lib/shell/PhoneTopBar.svelte';
import { appBoot, resetAppBootForTest } from '#lib/state/app-boot.svelte.js';
import { CremaApp } from '#lib/state/index.js';
import { RECIPE_FIXTURE } from '#lib/state/local-recipe-kit.js';
import { getCremaUiState } from '#lib/state/ui-state.svelte.js';
import { getSteamMilkStore } from '#lib/steam/store.svelte.js';
import BeansPage from '../../routes/beans/+page.svelte';
import HistoryPage from '../../routes/history/+page.svelte';
import ProfilesPage from '../../routes/profiles/+page.svelte';

/** A hand brew, and a recipe only the step editor shows. */
const RECIPE = {
	...RECIPE_FIXTURE,
	id: 'recipe:a',
	name: 'Example Recipe',
	brew: { method: 'pourover', doseG: 15, water: { mode: 'grams', value: 250 } },
	steps: [{ id: 's_pour0001', kind: 'pour', target: { mode: 'total', g: 250 } }]
};
const STEPS = { ...RECIPE_FIXTURE, id: 'recipe:b', name: 'Example Steps' };
const OWN = { ...blankProfile(), id: 'custom:a', name: 'Example Profile', dose: 18, yieldOut: 36 };
const SHOT = {
	id: 'shot:a',
	profileName: 'Example Profile',
	completedAt: 1_790_000_000_000,
	visualizerId: 'v-1',
	metadata: { notes: '', rating: 0, dose: 18, yieldOut: 36 },
	record: { duration: 30_000, samples: [] },
	bean: null,
	tags: []
} as unknown as StoredShot;

let mounted: ReturnType<typeof mount>[] = [];

beforeAll(async () => {
	Element.prototype.animate = vi.fn(() => ({ cancel: vi.fn(), finish: vi.fn() }) as unknown as Animation);
	await initTestWasm();
	localStorage.clear();
	localStorage.setItem('crema.decent.v1', JSON.stringify({ email: 'user@example.com', token: 'not-a-token' }));
	await getProfileStore().ensureLoaded();
	getProfileStore().save(OWN as Parameters<ReturnType<typeof getProfileStore>['save']>[0]);
	getRecipeStore().putDoc(RECIPE);
	getRecipeStore().putDoc(STEPS);
	const beans = getBeanStore();
	beans.upsertRoaster({ ...blankRoaster('Example Roaster', 'roaster:a'), website: 'https://example.com' });
	beans.upsertRoaster({ ...blankRoaster('Example Twin', 'roaster:b'), website: 'https://example.org', canonicalRoasterId: 'roaster:a' });
	beans.upsertBean({ ...blankBean('bean:a'), name: 'Example Bag', roasterId: 'roaster:a' });
	getHistoryStore().insertMany([SHOT]);
	appBoot.kind = 'recipes';
});

afterEach(() => {
	close();
	resetAppBootForTest();
});

function close(): void {
	for (const c of mounted) unmount(c);
	mounted = [];
	document.body.innerHTML = '';
}

async function settle(): Promise<void> {
	for (let i = 0; i < 5; i++) {
		flushSync();
		await tick();
		await new Promise((r) => setTimeout(r, 0));
	}
}

async function open(path: string, component: Component<any>, app: CremaApp | null = null, props = {}, state = {}): Promise<void> {
	close();
	history.replaceState(null, '', path);
	page.url = new URL(path, 'http://localhost');
	page.state = state;
	const target = document.body.appendChild(document.createElement('main'));
	mounted.push(mount(WithAppContext, { target, props: { app, component, props } }));
	await settle();
}

/** The shell's top bar, where a phone's page puts some of its actions. */
async function topBar(target: Element = document.body): Promise<void> {
	mounted.push(mount(PhoneTopBar, { target, props: { app: null } }));
	await settle();
}

/** A stepper's parts and its presets: a value, not an action. */
const VALUE = /^(Decrease|Increase) |, edit$|^[\d.:]+( ?(g|s|°C|ml))?$/;
/** The way out of a sheet or screen, a section's fold, and what opens a menu (its rows are read). */
const CHROME = /^(Close|Close detail|Cancel|Shot options)$|^(Back to|Collapse|Expand|More|Choose)\b/;

/** Its text without a menu row's second line. */
function ownText(el: Element): string {
	const copy = el.cloneNode(true) as Element;
	for (const sub of copy.querySelectorAll('[class*="menu-sub"], [class*="poverflow-sub"]')) sub.remove();
	return copy.textContent!.trim().replace(/\s+/g, ' ');
}

/** The text of the <label> that names a field. */
function labelText(el: Element): string {
	const label = (el as HTMLInputElement).labels?.[0];
	return label ? ownText(label) : '';
}

const CONTROL = 'button, [role="button"], a[href], input, textarea, select';

/** Every named control under `root`: its label, or a menu row's title, with “×2” when two share it. */
function controls(root: ParentNode | null, only: (el: Element) => boolean = () => true): string[] {
	if (!root) throw new Error('nothing to read');
	const labels = [...root.querySelectorAll<HTMLElement>(CONTROL)]
		.filter((el) => only(el) && !el.closest('[inert]'))
		.map((el) => el.getAttribute('aria-label') || labelText(el) || ownText(el) || el.title)
		.filter((l) => l !== '' && !VALUE.test(l) && !CHROME.test(l));
	return [...new Set(labels)].map((l) => {
		const n = labels.filter((o) => o === l).length;
		return n > 1 ? `${l} ×${n}` : l;
	});
}

/** `root`'s controls, and every menu one of them opens. */
async function withMenus(root: HTMLElement): Promise<string[]> {
	const out = controls(root);
	for (const button of root.querySelectorAll<HTMLElement>('[aria-haspopup="menu"], [aria-label^="More"]')) {
		const before = new Set(document.querySelectorAll(CONTROL));
		button.click();
		await settle();
		out.push(...controls(document, (el) => !before.has(el)));
		button.click();
		await settle();
	}
	return out;
}

/** The card in a list that names `name`. */
function card(name: string): HTMLElement {
	const all = [...document.querySelectorAll<HTMLElement>('.pp-card, .ppc, .pp-recipe-card, [data-scroll-key]')];
	const found = all.find((c) => c.textContent!.includes(name));
	if (!found) throw new Error(`no card “${name}”`);
	return found;
}

const button = (label: RegExp): HTMLElement | undefined =>
	[...document.querySelectorAll('button')].find((b) => label.test(b.getAttribute('aria-label') ?? b.textContent!.trim()));

async function bag(phone: boolean): Promise<string[]> {
	await open('/beans', BeansPage);
	const list = await withMenus(card('Example Bag'));
	// Its detail: a drawer, or on a phone a screen of its own.
	await open('/beans', BeansPage, null, {}, phone ? { beanDetail: 'bean:a' } : {});
	if (!phone) button(/^Open Example Bag$/)!.click();
	else await topBar(document.querySelector('.bn-drawer')!);
	await settle();
	return [...list, ...controls(document.querySelector('.bn-drawer'))];
}

async function roaster(): Promise<string[]> {
	const out: string[] = [];
	for (const name of ['Example Roaster', 'Example Twin']) {
		await open('/beans?tab=roasters', BeansPage);
		if (name === 'Example Twin') {
			// A chip on the wide page, in the filter row on a phone.
			button(/^Show dupes/)?.click(); // remembered once on
			await settle();
		}
		out.push(...(await withMenus(card(name))));
	}
	return out;
}

async function library(path: string, names: string[]): Promise<string[]> {
	const out: string[] = [];
	for (const name of names) {
		await open(path, ProfilesPage);
		out.push(...(await withMenus(card(name))));
	}
	return out;
}

async function shot(phone: boolean): Promise<string[]> {
	await open('/history?shot=shot:a', HistoryPage, null, {}, phone ? { historyShot: 'shot:a' } : {});
	if (!phone) return withMenus(document.querySelector<HTMLElement>('.hi-detail')!);
	// Save and the ⋮ are in the shell's top bar.
	const screen = document.querySelector<HTMLElement>('.pshot')!;
	await topBar(screen);
	return withMenus(screen);
}

async function quickControls(phone: boolean): Promise<string[]> {
	const out: string[] = [];
	const core = await loadCore();
	const pin = (): void => {
		getProfileStore().togglePin(OWN.id);
		getBeanStore().toggleFavourite('bean:a');
	};
	pin();
	for (const pick of ['profile', 'recipe']) {
		core.reset();
		await core.loadCupJson(null, 0);
		const app = new CremaApp(core, null);
		getProfileStore().setActive(OWN.id);
		if (pick === 'recipe') getBrewSelectionStore().pickRecipe(STEPS.id);
		else getBrewSelectionStore().pickProfile(OWN.id);
		await app.setDesiredProfile(OWN as Parameters<CremaApp['setDesiredProfile']>[0]);
		if (pick === 'recipe') {
			// Armed, its Steam step to come, with this cup's yield in it: the session itself is `save-recipe.vitest.ts`'s.
			const steamStep = { id: 's_steam001', kind: StepKindName.Steam, label: 'Steam', detail: { type: 'steam', content: { steamS: 30 } } };
			const clock = { elapsedMs: 0, atMs: 0, running: false };
			const view = { runId: 'run:a', recipeId: STEPS.id, recipeName: STEPS.name, phase: RunPhase.Armed, steps: [steamStep], clock, holds: {} };
			Object.defineProperty(app, 'localRecipeView', { get: () => view });
			app.recipeToSave = (doc) => ({ id: STEPS.id, name: STEPS.name, doc, cup: doc, changed: true, copy: false });
		}
		await open('/', BrewDashboard, app, { ui: getCremaUiState().current });
		if (pick === 'recipe') {
			const time = { seconds: 30, source: SteamTimeSource.Step };
			getSteamMilkStore().view = { status: SteamMilkStatus.Recipe, step: { stepId: 's_steam001', time, onDe1: false } } as unknown as SteamMilkView;
		}
		await app.setCupValue(CupField.Yield, 40);
		await settle();
		if (phone) await topBar();
		button(/^Quick Controls$/)?.click();
		await settle();
		const sheet = document.querySelector('.psheet, .qsheet.is-open');
		if (!sheet) throw new Error(`no Quick Controls for a ${pick}`);
		out.push(...controls(sheet));
		for (const tab of phone ? ['Chart', 'Shot'] : []) {
			button(new RegExp(`^${tab}$`))!.click();
			await settle();
			out.push(...controls(sheet));
		}
	}
	pin();
	return out;
}

const listed = (screen: string, on: string): string[] => {
	const file = JSON.parse(readFileSync(resolve(process.cwd(), `../core/conformance/actions/${screen}.json`), 'utf8'));
	return file.actions.flatMap((a: { shown: Record<string, string | string[]> }) => a.shown[on] ?? []);
};
const lines = (screen: string, labels: string[]): string[] => [...new Set(labels)].sort().map((l) => `${screen}: ${l}`);

it.each([false, true])('offers what the files say (phone: %s)', async (phone) => {
	layout.current = phone;
	appBoot.kind = 'recipes';
	getProfileStore().setActive(null);
	const builtin = builtinRecipes()[1];
	const read: Record<string, string[]> = {
		bag: await bag(phone),
		roaster: await roaster(),
		profile: await library('/profiles', ['7g basket', 'Example Profile']),
		recipe: await library('/profiles?filter=recipes', ['Example Recipe', builtin.name]),
		'step-recipe': await library('/profiles?filter=recipes', ['Example Steps']),
		shot: await shot(phone),
		'quick-controls': await quickControls(phone)
	};
	const on = phone ? 'webPhone' : 'webWide';
	expect(Object.entries(read).flatMap(([s, l]) => lines(s, l))).toEqual(Object.keys(read).flatMap((s) => lines(s, listed(s, on))));
});
