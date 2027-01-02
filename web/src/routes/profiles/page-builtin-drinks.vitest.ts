/**
 * The built-in drinks (#1488) in the library and Brew's picker: read-only
 * with a description, hidden and shown again, changed only through a copy.
 * Their Shot follows the bag's linked profile, else the one on Brew.
 */
import { vi } from 'vitest';
const { goto } = vi.hoisted(() => ({ goto: vi.fn() }));
vi.mock('$app/navigation', async (importOriginal) => ({ ...(await importOriginal<typeof import('$app/navigation')>()), goto }));

import '#lib/testing/dom-stubs.js';
import { afterEach, beforeEach, expect, it } from 'vitest';
import { flushSync, mount, tick, unmount } from 'svelte';
import { page } from '$app/state';
import { initTestWasm } from '#lib/testing/test-init.js';
import WithAppContext from '#lib/testing/WithAppContext.svelte';
import { getBeanStore } from '#lib/bean/store.svelte.js';
import { getProfileStore } from '#lib/profiles/index.js';
import { methodLabel } from '#lib/brew/methods.js';
import { getRecipeStore, RecipeStore } from '#lib/brew/recipes.svelte.js';
import { getBrewSelectionStore } from '#lib/brew/selection.svelte.js';
import { recipeCall } from '#lib/wasm/de1_wasm.js';
import { appBoot, resetAppBootForTest } from '#lib/state/app-boot.svelte.js';
import { RECIPE_FIXTURE } from '#lib/state/local-recipe-kit.js';
import ProfilesPage from './+page.svelte';

const AMERICANO = 'builtin:drink-americano';

let component: ReturnType<typeof mount> | null = null;
beforeEach(async () => {
	await initTestWasm();
	localStorage.clear();
	await getProfileStore().ensureLoaded();
	appBoot.kind = 'recipes';
});
afterEach(() => {
	if (component) unmount(component);
	component = null;
	document.body.innerHTML = '';
	for (const r of getRecipeStore().docOnlyRows) getRecipeStore().remove(r.id);
	getRecipeStore().unhide(AMERICANO);
	getRecipeStore().setFavorite(AMERICANO, false);
	getProfileStore().activeId = null;
	resetAppBootForTest();
});

async function open(): Promise<HTMLElement> {
	page.url = new URL('http://localhost/profiles?filter=recipes');
	const target = document.body.appendChild(document.createElement('div'));
	component = mount(WithAppContext, { target, props: { app: null, component: ProfilesPage } });
	flushSync();
	await tick();
	return target;
}
const builtinDrinks = (root: HTMLElement) =>
	[...root.querySelectorAll<HTMLElement>('[data-testid="doc-recipe-card"]')].filter((c) => c.querySelector('.pp-recipe-builtin'));
const cardOf = (root: HTMLElement, name: string) =>
	builtinDrinks(root).find((c) => c.querySelector('.pp-recipe-name')?.textContent === name);
const menuOf = (card: HTMLElement) => {
	card.querySelector<HTMLButtonElement>('.pp-recipe-more-btn')!.click();
	flushSync();
	return [...card.querySelectorAll<HTMLElement>('[role="menuitem"]')];
};
const shotProfile = (id: string) =>
	(getRecipeStore().doc(id)!.steps as { kind: string; profile?: { id: string; name: string } }[]).find((s) => s.kind === 'shot')!.profile!;

it('lists the 17 drinks after the person’s own, each read-only with its line', async () => {
	getRecipeStore().putDoc({ ...RECIPE_FIXTURE, id: 'recipe:own', name: 'Americano', steps: [RECIPE_FIXTURE.steps[1]] });
	const root = await open();
	const cards = builtinDrinks(root);
	expect(cards).toHaveLength(17);
	for (const c of cards) expect(c.textContent).toContain('BUILT-IN');
	const all = [...root.querySelectorAll('[data-testid="doc-recipe-card"] .pp-recipe-name')].map((n) => n.textContent);
	expect(all.filter((n) => n === 'Americano')).toHaveLength(2);
	expect(all.indexOf('Americano')).toBe(0);
	const flat = cardOf(root, 'Flat white')!;
	expect(flat.textContent).toContain('Small, strong, silky milk');
	const items = menuOf(flat).map((b) => b.textContent!.trim());
	expect(items[0]).toMatch(/^Duplicate to edit/);
	expect(items.filter((t) => /^(Edit|Delete)/.test(t))).toEqual([]);
	expect(cardOf(root, 'Mocha')!.textContent).toContain('Adapted from Olive magazine');
});

