/**
 * The migration notice (recipes-unified §5.1, §5.2): written once when the
 * old guided-brew store is migrated, shown in the Library and the picker,
 * and one dismissal hides both.
 */
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import type { BrewRecipe } from '#lib/core/crema-core.js';
import { resetStorageStateForTest } from '#lib/utils/storage.js';
import { MIGRATION_NOTICE_KEY, RecipeStore, resetRecipeStoreForTest } from '#lib/brew/recipes.svelte.js';
import RecipeMigrationNotice from './RecipeMigrationNotice.svelte';

const OLD_KEY = 'crema.brewRecipes.v1';

function oldRecipe(id: string, extra: Partial<BrewRecipe> = {}): BrewRecipe {
	return {
		id,
		name: 'Sample brew',
		method: 'pourover',
		doseG: 15,
		waterG: 250,
		steps: [{ kind: 'pour', targetWaterG: 250, advance: 'auto' }],
		favourite: false,
		createdAt: 1,
		updatedAt: 2,
		...extra
	} as BrewRecipe;
}

let components: ReturnType<typeof mount>[] = [];
function show(): HTMLElement {
	const target = document.body.appendChild(document.createElement('div'));
	components.push(mount(RecipeMigrationNotice, { target }));
	flushSync();
	return target;
}

beforeEach(() => {
	localStorage.clear();
	resetStorageStateForTest();
	resetRecipeStoreForTest();
});
afterEach(() => {
	for (const c of components) unmount(c);
	components = [];
	document.body.innerHTML = '';
});

describe('the recipe migration notice', () => {
	it('names the live guided brews the migration moved, and stays until dismissed', () => {
		localStorage.setItem(
			OLD_KEY,
			JSON.stringify([oldRecipe('recipe:a'), oldRecipe('recipe:b'), oldRecipe('recipe:gone', { deletedAt: 5 })])
		);
		expect(new RecipeStore().migrationNotice).toBe(2);
		expect(JSON.parse(localStorage.getItem(MIGRATION_NOTICE_KEY)!)).toEqual({ count: 2 });
		// A later load still shows it: the migration ran once, the notice waits.
		expect(new RecipeStore().migrationNotice).toBe(2);
	});

	it('is not shown with nothing migrated, or on a fresh library', () => {
		expect(new RecipeStore().migrationNotice).toBeNull();
		localStorage.setItem(OLD_KEY, JSON.stringify([]));
		resetStorageStateForTest();
		expect(new RecipeStore().migrationNotice).toBeNull();
		expect(localStorage.getItem(MIGRATION_NOTICE_KEY)).toBeNull();
	});

	it('one dismissal hides every copy, and the next load', () => {
		localStorage.setItem(OLD_KEY, JSON.stringify([oldRecipe('recipe:a'), oldRecipe('recipe:b'), oldRecipe('recipe:c')]));
		const library = show();
		const picker = show();
		expect(library.textContent).toContain('Your 3 guided brews are recipes now');
		expect(picker.textContent).toContain('Your 3 guided brews are recipes now');
		library.querySelector<HTMLButtonElement>('button[aria-label="Dismiss"]')!.click();
		flushSync();
		expect(library.textContent?.trim()).toBe('');
		expect(picker.textContent?.trim()).toBe('');
		expect(new RecipeStore().migrationNotice).toBeNull();
	});

	it('What changed › opens the list in place', () => {
		localStorage.setItem(OLD_KEY, JSON.stringify([oldRecipe('recipe:a')]));
		const target = show();
		expect(target.textContent).toContain('Your guided brew is a recipe now');
		const more = [...target.querySelectorAll('button')].find((b) => b.textContent?.includes('What changed'))!;
		expect(target.querySelector('li')).toBeNull();
		more.click();
		flushSync();
		expect(more.getAttribute('aria-expanded')).toBe('true');
		expect(target.textContent).toContain('now the Library');
	});
});
