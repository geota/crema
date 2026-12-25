/**
 * The Recipe section of a history row (recipes-unified §4.6, #1218), its
 * lines from the real core. Invented recipes only.
 */
import '#lib/testing/dom-stubs.js';
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { initTestWasm } from '#lib/testing/test-init.js';
import { legacyRunSection, runSection } from '#lib/history/run-detail.js';
import type { ShotFields, StoredShot } from '#lib/history/index.js';
import { builtinRecipes, getRecipeStore } from '#lib/brew/recipes.svelte.js';
import type { RunRecordJson } from '#lib/brew/recipe-doc.js';
import type { RunDetailRecipe } from '#lib/core/crema-core.js';
import type { CremaApp } from '#lib/state/index.js';
import WithAppContext from '#lib/testing/WithAppContext.svelte';
import ShotDetail from './ShotDetail.svelte';

const layout = vi.hoisted(() => ({ current: false }));
vi.mock('#lib/shell/phone.svelte.js', () => ({ phoneLayout: layout }));
const confirm = vi.hoisted(() => vi.fn(async () => false));
vi.mock('#lib/beans/unsaved-guard.js', () => ({ confirmDiscardChanges: confirm, guardUnsavedChanges: () => {} }));
Element.prototype.animate = vi.fn(() => ({ cancel: vi.fn(), finish: vi.fn() }) as unknown as Animation);

beforeAll(async () => {
	await initTestWasm();
});

const T = 1_700_000_000_000;
const ID = 'recipe:example';
const shotStep = (id: string) => ({
	id,
	kind: 'shot',
	profile: { type: 'profile', id: 'p-1', name: 'Example profile' },
	yieldTarget: { mode: 'grams', value: 36 }
});
const run = {
	id: 'run:1',
	recipeId: ID,
	recipeName: 'Flat white',
	recipe: { v: 1, id: ID, name: 'Flat white', createdAt: T, updatedAt: T, steps: [shotStep('s_shot0001'), shotStep('s_shot0002'), { id: 's_steam001', kind: 'steam', milkG: 130 }] },
	startedAt: T,
	endedAt: T + 190_000,
	status: 'partial',
	endReason: 'ended',
	parts: [
		{ kind: 'shot', stepId: 's_shot0001', status: 'done', shotId: 'shot:a' },
		{ kind: 'shot', stepId: 's_shot0002', status: 'done', shotId: 'shot:b' },
		{ kind: 'steam', stepId: 's_steam001', status: 'notRun' }
	]
} as RunRecordJson;
const row = (id: string): StoredShot =>
	({
		id,
		profileName: 'Example profile',
		completedAt: T,
		metadata: { notes: '', rating: 0, dose: 18.1, yieldOut: 36.4 },
		record: { duration: 29_400, samples: [] },
		bean: null,
		tags: []
	}) as unknown as StoredShot;
const live: RunDetailRecipe[] = [{ id: ID, name: 'Flat white', unreadable: false }];
const gone: RunDetailRecipe[] = [{ id: ID, name: 'Flat white', deletedAt: Date.UTC(2026, 10, 24, 12), unreadable: false }];

const makeAgain = vi.fn<() => void>();
const mayMakeAgain = vi.fn<() => boolean>();
const openShot = vi.fn<(id: string) => void>();
const onSaveAsRecipe = vi.fn<(id: string) => void>();
const update = vi.fn<() => void>();
const edit = vi.fn<() => void>();
const takeOut = vi.fn<() => void>();
let host: ReturnType<typeof mount> | null = null;

function show(view: ReturnType<typeof runSection>, updateRecipe: { name: string; open: () => void } | null = { name: 'Flat white', open: update }, out: (() => void) | null = null): void {
	const recipeRun = view && {
		view,
		shotTime: () => '18:04',
		openShot,
		mayMakeAgain,
		makeAgain,
		edit: updateRecipe && { name: updateRecipe.name, open: edit },
		takeOut: out
	};
	host = mount(WithAppContext, {
		target: document.body,
		props: { app: {} as unknown as CremaApp, component: ShotDetail, props: { shot: row('shot:a'), recipeRun, updateRecipe, onSaveAsRecipe, phoneMenuOpen: layout.current } }
	});
	flushSync();
}
const section = (library: RunDetailRecipe[] | null, rows: (id: string) => ShotFields | undefined = row) => runSection(run, rows, library);
const byTest = <T extends HTMLElement>(id: string): T | null => document.querySelector<T>(`[data-testid="${id}"]`);
const text = (e: Element | null): string => (e?.textContent ?? '').replace(/\s+/g, ' ').trim();

beforeEach(() => {
	layout.current = false;
	mayMakeAgain.mockReturnValue(true);
});
afterEach(() => {
	if (host) unmount(host);
	host = null;
	document.body.innerHTML = '';
	vi.clearAllMocks();
});