it('the recipes are one list: no heading per method, each hand brew names its own', async () => {
	const root = await open();
	expect(root.querySelectorAll('.pp-recipes-grid')).toHaveLength(1);
	const grid = root.querySelector('[data-testid="recipe-cards"]')!;
	expect(grid.querySelectorAll('.pp-recipe-card')).toHaveLength(root.querySelectorAll('.pp-recipe-card').length);
	expect(grid.querySelector('.pp-recipe-group-head')).toBeNull();
	expect([...grid.querySelectorAll('.pp-recipe-method')].map((m) => m.textContent)).toContain(methodLabel('pourover'));
	for (const m of grid.querySelectorAll('.pp-recipe-meta')) expect(m.textContent!.trim()).toMatch(/^[\d.]+ g · [\d.]+ g water( · \d+ °C)?( · ~\S+)?$/);
});

it('every card has the star, and a favorite leads the built-ins (X108)', async () => {
	getRecipeStore().putDoc({ ...RECIPE_FIXTURE, id: 'recipe:own', name: 'Example Own', steps: [RECIPE_FIXTURE.steps[1]] });
	const root = await open();
	const cards = [...root.querySelectorAll('.pp-recipe-card')];
	expect(cards.length).toBeGreaterThan(18);
	for (const c of cards) expect(c.querySelectorAll('.fav-star'), c.textContent!).toHaveLength(1);
	const star = () => cardOf(root, 'Americano')!.querySelector<HTMLButtonElement>('.fav-star')!;
	expect(star().getAttribute('aria-label')).toBe('Add Americano to favorites');
	star().click();
	flushSync();
	expect(star().getAttribute('aria-label')).toBe('Remove Americano from favorites');
	expect(getRecipeStore().isFavorite(AMERICANO)).toBe(true);
	// After the person's own, and before every other built-in, hand brews too.
	expect([...root.querySelectorAll('.pp-recipe-name')].slice(0, 2).map((n) => n.textContent)).toEqual(['Example Own', 'Americano']);
	star().click();
	flushSync();
	expect(getRecipeStore().isFavorite(AMERICANO)).toBe(false);
});

it('a hidden drink leaves the library and the picker, across a reload, and comes back', async () => {
	const root = await open();
	menuOf(cardOf(root, 'Americano')!)
		.find((b) => b.textContent!.includes('Hide recipe'))!
		.click();
	flushSync();
	expect(cardOf(root, 'Americano')).toBeUndefined();
	const picked = () => getBrewSelectionStore().docRecipes.map((r) => r.id);
	expect(picked()).not.toContain(AMERICANO);
	expect(new RecipeStore().isHidden(AMERICANO)).toBe(true);
	getRecipeStore().unhide(AMERICANO);
	flushSync();
	expect(cardOf(root, 'Americano')).toBeDefined();
	expect(picked()).toContain(AMERICANO);
});

it('its shot follows the bag’s profile, else Brew’s, and a copy keeps the one it had', () => {
	const store = getRecipeStore();
	const [a, b] = getProfileStore().all;
	getProfileStore().activeId = a.id;
	expect(shotProfile(AMERICANO)).toMatchObject({ id: a.id, name: a.name });
	const bag = vi.spyOn(getBeanStore(), 'activeBean', 'get').mockReturnValue({ linkedProfileId: b.id } as never);
	const fresh = new RecipeStore();
	expect(JSON.parse(fresh.docJson(AMERICANO)!).steps[0].profile.id).toBe(b.id);
	bag.mockRestore();
	const copy = store.duplicateDoc(AMERICANO)!;
	getProfileStore().activeId = b.id;
	expect(shotProfile(copy).id).toBe(a.id);
	expect(shotProfile(AMERICANO).id).toBe(b.id);
	expect(store.docOnlyRows.map((r) => r.id)).toEqual([copy]);
});

it('with no profile at all the core says so and it can’t be armed', () => {
	getProfileStore().activeId = null;
	const issues = JSON.parse(recipeCall('validate_recipe', JSON.stringify({ doc: getRecipeStore().doc(AMERICANO), facts: {} })));
	expect(issues[0].text).toBe('Pick a profile first: the shot needs one');
});
