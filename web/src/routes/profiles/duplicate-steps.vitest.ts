/** Duplicate on a recipe only the step editor shows (#601): a copy of its own, opened for editing. */
import { vi } from 'vitest';
vi.hoisted(() => vi.stubEnv('VITE_RECIPE_BOOT', '1'));

import '#lib/testing/dom-stubs.js';
import { afterEach, expect, it } from 'vitest';
import { flushSync, mount, tick, unmount } from 'svelte';
import { page } from '$app/state';
import { getRecipeStore } from '#lib/brew/recipes.svelte.js';
import { appBoot, resetAppBootForTest } from '#lib/state/app-boot.svelte.js';
import { RECIPE_FIXTURE } from '#lib/state/local-recipe-kit.js';
import { initTestWasm } from '#lib/testing/test-init.js';
import WithAppContext from '#lib/testing/WithAppContext.svelte';
import ProfilesPage from './+page.svelte';

let component: ReturnType<typeof mount> | null = null;
afterEach(() => {
	if (component) unmount(component);
	component = null;
	document.body.innerHTML = '';
	resetAppBootForTest();
	vi.restoreAllMocks();
});

async function duplicate(): Promise<void> {
	page.url = new URL('http://localhost/profiles?filter=recipes');
	component = mount(WithAppContext, { target: document.body, props: { app: null, component: ProfilesPage } });
	flushSync();
	await tick();
	const card = [...document.querySelectorAll('[data-testid="doc-recipe-card"]')].find((c) => c.textContent!.includes('Example Steps'))!;
	card.querySelector<HTMLButtonElement>('.pp-recipe-more-btn')!.click();
	flushSync();
	[...document.querySelectorAll<HTMLElement>('[role="menuitem"]')].find((b) => b.textContent!.includes('Duplicate'))!.click();
	flushSync();
	await tick();
}

it('stores a copy with the same steps, leaves the recipe alone and opens the copy', async () => {
	await initTestWasm();
	localStorage.clear();
	appBoot.kind = 'recipes';
	const store = getRecipeStore();
	const source = { ...RECIPE_FIXTURE, id: 'recipe:steps', name: 'Example Steps', pinRank: 2, lastUsedAt: 5 };
	store.putDoc(source);
	const before = store.docJson(source.id);

	await duplicate();

	const copies = store.docOnlyRows.filter((r) => r.name === 'Example Steps (copy)');
	expect(copies).toHaveLength(1);
	expect(copies[0].id).not.toBe(source.id);
	const copy = store.doc(copies[0].id)!;
	expect(copy.steps).toMatchObject(source.steps);
	expect(copy.pinRank ?? null).toBeNull();
	expect(copy.lastUsedAt ?? null).toBeNull();
	expect(store.docJson(source.id)).toBe(before);
	expect(document.querySelector('[data-testid="recipe-doc-editor"]')!.textContent).toContain('Example Steps (copy)');
});

it('opens nothing when the copy could not be stored', async () => {
	appBoot.kind = 'recipes';
	vi.spyOn(getRecipeStore(), 'putDoc').mockReturnValue(false);
	await duplicate();
	expect(document.querySelector('[data-testid="recipe-doc-editor"]')).toBeNull();
});
