/**
 * Brew's own picks on the recipe boot ask the core first (X69): "Start from
 * this shot" before any part of it, and a built-in recipe's Duplicate to
 * edit. Refused, nothing on Brew changes and the core's message shows.
 */
import { vi } from 'vitest';
vi.hoisted(() => vi.stubEnv('VITE_RECIPE_BOOT', '1'));
vi.mock('#lib/shell/phone.svelte.js', () => ({ phoneLayout: { current: false } }));

import '#lib/testing/dom-stubs.js';
import { afterEach, beforeEach, expect, it } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import WithAppContext from '#lib/testing/WithAppContext.svelte';
import BrewDashboard from './BrewDashboard.svelte';
import { requestDialIn } from './dial-in.svelte';
import { initTestWasm } from '#lib/testing/test-init.js';
import { getProfileStore } from '#lib/profiles/index.js';
import { getCremaUiState } from '#lib/state/ui-state.svelte.js';
import { PickRefusal, PickTarget, type PickRequest, type PickVerdict } from '#lib/core/crema-core.js';
import type { CremaApp } from '#lib/state/index.js';
import type { AnyShot } from '#lib/history/index.js';
import { getBrewGrind } from '#lib/brew/grind-session.svelte.js';
import { getBrewSelectionStore } from '#lib/brew/selection.svelte.js';
import { getRecipeStore } from '#lib/brew/recipes.svelte.js';
import { createBootedApp, resetAppBootForTest } from '#lib/state/app-boot.svelte.js';
import { dismissToast, getToasts } from '#lib/components/shared/toast.svelte.js';

const allowed: PickVerdict = { kind: 'allowed', content: { runEffect: { kind: 'none' }, offerUndo: false } };
const steaming: PickVerdict = { kind: 'refused', content: { reason: PickRefusal.Steam, message: 'Finish steaming first' } };

let component: ReturnType<typeof mount> | null = null;
let target: HTMLElement;
beforeEach(async () => {
	await initTestWasm();
	localStorage.clear();
	await getProfileStore().ensureLoaded();
	getProfileStore().setActive(getProfileStore().all[0].id);
	getBrewGrind().set('9');
});
afterEach(() => {
	if (component) unmount(component);
	component = null;
	document.body.innerHTML = '';
	for (const t of getToasts()) dismissToast(t.id);
	getBrewSelectionStore().clearRecipe();
	resetAppBootForTest();
});

/** Brew on a recipe-boot app whose core answers a made pick with `verdict`; its other questions are allowed. */
async function brew(verdict: PickVerdict) {
	const commitPick = vi.fn((_: PickRequest, make: () => void) => {
		if (verdict.kind === 'allowed') make();
		return verdict;
	});
	const setCupValue = vi.fn(async () => {});
	const app = {
		state: getCremaUiState(),
		weightChip: () => 'Scale',
		setCupValue,
		refreshCup: vi.fn(async () => {}),
		setDesiredProfile: vi.fn(async () => {}),
		grinderSettingsFor: () => null,
		setCupGrind: vi.fn(),
		recipeToSave: () => null,
		localRecipesEnabled: true,
		localRecipeStopped: false,
		localRecipeView: null,
		recipeReadyView: () => null,
		pickVerdict: () => allowed,
		commitPick
	} as unknown as CremaApp;
	await createBootedApp(null, {
		enabled: true,
		history: async () => ({ client: {}, choice: { stage: 2 } }),
		recipes: async () => app,
		facade: async () => {
			throw new Error('not the facade');
		}
	});
	target = document.body.appendChild(document.createElement('div'));
	component = mount(WithAppContext, { target, props: { app, component: BrewDashboard, props: { ui: getCremaUiState().current } } });
	flushSync();
	return { commitPick, setCupValue };
}

/** History's "Start from this shot", of a shot on another profile than Brew's. */
function fromShot(): string {
	const [, wanted] = getProfileStore().all.filter((p) => p.source === 'builtin');
	requestDialIn({
		id: 'shot:1',
		completedAt: Date.UTC(2026, 11, 2, 12),
		profileName: wanted.name,
		metadata: { dose: 18.5, grinderSetting: '14.5' }
	} as unknown as AnyShot);
	return wanted.id;
}

it('"Start from this shot" refused changes nothing: not the profile, the recipe, the grind or the dose', async () => {
	const recipe = getRecipeStore().visibleBuiltins[0].id;
	getBrewSelectionStore().pickRecipe(recipe);
	const before = getProfileStore().activeId;
	const wanted = fromShot();
	const { commitPick, setCupValue } = await brew(steaming);
	await vi.waitFor(() => expect(getToasts().map((t) => t.message)).toEqual(['Finish steaming first']));
	expect(commitPick.mock.calls.map(([r]) => r)).toEqual([{ target: PickTarget.Profile, id: wanted, origin: { kind: 'makeAgain' } }]);
	expect([getProfileStore().activeId, getBrewSelectionStore().recipeId]).toEqual([before, recipe]);
	expect(getBrewGrind().value).toBe('9');
	expect(setCupValue).not.toHaveBeenCalled();
});

it('"Start from this shot" allowed sets up all of it, in Espresso', async () => {
	getBrewSelectionStore().pickRecipe(getRecipeStore().visibleBuiltins[0].id);
	const wanted = fromShot();
	const { setCupValue } = await brew(allowed);
	await vi.waitFor(() => expect(getBrewGrind().value).toBe('14.5'));
	expect([getProfileStore().activeId, getBrewSelectionStore().recipeId]).toEqual([wanted, null]);
	expect(setCupValue).toHaveBeenCalled();
});

it("a built-in recipe's copy to edit is a pick: refused, Brew keeps the recipe it showed", async () => {
	const recipe = getRecipeStore().visibleBuiltins[0].id;
	getBrewSelectionStore().pickRecipe(recipe);
	const { commitPick } = await brew(steaming);
	const edit = [...target.querySelectorAll('button')].find((b) => /^(Edit recipe|Duplicate to edit)$/.test(b.textContent?.trim() ?? ''));
	expect(edit, 'the edit button').toBeDefined();
	edit!.click();
	flushSync();
	expect(commitPick).toHaveBeenCalledOnce();
	expect(commitPick.mock.calls[0][0]).toMatchObject({ target: PickTarget.Recipe });
	expect(getBrewSelectionStore().recipeId).toBe(recipe);
	expect(getToasts().map((t) => t.message)).toContain('Finish steaming first');
});
