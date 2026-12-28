/**
 * Save as recipe, New recipe and the recipe import (recipes-unified §5.3,
 * §6.1, §7.3, R11) through the real core: what each sheet offers, and what
 * it writes. Invented recipes and profiles only.
 */

import '#lib/testing/dom-stubs.js';
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';

vi.mock('$app/navigation', () => ({
	goto: vi.fn(async () => {}),
	afterNavigate: () => {},
	beforeNavigate: () => {}
}));

import { initTestWasm } from '#lib/testing/test-init.js';
import { resetStorageStateForTest } from '#lib/utils/storage.js';
import { dismissToast, getToasts } from '#lib/components/shared/toast.svelte.js';
import { getRecipeStore, resetRecipeStoreForTest } from '#lib/brew/recipes.svelte.js';
import { blankRecipeDoc, editRecipe, mintRecipeId, recipeShareFormats, type RecipeDocJson } from '#lib/brew/recipe-doc.js';
import { StepKindName } from '#lib/core/crema-core.js';
import { getProfileStore } from '#lib/profiles/index.js';
import { blankProfile } from '#lib/profiles/model.js';
import SaveAsRecipeSheet from './SaveAsRecipeSheet.svelte';
import RecipeImportSheet from './RecipeImportSheet.svelte';
import NewRecipeSheet from './NewRecipeSheet.svelte';

beforeAll(async () => {
	await initTestWasm();
});

let component: ReturnType<typeof mount> | null = null;
const onClose = vi.fn<() => void>();

// eslint-disable-next-line @typescript-eslint/no-explicit-any -- any sheet, its props checked by the tests' use
function render(C: any, props: Record<string, unknown>): HTMLElement {
	component = mount(C, { target: document.body, props: { onClose, ...props } });
	flushSync();
	return document.body;
}

beforeEach(() => {
	localStorage.clear();
	resetStorageStateForTest();
	resetRecipeStoreForTest();
	onClose.mockReset();
});

afterEach(() => {
	if (component) unmount(component);
	component = null;
	for (const t of getToasts()) dismissToast(t.id);
	document.body.innerHTML = '';
});

const END = 1_700_000_000_000;
const shot = {
	id: 'shot:1',
	completedAt: END,
	profileId: 'p-example',
	profileName: 'Example profile',
	metadata: { dose: 18 },
	yieldTarget: 36
};

describe('Save as recipe', () => {
	it('saves the ticked parts as a new recipe and never more', () => {
		const onSaved = vi.fn<(d: RecipeDocJson) => void>();
		const root = render(SaveAsRecipeSheet, { source: { kind: 'shot', shot }, from: 'the shot at 07:41', onSaved });
		const rows = root.querySelectorAll('[data-testid="save-row"]');
		expect(rows).toHaveLength(1);
		expect(rows[0].querySelector<HTMLInputElement>('input')!.checked).toBe(true);
		const name = root.querySelector<HTMLInputElement>('[data-testid="save-name"]')!;
		expect(name.placeholder).toBe('Espresso');
		root.querySelector<HTMLButtonElement>('[data-testid="save-recipe"]')!.click();
		flushSync();
		const doc = onSaved.mock.calls[0][0];
		expect(getRecipeStore().doc(doc.id)?.steps).toHaveLength(1);
		expect(onClose).toHaveBeenCalledOnce();
	});

	it('unticking every part leaves nothing to save', () => {
		const root = render(SaveAsRecipeSheet, { source: { kind: 'shot', shot }, from: 'the shot' });
		const box = root.querySelector<HTMLInputElement>('[data-testid="save-row"] input')!;
		box.click();
		flushSync();
		expect(root.querySelector<HTMLButtonElement>('[data-testid="save-recipe"]')!.disabled).toBe(true);
	});

	it("says why a row can't be saved", () => {
		const root = render(SaveAsRecipeSheet, { source: { kind: 'shot', shot: { ...shot, profileId: null } }, from: 'the shot' });
		expect(root.textContent).toContain('The shot has no profile');
		expect(root.querySelector<HTMLButtonElement>('[data-testid="save-recipe"]')!.disabled).toBe(true);
	});
});

