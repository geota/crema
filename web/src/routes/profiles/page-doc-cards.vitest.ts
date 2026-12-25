/**
 * Recipes only the recipe boot's runner brews (a machine step, a tea, mixed
 * steps; Android #1066) get the same Library card as the rest: the method's
 * mark, the name, a line of their steps (never a bare "Steps" label), Make
 * it now and ⋯. Make it now picks the recipe and goes to Brew.
 */
import { vi } from 'vitest';
vi.hoisted(() => vi.stubEnv('VITE_RECIPE_BOOT', '1'));
const { goto } = vi.hoisted(() => ({ goto: vi.fn() }));
vi.mock('$app/navigation', async (importOriginal) => ({ ...(await importOriginal<typeof import('$app/navigation')>()), goto }));

import '#lib/testing/dom-stubs.js';
import { afterEach, beforeEach, expect, it } from 'vitest';
import { flushSync, mount, tick, unmount } from 'svelte';
import { page } from '$app/state';
import { initTestWasm } from '#lib/testing/test-init.js';
import WithAppContext from '#lib/testing/WithAppContext.svelte';
import { getProfileStore } from '#lib/profiles/index.js';
import { getRecipeStore } from '#lib/brew/recipes.svelte.js';
import { getBrewSelectionStore } from '#lib/brew/selection.svelte.js';
import { appBoot, resetAppBootForTest } from '#lib/state/app-boot.svelte.js';
import { RECIPE_FIXTURE } from '#lib/state/local-recipe-kit.js';
import ProfilesPage from './+page.svelte';

const DOC = { ...RECIPE_FIXTURE, id: 'recipe:example-americano', name: 'Example Americano', icon: { type: 'glyph', name: 'tea' }, steps: [RECIPE_FIXTURE.steps[1]] };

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
	resetAppBootForTest();
});

it('a machine-step recipe has the common card, with Make it now and no "Steps" label', async () => {
	page.url = new URL('http://localhost/profiles?filter=recipes');
	const target = document.body.appendChild(document.createElement('div'));
	component = mount(WithAppContext, { target, props: { app: null, component: ProfilesPage } });
	flushSync();
	await tick();
	const card = target.querySelector<HTMLElement>('[data-testid="doc-recipe-card"]')!;
	expect(card.querySelector('.pp-recipe-name')?.textContent).toBe('Example Americano');
	expect(card.querySelector('.recipe-icon')?.getAttribute('data-icon')).toBe('tea');
	// No hand brew, so no method over the name.
	expect(card.querySelector('.pp-recipe-method')).toBeNull();
	expect(card.querySelector('.pp-recipe-steps')?.textContent).not.toBe('');
	expect(card.textContent).not.toMatch(/\bSteps\b/);
	const actions = [...card.querySelectorAll('.pp-recipe-actions > button, .pp-recipe-more-btn')];
	expect(actions.map((b) => b.textContent?.trim() || 'More')).toEqual(['Make it now', 'More']);
	(actions[0] as HTMLButtonElement).click();
	flushSync();
	expect(getBrewSelectionStore().runnerRecipe?.id).toBe(DOC.id);
	expect(goto).toHaveBeenCalled();
});

it('a recipe file over the cap is turned away without being read', async () => {
	page.url = new URL('http://localhost/profiles?filter=recipes');
	const target = document.body.appendChild(document.createElement('div'));
	component = mount(WithAppContext, { target, props: { app: null, component: ProfilesPage } });
	flushSync();
	await tick();
	const input = target.querySelector<HTMLInputElement>('input[type="file"]')!;
	const choose = async (size: number) => {
		const file = new File(['{}'], 'Example cup.crema-recipe.json');
		const text = vi.fn(async () => '{}');
		Object.defineProperties(file, { size: { value: size }, text: { value: text } });
		Object.defineProperty(input, 'files', { configurable: true, value: [file] });
		input.dispatchEvent(new Event('change', { bubbles: true }));
		await vi.waitFor(() => {
			flushSync();
			expect(document.querySelector('.pp-import-banner-err, [data-testid="recipe-import"]')).not.toBeNull();
		});
		return text;
	};
	const unread = await choose(1024 * 1024 + 1);
	expect(unread).not.toHaveBeenCalled();
	expect(target.querySelector('.pp-import-banner-err')?.textContent).toContain(
		'Example cup.crema-recipe.json: This file is too large to be a recipe'
	);
});

it('a recipe this build cannot read is listed with the reason, and can only be deleted', async () => {
	const { xbloom } = await import('#lib/testing/outside-recipe.js');
	const store = getRecipeStore();
	const row = xbloom();
	store.putDoc(row);
	expect(store.docOnlyRows.map((r) => r.id)).not.toContain(row.id);
	// A backup carries it as it is, and a restore gives it back.
	const saved = store.backupRecipes();
	store.remove(row.id);
	expect(store.unusableRows).toEqual([]);
	const { RecipeStore } = await import('#lib/brew/recipes.svelte.js');
	localStorage.clear();
	const other = new RecipeStore();
	expect(other.restore(saved, null)).toBe(true);
	expect(other.backupRecipes()).toContainEqual(saved.find((r) => r.id === row.id));
	expect(other.unusableRows).toEqual([{ id: row.id, name: 'Example filter', why: 'Crema can’t guide xBloom recipes yet' }]);

	store.putDoc(xbloom());
	page.url = new URL('http://localhost/profiles?filter=recipes');
	const target = document.body.appendChild(document.createElement('div'));
	component = mount(WithAppContext, { target, props: { app: null, component: ProfilesPage } });
	flushSync();
	await tick();
	const card = target.querySelector<HTMLElement>('[data-testid="unusable-recipe-card"]')!;
	expect(card.querySelector('.pp-recipe-name')?.textContent).toBe('Example filter');
	expect(card.textContent).toContain('Crema can’t guide xBloom recipes yet');
	expect(card.textContent).not.toContain('Make it now');
	card.querySelector<HTMLButtonElement>('.pp-recipe-more-btn')!.click();
	flushSync();
	expect([...card.querySelectorAll('[role="menuitem"]')].map((b) => b.textContent?.trim())).toEqual(['Delete recipe']);
});
