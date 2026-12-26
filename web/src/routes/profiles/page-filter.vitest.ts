/**
 * Brew modes polish: Brew's "All recipes →" opens Profiles on its recipes
 * only (`?filter=recipes`), with a way back to the whole library.
 */

import '#lib/testing/dom-stubs.js';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { flushSync, mount, tick, unmount } from 'svelte';
import { page } from '$app/state';
import { initTestWasm } from '#lib/testing/test-init.js';
import WithAppContext from '#lib/testing/WithAppContext.svelte';
import { getProfileStore } from '#lib/profiles/index.js';
import ProfilesPage from './+page.svelte';

describe('the Profiles page recipes filter', () => {
	let component: ReturnType<typeof mount> | null = null;

	beforeEach(async () => {
		await initTestWasm();
		localStorage.clear();
		await getProfileStore().ensureLoaded();
	});

	afterEach(() => {
		if (component) unmount(component);
		component = null;
		document.body.innerHTML = '';
		page.url = new URL('http://localhost/');
	});

	async function open(url: string): Promise<HTMLElement> {
		page.url = new URL(url);
		const target = document.createElement('div');
		document.body.appendChild(target);
		component = mount(WithAppContext, { target, props: { app: null, component: ProfilesPage } });
		flushSync();
		await tick();
		return target;
	}

	it('?filter=recipes shows the recipes and leaves the profiles out', async () => {
		const target = await open('http://localhost/profiles?filter=recipes');
		expect(target.querySelector('#recipes'), 'the recipes section').not.toBeNull();
		expect(target.querySelectorAll('.pp-recipe-card').length).toBeGreaterThan(0);
		expect(target.querySelector('.pp-grid'), 'no profile grid').toBeNull();
		expect(target.querySelector('.pp-filters'), 'no profile filters').toBeNull();
		const chips = [...target.querySelectorAll('[aria-label="Library sections"] button')];
		expect(chips.map((b) => b.textContent?.trim())).toEqual(['All', 'Recipes', 'Profiles']);
		expect(chips.find((b) => b.classList.contains('is-active') || b.getAttribute('aria-pressed') === 'true')?.textContent?.trim()).toBe('Recipes');
	});

	it('?filter=profiles shows the profiles and leaves the recipes out', async () => {
		const target = await open('http://localhost/profiles?filter=profiles');
		expect(target.querySelector('.pp-grid')).not.toBeNull();
		expect(target.querySelector('#recipes')).toBeNull();
	});

	it('the page is the Library, Recipes first', async () => {
		const target = await open('http://localhost/profiles');
		expect(target.querySelector('h1')?.textContent?.trim()).toBe('Library');
		const recipes = target.querySelector('#recipes')!;
		const grid = target.querySelector('.pp-grid')!;
		expect(recipes.compareDocumentPosition(grid) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
		expect(target.textContent).not.toContain('Guided brews');
		expect(target.textContent).not.toContain('Manual recipes');
	});

	it('without the filter the profiles and the recipes both show', async () => {
		const target = await open('http://localhost/profiles');
		expect(target.querySelector('.pp-grid')).not.toBeNull();
		expect(target.querySelector('#recipes')).not.toBeNull();
	});

	it('in a page that started without recipes, one line says why', async () => {
		const { appBoot, resetAppBootForTest } = await import('#lib/state/app-boot.svelte.js');
		appBoot.kind = 'facade';
		try {
			const target = await open('http://localhost/profiles');
			expect(target.querySelector('[data-testid="recipes-need-history"]')?.textContent).toBe('Recipes can’t run until your shot history opens.');
			appBoot.kind = 'recipes';
			flushSync();
			expect(target.querySelector('[data-testid="recipes-need-history"]')).toBeNull();
			// The switch, not the history, chose the facade: no line.
			appBoot.kind = 'facade';
			appBoot.held = true;
			flushSync();
			expect(target.querySelector('[data-testid="recipes-need-history"]')).toBeNull();
		} finally {
			resetAppBootForTest();
		}
	});

	it('every recipe card, built-ins too, has Make it now first and the rest under ⋯; "New recipe" is offered once', async () => {
		const target = await open('http://localhost/profiles?filter=recipes');
		const cards = [...target.querySelectorAll('.pp-recipe-card')].filter((c) => !c.classList.contains('is-hidden'));
		expect(cards.length).toBeGreaterThan(0);
		for (const card of cards) {
			const actions = [...card.querySelectorAll('.pp-recipe-actions > button, .pp-recipe-actions .pp-recipe-more-btn')];
			expect(actions.map((b) => b.textContent?.trim() || b.getAttribute('aria-label')?.split(' for ')[0]), card.textContent ?? '').toEqual(['Make it now', 'More']);
		}
		// A built-in's ⋯: Duplicate to edit, then the rest.
		const builtin = cards.find((c) => c.textContent?.includes('BUILT-IN'))!;
		builtin.querySelector<HTMLButtonElement>('.pp-recipe-more-btn')!.click();
		flushSync();
		const items = [...builtin.querySelectorAll('[role="menuitem"]')].map((b) => b.querySelector('span > span')?.textContent);
		expect(items[0]).toBe('Duplicate to edit');
		expect(items).toContain('Hide recipe');
		// A click elsewhere closes it.
		document.body.click();
		flushSync();
		expect(builtin.querySelector('[role="menu"]')).toBeNull();
		// The section's head action is the one "New recipe": no FAB beside it.
		expect(target.querySelector('.pfab')).toBeNull();
		expect([...target.querySelectorAll('button')].filter((b) => b.textContent?.trim() === 'New recipe')).toHaveLength(1);
	});

	it('an unknown filter is the whole library', async () => {
		const target = await open('http://localhost/profiles?filter=nonsense');
		expect(target.querySelector('.pp-grid')).not.toBeNull();
	});
});