describe('New recipe', () => {
	it('By hand starts a hand brew for the method, with one pour', () => {
		const onPick = vi.fn<(d: RecipeDocJson) => void>();
		const root = render(NewRecipeSheet, { onPick });
		const tile = [...root.querySelectorAll('button')].find((b) => b.textContent?.trim() === 'AeroPress')!;
		tile.click();
		const doc = onPick.mock.calls[0][0] as RecipeDocJson & { brew: { method: string }; steps: unknown[] };
		expect(doc.brew.method).toBe('aeropress');
		expect(doc.steps).toHaveLength(1);
	});

	it('asks for a profile only for a drink with a shot', () => {
		const profiles = vi.spyOn(getProfileStore(), 'all', 'get').mockReturnValue([]);
		const active = vi.spyOn(getProfileStore(), 'activeId', 'get').mockReturnValue(null);
		const onPick = vi.fn<(d: RecipeDocJson) => void>();
		const root = render(NewRecipeSheet, { onPick });
		const pick = (name: string) => [...root.querySelectorAll('button')].find((b) => b.textContent?.trim().startsWith(name))!.click();
		pick('Hot chocolate');
		pick('Babyccino');
		expect(onPick).toHaveBeenCalledTimes(2);
		pick('Flat white');
		expect(onPick).toHaveBeenCalledTimes(2);
		expect(getToasts().at(-1)?.message).toContain('Add a profile first');
		profiles.mockRestore();
		active.mockRestore();
	});

	it('a milk drink opens with its Steam step (#856)', () => {
		getProfileStore().save({ ...blankProfile(), id: 'profile:example', name: 'Example', dose: 18, yieldOut: 36 });
		const onPick = vi.fn<(d: RecipeDocJson) => void>();
		const root = render(NewRecipeSheet, { onPick });
		const tile = (name: string) => [...root.querySelectorAll('button')].find((b) => b.textContent?.trim().startsWith(name))!;
		tile('Flat white').click();
		tile('Hot chocolate').click();
		const steps = onPick.mock.calls.map(([d]) => (d as unknown as { steps: { kind: string; milkG?: number }[] }).steps);
		expect(steps.map((all) => all.map((s) => s.kind))).toEqual([['shot', 'steam'], ['steam', 'instruction']]);
		expect(steps[0][1].milkG).toBe(130);
	});
});

