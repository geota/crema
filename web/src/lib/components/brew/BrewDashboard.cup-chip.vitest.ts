/**
 * The "This cup" chip on a recipe: the changes are the espresso shot's, so it
 * goes while a recipe with no Shot step is picked, and is back with one that
 * has a shot, or the profile.
 */
import { vi } from 'vitest';
vi.hoisted(() => vi.stubEnv('VITE_RECIPE_BOOT', '1'));
const layout = vi.hoisted(() => ({ current: false }));
vi.mock('#lib/shell/phone.svelte.js', () => ({ phoneLayout: layout }));

import '#lib/testing/dom-stubs.js';
import { afterEach, beforeEach, expect, it } from 'vitest';
import { flushSync, mount, tick, unmount } from 'svelte';
import WithAppContext from '#lib/testing/WithAppContext.svelte';
import BrewDashboard from './BrewDashboard.svelte';
import { initTestWasm } from '#lib/testing/test-init.js';
import { blankProfile, getProfileStore } from '#lib/profiles/index.js';
import { getCremaUiState } from '#lib/state/ui-state.svelte.js';
import { CremaApp } from '#lib/state/index.js';
import { loadCore } from '#lib/core/index.js';
import { CupField } from '#lib/core/crema-core.js';
import { getBrewSelectionStore } from '#lib/brew/selection.svelte.js';
import { getRecipeStore } from '#lib/brew/recipes.svelte.js';
import { appBoot, resetAppBootForTest } from '#lib/state/app-boot.svelte.js';
import { RECIPE_FIXTURE } from '#lib/state/local-recipe-kit.js';

const SHOT = { ...RECIPE_FIXTURE, id: 'recipe:example-shot', name: 'Example shot' };
const POUR = {
	...RECIPE_FIXTURE,
	id: 'recipe:example-pour',
	name: 'Example pour-over',
	brew: { method: 'pourover', doseG: 15, water: { mode: 'grams', value: 250 } },
	steps: [{ id: 's_pour0001', kind: 'pour', target: { mode: 'total', g: 250 } }]
};

let component: ReturnType<typeof mount> | null = null;
beforeEach(async () => {
	await initTestWasm();
	localStorage.clear();
	await getProfileStore().ensureLoaded();
	getRecipeStore().putDoc(SHOT);
	getRecipeStore().putDoc(POUR);
	appBoot.kind = 'recipes';
});
afterEach(() => {
	if (component) unmount(component);
	component = null;
	document.body.innerHTML = '';
	getBrewSelectionStore().pickProfile(getProfileStore().all[0].id);
	resetAppBootForTest();
});

it.each([false, true])('a picked hand brew hides the espresso cup\u2019s chip (phone: %s)', async (phone) => {
	layout.current = phone;
	const core = await loadCore();
	core.reset();
	await core.loadCupJson(null, 0);
	const app = new CremaApp(core, null);
	await app.setDesiredProfile({ ...blankProfile(), id: 'example', yieldOut: 36 });
	const target = document.body.appendChild(document.createElement('div'));
	component = mount(WithAppContext, {
		target,
		props: { app, component: BrewDashboard, props: { ui: getCremaUiState().current } }
	});
	flushSync();
	await app.setCupValue(CupField.Yield, 40);
	const chip = async () => {
		flushSync();
		await tick();
		return target.querySelector('.cup-chip')?.textContent ?? null;
	};
	expect(await chip()).toBe('This cup \u00b7 40 g');

	getBrewSelectionStore().pickRecipe(POUR.id);
	expect(await chip()).toBeNull();
	expect(app.cupView?.chip, 'the cup keeps its changes').toBe('This cup \u00b7 40 g');

	getBrewSelectionStore().pickRecipe(SHOT.id);
	expect(await chip()).toBe('This cup \u00b7 40 g');
});
