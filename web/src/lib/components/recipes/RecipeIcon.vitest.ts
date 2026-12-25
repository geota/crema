/**
 * The recipe icon's painter: it draws the core's layers as they are, a cup
 * over the whole icon and a brewer or glyph on a tile. Which drawing a recipe
 * gets is the core's (`recipe_icon.json`'s vectors).
 */
import '#lib/testing/dom-stubs.js';
import { afterEach, beforeAll, expect, it } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { initTestWasm } from '#lib/testing/test-init.js';
import { recipeIcon } from '#lib/brew/recipe-icon.js';
import RecipeIcon from './RecipeIcon.svelte';

const mounted: ReturnType<typeof mount>[] = [];
beforeAll(initTestWasm);
afterEach(() => {
	for (const m of mounted.splice(0)) unmount(m);
	document.body.innerHTML = '';
});

function draw(props: { icon?: string | null; method?: string | null; size?: number }): HTMLElement {
	const target = document.body.appendChild(document.createElement('div'));
	mounted.push(mount(RecipeIcon, { target, props }));
	flushSync();
	return target.querySelector<HTMLElement>('.recipe-icon')!;
}

it('a cup fills the icon, with its fills cut to its own body', () => {
	const [a, b] = [draw({ icon: 'flatwhite', size: 40 }), draw({ icon: 'tea', size: 40 })];
	expect(a.classList.contains('is-tile')).toBe(false);
	expect(a.querySelector('svg')!.getAttribute('width')).toBe('40');
	expect(a.querySelectorAll('svg > path')).toHaveLength(recipeIcon('flatwhite', null).layers.length);
	const clip = (el: HTMLElement) => el.querySelector('clipPath')!.id;
	expect(clip(a)).not.toBe(clip(b));
	expect(a.querySelector('[clip-path]')!.getAttribute('clip-path')).toBe(`url(#${clip(a)})`);
});

it('a brewer sits on a tile, in the theme\'s ink', () => {
	const v60 = draw({ method: 'pourover', size: 32 });
	expect(v60.dataset.icon).toBe('v60');
	expect(v60.classList.contains('is-tile')).toBe(true);
	expect(v60.querySelector('svg')!.getAttribute('width')).toBe('20');
	expect(v60.querySelector('path')!.getAttribute('stroke')).toBe('var(--fg-1)');
});

it('no icon, or one this build doesn\'t know, is the cup', () => {
	expect(draw({}).dataset.icon).toBe('plain');
	expect(draw({ icon: 'teapot-9000', method: 'chemex' }).dataset.icon).toBe('plain');
});