describe('Crema share and import', () => {
	function shared(): { text: string; fileName: string; doc: RecipeDocJson } {
		let doc = blankRecipeDoc(mintRecipeId(), 1);
		doc = editRecipe(doc, { type: 'addStep', content: { kind: StepKindName.Bloom, method: 'v60' } }).doc;
		doc = editRecipe(doc, { type: 'setName', content: { name: 'Example V60' } }).doc;
		const plan = recipeShareFormats(doc).formats[0].file!;
		return { text: plan.text, fileName: plan.fileName, doc };
	}

	const rowsOf = (root: HTMLElement): string[] =>
		[...root.querySelectorAll<HTMLElement>('[data-testid="import-row"]')].map((r) => {
			const [what, theirs, ours] = [...r.querySelectorAll('span')].slice(1).map((c) => c.textContent);
			return `${r.dataset.kind} ${what} | ${theirs} | ${ours}`;
		});

	it('the share file imports as a new recipe with a fresh id, without loading anything', () => {
		const { text, fileName, doc } = shared();
		expect(fileName).toBe('Example V60.crema-recipe.json');
		const onImported = vi.fn<(d: RecipeDocJson) => void>();
		const root = render(RecipeImportSheet, { text, fileName, onImported });
		expect(root.textContent).toContain('Import never loads it on Brew');
		root.querySelector<HTMLButtonElement>('[data-testid="import-apply"]')!.click();
		flushSync();
		const imported = onImported.mock.calls[0][0];
		expect(imported.id).not.toBe(doc.id);
		expect(getRecipeStore().doc(imported.id)?.name).toBe('Example V60');
	});

	it('a recipe with two profiles brings both, and says which step is skipped', () => {
		const v2 = (title: string) => ({
			version: '2', title, notes: '', author: '', beverage_type: 'espresso', target_volume: 0, target_weight: 36,
			target_volume_count_start: 0, tank_temperature: 0,
			steps: [{ name: 'Pull', temperature: 92, sensor: 'coffee', pump: 'pressure', transition: 'fast', pressure: 9, seconds: 25, volume: 0 }]
		});
		const shot = (id: string) => ({ kind: 'shot', profile: { type: 'profile', id, name: id } });
		const text = JSON.stringify({
			format: 'crema.recipe', version: 1, refs: {},
			profiles: ['a', 'b'].map((id) => ({ id, profile: v2(`Import ${id}`) })),
			recipe: { v: 1, id: 'recipe:x', name: 'Two shots', steps: [shot('a'), shot('b'), { kind: 'flush', label: 'Flush' }] }
		});
		const onImported = vi.fn<(d: RecipeDocJson) => void>();
		const root = render(RecipeImportSheet, { text, fileName: 'x.crema-recipe.json', onImported });
		const said = rowsOf(root);
		expect(said).toContain('new Profile | Import a · in the file | new: added to Profiles');
		expect(said).toContain('info Step 3 | Flush · from a newer Crema | kept as it is, skipped when run here');
		root.querySelector<HTMLButtonElement>('[data-testid="import-apply"]')!.click();
		flushSync();
		const steps = onImported.mock.calls[0][0].steps as { profile?: { id: string } }[];
		const names = steps.slice(0, 2).map((s) => getProfileStore().get(s.profile!.id)?.name);
		expect(names).toEqual(['Import a', 'Import b']);
	});

	it('keeps a coffee with no open bag as what the recipe is usually made with', () => {
		const file = JSON.parse(shared().text);
		file.recipe.usually = { coffee: { coffeeKey: 'k', name: 'Example coffee', roaster: 'Example roaster' }, grinderId: null };
		const onImported = vi.fn<(d: RecipeDocJson) => void>();
		const root = render(RecipeImportSheet, { text: JSON.stringify(file), fileName: 'x.crema-recipe.json', onImported });
		expect(rowsOf(root)).toContain('info Coffee | Example coffee · Example roaster | no open bag: kept as Usually with');
		root.querySelector<HTMLButtonElement>('[data-testid="import-apply"]')!.click();
		expect(onImported.mock.calls[0][0].usually).toMatchObject({ coffee: { name: 'Example coffee', roaster: 'Example roaster' } });
	});

	it('a clash gets "(2)"', () => {
		const { text, fileName, doc } = shared();
		getRecipeStore().putDoc(doc);
		const root = render(RecipeImportSheet, { text, fileName });
		expect(root.querySelector('[data-testid="import-name"]')?.textContent).toBe('Example V60 (2)');
		expect(rowsOf(root)).toContain('warn Name | Example V60 | you have one: imports as “Example V60 (2)”');
	});

	it('a library that cannot be written says so, and nothing claims it was imported', () => {
		const { text, fileName } = shared();
		const put = vi.spyOn(getRecipeStore(), 'putDoc').mockReturnValue(false);
		const onImported = vi.fn<(d: RecipeDocJson) => void>();
		const root = render(RecipeImportSheet, { text, fileName, onImported });
		root.querySelector<HTMLButtonElement>('[data-testid="import-apply"]')!.click();
		expect(getToasts().at(-1)?.message).toBe("Couldn't write the library");
		expect(onImported).not.toHaveBeenCalled();
		put.mockRestore();
	});

	it('a recipe this build cannot read is stored, and not opened in the editor', () => {
		const text = JSON.stringify({
			id: 'local-example', name: 'Example filter', dose_g: 15, ratio: '1:16', water_ratio: 240, pour_count: 1,
			pours: [{ id: 0, volume_ml: 240, temperature_c: 93, pattern: 1, flow_rate: 3, pause_s: 0 }]
		});
		const onImported = vi.fn<(d: RecipeDocJson) => void>();
		const put = vi.spyOn(getRecipeStore(), 'putDoc');
		const root = render(RecipeImportSheet, { text, fileName: 'x.json', onImported });
		expect(rowsOf(root).at(-1)).toContain('Crema can’t guide xBloom recipes yet');
		root.querySelector<HTMLButtonElement>('[data-testid="import-apply"]')!.click();
		expect(put).toHaveBeenCalledOnce();
		expect(onImported).not.toHaveBeenCalled();
		put.mockRestore();
	});

	it('asks which profile is meant, and waits for the answer', () => {
		const text = JSON.stringify({ id: 1, name: 'Example', profileTitle: 'Nobody has this' });
		getProfileStore().save({ ...blankProfile(), id: 'profile:example', name: 'Example', dose: 18, yieldOut: 36 });
		const onImported = vi.fn<(d: RecipeDocJson) => void>();
		const root = render(RecipeImportSheet, { text, fileName: 'x.json', onImported });
		const selects = root.querySelectorAll<HTMLSelectElement>('[data-testid="import-choice"]');
		expect(selects).toHaveLength(1);
		const [select] = selects;
		const button = root.querySelector<HTMLButtonElement>('[data-testid="import-apply"]')!;
		const labels = [...select.options].map((o) => o.textContent);
		expect(labels[0]).toBe('not in the file: choose one');
		expect(labels.at(-1)).toBe('Import without it');
		expect(select.selectedIndex).toBe(0);
		expect(button.disabled).toBe(true);
		const pick = (i: number) => {
			select.selectedIndex = i;
			select.dispatchEvent(new Event('change', { bubbles: true }));
			flushSync();
		};
		pick(labels.length - 1);
		expect(button.disabled).toBe(false);
		pick(labels.indexOf('Example'));
		button.click();
		const [step] = onImported.mock.calls[0][0].steps as { profile: { id: string } }[];
		expect(step.profile.id).toBe('profile:example');
	});

	it('a file from a newer Crema is refused whole', () => {
		const file = JSON.parse(shared().text);
		file.version = 2;
		const root = render(RecipeImportSheet, { text: JSON.stringify(file), fileName: 'x.crema-recipe.json' });
		expect(root.querySelector('[data-testid="import-error"]')?.textContent).toBe('Needs a newer Crema');
		expect(root.querySelector<HTMLButtonElement>('[data-testid="import-apply"]')!.disabled).toBe(true);
	});
});
