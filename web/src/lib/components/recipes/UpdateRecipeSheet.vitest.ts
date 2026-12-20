/**
 * "Update … from this" (recipes-unified §4.6, #863) through the real core:
 * what the sheet offers, and that only Update recipe writes, once, with one
 * Undo. Invented recipes only.
 */
import '#lib/testing/dom-stubs.js';
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { initTestWasm } from '#lib/testing/test-init.js';
import { resetStorageStateForTest } from '#lib/utils/storage.js';
import { dismissToast, getToasts } from '#lib/components/shared/toast.svelte.js';
import { getRecipeStore, resetRecipeStoreForTest } from '#lib/brew/recipes.svelte.js';
import { editRecipe, recipeDirty, type RecipeDocJson, type RunRecordJson } from '#lib/brew/recipe-doc.js';
import UpdateRecipeSheet from './UpdateRecipeSheet.svelte';

beforeAll(async () => {
	await initTestWasm();
});

const T = 1_700_000_000_000;
const ID = 'recipe:example';
const recipe = {
	v: 1,
	id: ID,
	name: 'Flat white',
	createdAt: T,
	updatedAt: T,
	steps: [
		{ id: 's_shot0001', kind: 'shot', profile: { type: 'profile', id: 'p-1', name: 'Example profile' }, yieldTarget: { mode: 'grams', value: 36 } },
		{ id: 's_steam001', kind: 'steam', milkG: 130 }
	]
} as RecipeDocJson;
const run = {
	id: 'run:1',
	recipeId: ID,
	recipeName: 'Flat white',
	recipe,
	startedAt: T,
	endedAt: T + 190_000,
	status: 'complete',
	parts: [
		{ kind: 'shot', stepId: 's_shot0001', status: 'done', shotId: 'shot:1' },
		{ kind: 'steam', stepId: 's_steam001', status: 'done', weighedG: 150 }
	]
} as RunRecordJson;
/** The cup was set to 40 g. */
const shot = { id: 'shot:1', yieldTarget: 40, metadata: { dose: 18.1, doseSource: 'scale', yieldOut: 40.4 } };

let component: ReturnType<typeof mount> | null = null;
const onClose = vi.fn<() => void>();

function open(shots: unknown[] = [shot]): void {
	component = mount(UpdateRecipeSheet, { target: document.body, props: { run, shots, from: '07:41', onClose } });
	flushSync();
}
function rows(): [string, boolean][] {
	return [...document.querySelectorAll('[data-testid="update-row"]')].map((r) => [
		[...r.querySelectorAll('.up-k, s, b, .up-note')].map((e) => e.textContent).join(' | '),
		r.querySelector('input')!.checked
	]);
}
const saveButton = (): HTMLButtonElement => document.querySelector('[data-testid="update-recipe-save"]')!;
function tap(el: HTMLElement): void {
	el.click();
	flushSync();
}
const steps = (): Record<string, unknown>[] => getRecipeStore().doc(ID)!.steps as Record<string, unknown>[];

beforeEach(() => {
	localStorage.clear();
	resetStorageStateForTest();
	resetRecipeStoreForTest();
	onClose.mockReset();
	getRecipeStore().putDoc(recipe);
});

afterEach(() => {
	if (component) void unmount(component);
	component = null;
	for (const t of getToasts()) dismissToast(t.id);
	document.body.innerHTML = '';
});

describe('Update … from this', () => {
	it("shows the core's rows with its ticks", () => {
		open();
		expect(document.querySelector('#up-title')!.textContent).toBe('Update Flat white from 07:41');
		expect(rows()).toEqual([
			['Dose | the profile’s | 18.1 g | weighed', false],
			['Yield | 36 g | 40 g | you set it for this cup', true],
			['Milk | 130 g | 150 g | weighed', false]
		]);
		expect(document.querySelector('[data-testid="update-note"]')!.textContent).toContain('Grind isn’t on a recipe');
	});

	it('Cancel, Escape and the scrim write nothing', () => {
		const put = vi.spyOn(getRecipeStore(), 'putDoc');
		open();
		const cancel = [...document.querySelectorAll('button')].find((b) => b.textContent === 'Cancel')!;
		tap(cancel);
		window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
		tap(document.querySelector<HTMLElement>('.up-scrim')!);
		expect(onClose).toHaveBeenCalledTimes(3);
		expect(put).not.toHaveBeenCalled();
	});

	it('Update recipe is one save of the ticked rows, and Undo puts them all back', () => {
		const before = getRecipeStore().doc(ID)!;
		const put = vi.spyOn(getRecipeStore(), 'putDoc');
		open();
		tap(document.querySelectorAll<HTMLInputElement>('[data-testid="update-row"] input')[2]);
		tap(saveButton());
		expect(put).toHaveBeenCalledOnce();
		expect(onClose).toHaveBeenCalledOnce();
		expect(steps()[0]).toMatchObject({ yieldTarget: { mode: 'grams', value: 40 } });
		expect(steps()[0].doseG ?? null).toBeNull();
		expect(steps()[1]).toMatchObject({ milkG: 150 });
		const [toast] = getToasts();
		expect(toast.message).toBe('Flat white updated');
		toast.action!.run();
		expect(recipeDirty(before, getRecipeStore().doc(ID)!)).toBe(false);
	});

	it('Undo leaves a later edit alone', () => {
		const now = vi.spyOn(Date, 'now').mockReturnValue(T + 1);
		open();
		tap(saveButton());
		now.mockReturnValue(T + 2);
		const store = getRecipeStore();
		store.putDoc(editRecipe(store.doc(ID)!, { type: 'setName', content: { name: 'Morning' } }).doc);
		getToasts()[0].action!.run();
		now.mockRestore();
		expect(store.doc(ID)!.name).toBe('Morning');
		expect(steps()[0]).toMatchObject({ yieldTarget: { value: 40 } });
		expect(getToasts().at(-1)!.kind).toBe('error');
	});

	it('a recipe edited while the sheet is open shows its new list before anything is written', () => {
		open();
		const store = getRecipeStore();
		const edited = editRecipe(store.doc(ID)!, {
			type: 'setStepField',
			content: { id: 's_shot0001', field: { type: 'shotYield', content: { yieldTarget: { mode: 'grams', value: 38 } } } }
		} as Parameters<typeof editRecipe>[1]);
		store.putDoc(edited.doc);
		flushSync();
		tap(saveButton());
		expect(onClose).not.toHaveBeenCalled();
		expect(steps()[0]).toMatchObject({ yieldTarget: { value: 38 } });
		expect(rows()[1]).toEqual(['Yield | 38 g | 40 g | you set it for this cup', false]);
	});

	it('a missing, edited or odd shot row never breaks the sheet', () => {
		open([]);
		expect(rows()).toEqual([['Milk | 130 g | 150 g | weighed', false]]);
		expect(saveButton().disabled).toBe(true);
		expect(document.body.textContent).toContain('isn’t in History any more');
		for (const odd of [{ id: 'shot:1' }, { id: 'shot:1', yieldTarget: 'x', metadata: { dose: null, yieldOut: -1 } }]) {
			void unmount(component!);
			open([odd]);
			expect(rows()).toHaveLength(1);
		}
	});

	it('a recipe deleted meanwhile is not brought back', () => {
		open();
		getRecipeStore().remove(ID);
		flushSync();
		tap(saveButton());
		expect(getRecipeStore().doc(ID)).toBeNull();
		expect(getRecipeStore().isGone(ID)).toBe(true);
		expect(getToasts()[0].message).toBe('This recipe was deleted');
	});
});