describe('the Recipe section (§4.6)', () => {
	it('shows each step asked against measured, and opens the other shot of the run', () => {
		show(section(live));
		const parts = [...document.querySelectorAll('[data-testid="run-part"]')].map(text);
		expect(parts[0]).toContain('Example profile · 18.1 g → 36.4 g (asked 36 g) · 29 s');
		expect(parts[0]).toContain('this shot');
		expect(parts[1]).toContain('18:04');
		expect(parts[2]).toContain('Not run');
		expect(parts[2]).toContain('The run was ended before this step');
		expect(text(document.querySelector('.rsec-head'))).toBe('Recipe Flat white· Partial ended early · 3 min 10 s');
		document.querySelector<HTMLButtonElement>('[aria-label="Open the shot at 18:04"]')!.click();
		expect(openShot).toHaveBeenCalledExactlyOnceWith('shot:b');
	});

	it('Make again asks first and picks once; refused, it does nothing', async () => {
		show(section(live));
		mayMakeAgain.mockReturnValueOnce(false);
		byTest('make-again')!.click();
		await Promise.resolve();
		expect(makeAgain).not.toHaveBeenCalled();
		byTest('make-again')!.click();
		await Promise.resolve();
		expect(makeAgain).toHaveBeenCalledOnce();
		byTest('update-recipe-btn')!.click();
		expect(update).toHaveBeenCalledOnce();
	});

	it('Make again keeps unsaved edits unless the person discards them', async () => {
		show(section(live));
		const notes = document.querySelector('textarea')!;
		notes.value = 'Sweet';
		notes.dispatchEvent(new Event('input', { bubbles: true }));
		flushSync();
		byTest('make-again')!.click();
		await vi.waitFor(() => expect(confirm).toHaveBeenCalledOnce());
		await Promise.resolve();
		expect(makeAgain).not.toHaveBeenCalled();
		expect(notes.value).toBe('Sweet');
	});

	it('a deleted recipe says so and offers Save as recipe instead of Make again', () => {
		show(section(gone), null);
		expect(text(byTest('run-deleted'))).toBe(
			'Flat white was deleted on 24 Nov. This run keeps a frozen copy of the recipe as it was made: Shot → 36 g, then Shot → 36 g, then Steam 130 g milk.'
		);
		expect(byTest('make-again')).toBeNull();
		expect(byTest('update-recipe-btn')).toBeNull();
		byTest('run-save-as-recipe')!.click();
		expect(onSaveAsRecipe).toHaveBeenCalledExactlyOnceWith('shot:a');
	});

	it("a run of a built-in is named, isn't called deleted, and can be made again", () => {
		const library = getRecipeStore().detailRows;
		const { id, name } = builtinRecipes()[0];
		const view = runSection({ ...run, recipeId: id, recipeName: name, status: 'complete', endReason: undefined }, row, library)!;
		show(view, null);
		expect(text(document.querySelector('.rsec-head'))).toBe(`Recipe ${name}· Complete · 3 min 10 s`);
		expect(view.deleted).toBe(false);
		expect(view.makeAgain).toBe(id);
	});

	it("an unreadable library hides Make again and doesn't call the recipe deleted", () => {
		show(section(null), null);
		expect(byTest('run-deleted')).toBeNull();
		expect(byTest('make-again')).toBeNull();
	});

	it('on a phone it keeps the short words, and its menu rides the bar', () => {
		layout.current = true;
		show(section(gone), null);
		expect(text(byTest('run-deleted'))).toBe('Flat white was deleted on 24 Nov. This run keeps a frozen copy.');
		expect(document.querySelector('[aria-label="Recipe options"]')).toBeNull();
	});

	it.each([false, true])('its menu takes the shot out of the recipe, last (phone=%s)', (phone) => {
		layout.current = phone;
		show(section(live), undefined, takeOut);
		if (!phone) document.querySelector<HTMLButtonElement>('[aria-label="Recipe options"]')!.click();
		flushSync();
		const names = ['Edit Flat white', 'Save as a new recipe…', 'Not part of a recipe'];
		const items = [...document.querySelectorAll('button')].filter((b) => names.some((n) => text(b).startsWith(n)));
		expect(items.map((b) => names.findIndex((n) => text(b).startsWith(n)))).toEqual([0, 1, 2]);
		items[2].click();
		expect(takeOut).toHaveBeenCalledOnce();
	});

	it("a shot that can't be taken out isn't offered it", () => {
		show(section(live));
		document.querySelector<HTMLButtonElement>('[aria-label="Recipe options"]')!.click();
		flushSync();
		expect(text(document.querySelector('.rsec-menu'))).not.toContain('Not part of a recipe');
	});

	it('a shot outside a recipe has no section, and keeps its own Save as recipe', () => {
		show(null, null);
		expect(byTest('run-section')).toBeNull();
		expect(byTest('save-as-recipe-btn')).not.toBeNull();
	});
});

describe('a guided brew from before recipes (§4.5)', () => {
	it('shows its stage marks, and Make again only with one recipe of its name', () => {
		const shot = {
			...row('shot:old'),
			recipeName: 'Flat white',
			brewSeries: { samples: [], stageMarks: [{ stepIndex: 0, elapsedMs: 0, targetWaterG: 50 }, { stepIndex: 1, elapsedMs: 10_000 }] }
		} as unknown as StoredShot;
		const view = legacyRunSection(shot, live)!;
		expect(view.parts.map((p) => p.title)).toEqual(['Step 1', 'Step 2']);
		expect(view.makeAgain).toBe(ID);
		expect(legacyRunSection(shot, [...live, { id: 'recipe:twin', name: 'Flat white', unreadable: false }])!.makeAgain ?? null).toBeNull();
		expect(legacyRunSection({ ...shot, recipeName: undefined }, live)).toBeNull();
	});
});
