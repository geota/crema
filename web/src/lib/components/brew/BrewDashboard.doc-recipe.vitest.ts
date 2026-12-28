/**
 * A recipe only the recipe boot's runner brews (a machine step, a tea, mixed
 * steps; Android #1066) on Brew's wide dashboard: picked, it heads Brew with
 * its steps for a line (never a bare "Steps"), the runner's ready card shows
 * it, the Profile picker lists it, Start is offered, and Edit recipe opens
 * it in the recipe editor.
 */
import { vi } from 'vitest';
vi.mock('#lib/shell/phone.svelte.js', () => ({ phoneLayout: { current: false } }));

import '#lib/testing/dom-stubs.js';
import { afterEach, beforeEach, expect, it } from 'vitest';
import { flushSync, mount, tick, unmount } from 'svelte';
import WithAppContext from '#lib/testing/WithAppContext.svelte';
import BrewDashboard from './BrewDashboard.svelte';
import { initTestWasm } from '#lib/testing/test-init.js';
import { getProfileStore } from '#lib/profiles/index.js';
import { getCremaUiState } from '#lib/state/ui-state.svelte.js';
import { StartPolicy } from '#lib/core/crema-core.js';
import type { CremaApp } from '#lib/state/index.js';
import { getBrewSelectionStore } from '#lib/brew/selection.svelte.js';
import { getRecipeStore } from '#lib/brew/recipes.svelte.js';
import { appBoot, resetAppBootForTest } from '#lib/state/app-boot.svelte.js';
import { RECIPE_FIXTURE } from '#lib/state/local-recipe-kit.js';

const DOC = { ...RECIPE_FIXTURE, id: 'recipe:example-americano', name: 'Example Americano', icon: { type: 'glyph', name: 'americano' }, steps: [RECIPE_FIXTURE.steps[1]] };

let component: ReturnType<typeof mount> | null = null;
beforeEach(async () => {
	await initTestWasm();
	localStorage.clear();
	await getProfileStore().ensureLoaded();
	getRecipeStore().putDoc(DOC);
	appBoot.kind = 'recipes';
});
afterEach(() => {
	if (component) unmount(component);
	component = null;
	document.body.innerHTML = '';
	getBrewSelectionStore().pickProfile(getProfileStore().all[0].id);
	resetAppBootForTest();
});

async function open(): Promise<HTMLElement> {
	const app = {
		state: getCremaUiState(),
		weightChip: () => 'Scale',
		setCupValue: vi.fn(async () => {}),
		refreshCup: vi.fn(async () => {}),
		grinderSettingsFor: () => null,
		setCupGrind: vi.fn(),
		recipeToSave: () => null,
		localRecipesEnabled: true,
		localRecipeStopped: false,
		localRecipeView: null,
		recipeReadyView: () => null
	} as unknown as CremaApp;
	const target = document.body.appendChild(document.createElement('div'));
	component = mount(WithAppContext, {
		target,
		props: { app, component: BrewDashboard, props: { ui: { ...getCremaUiState().current, startPolicy: StartPolicy.AppStart } } }
	});
	flushSync();
	await tick();
	return target;
}

it('a picked machine-step recipe heads Brew, is listed, offers Start and opens in the editor', async () => {
	getBrewSelectionStore().pickRecipe(DOC.id);
	const target = await open();
	const squash = (el: Element | null | undefined) => el?.textContent?.replace(/\s+/g, ' ').trim() ?? '';

	// The header: its name, its steps for a line, no "Steps".
	const head = target.querySelector('.bh-block-profile')!;
	expect(squash(head)).toContain('Example Americano');
	expect(squash(head)).not.toMatch(/\bSteps\b/);
	// The profile page's ready card with the recipe's steps, and Start.
	const ready = target.querySelector('[data-testid="recipe-run-ready"]')!;
	expect(squash(ready)).toBe('Not connected 00:00.0');
	expect([...target.querySelectorAll('[data-testid="recipe-runner"] .ms-step')].map(squash)).toEqual([expect.stringMatching(/^Shot .*36 g$/)]);
	const start = [...target.querySelectorAll('button')].find((b) => squash(b) === 'Start') as HTMLButtonElement;
	expect(start.disabled).toBe(false);

	// The picker lists it with its icon, selected.
	target.querySelector<HTMLElement>('.bh-block-profile .bh-block-tap')!.click();
	flushSync();
	const row = [...target.querySelectorAll('.hpick button')].find((b) => b.querySelector('.hpick-primary')?.textContent === 'Example Americano');
	expect(row?.querySelector('.recipe-icon')?.getAttribute('data-icon')).toBe('americano');
	document.body.click();
	flushSync();

	// Edit recipe opens it in the recipe editor.
	const edit = [...target.querySelectorAll('button')].find((b) => squash(b) === 'Edit recipe') as HTMLButtonElement;
	edit.click();
	flushSync();
	await tick();
	expect(document.querySelector('[data-testid="recipe-save"]')).not.toBeNull();
});

/** #1488: the ready card names the profile the shot will use, and a change to a built-in goes to a copy. */
it('a built-in drink names its profile before Start, follows Brew’s, and is edited as a copy', async () => {
	const profiles = getProfileStore();
	const [first, second] = profiles.all;
	profiles.activeId = first.id;
	getBrewSelectionStore().pickRecipe('builtin:drink-flat-white');
	const target = await open();
	const shot = () => [...target.querySelectorAll('[data-testid="recipe-runner"] .ms-step')].find((row) => row.textContent?.includes('Shot'))?.textContent;
	expect(shot()).toContain(first.name);
	profiles.activeId = second.id;
	flushSync();
	expect(shot()).toContain(second.name);

	const own = () => getRecipeStore().docOnlyRows.filter((r) => r.name === 'Flat white (copy)');
	expect(own()).toEqual([]);
	[...target.querySelectorAll('button')].find((b) => b.textContent?.trim() === 'Duplicate to edit')!.click();
	flushSync();
	await tick();
	expect(document.querySelector('[data-testid="recipe-save"]')).not.toBeNull();
	expect(own()).toHaveLength(1);
	expect(getBrewSelectionStore().runnerRecipe?.id).toBe(own()[0].id);
});
