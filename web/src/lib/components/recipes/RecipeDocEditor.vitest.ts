/**
 * The one recipe editor (recipes-unified §6.2, R11): every change is a
 * core op on a draft, Remove offers Undo, nothing saves until Save, and
 * every way out with changes asks once. Real core, invented recipes.
 */

import '#lib/testing/dom-stubs.js';
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, tick, unmount } from 'svelte';

const shell = vi.hoisted(() => ({ doseScale: { remembered: false, state: 'idle' } }));
/** The grinder connected and linked to a record, with what it is set to. */
const linked = vi.hoisted(() => ({ id: null as string | null, live: null as object | null }));
vi.mock('#lib/shell/app-context.js', () => ({
	getCremaAppContext: () => () => ({
		app: {
			state: { current: shell },
			grinderSettingsFor: (id: string) => (id === linked.id ? linked.live : null),
			grinderPresetsFor: (id: string) => (id === linked.id ? [] : null)
		}
	})
}));
vi.mock('$app/navigation', () => ({
	goto: vi.fn(async () => {}),
	afterNavigate: () => {},
	beforeNavigate: () => {}
}));

import { initTestWasm } from '#lib/testing/test-init.js';
import { resetStorageStateForTest } from '#lib/utils/storage.js';
import { dismissConfirm, getActiveDialog } from '#lib/components/shared/confirm-dialog.svelte.js';
import { resetRecipeStoreForTest } from '#lib/brew/recipes.svelte.js';
import { getToasts, dismissToast } from '#lib/components/shared/toast.svelte.js';
import { getRecipeStore } from '#lib/brew/recipes.svelte.js';
import { blankRecipeDoc, editRecipe, mintRecipeId, type RecipeDocJson } from '#lib/brew/recipe-doc.js';
import { DeviceRole, StepKindName } from '#lib/core/crema-core.js';
import { getBeanStore } from '#lib/bean/index.js';
import { ContainerShape, UsualScale } from '#lib/bean/container.js';
import RecipeDocEditor from './RecipeDocEditor.svelte';

beforeAll(async () => {
	await initTestWasm();
});

let component: ReturnType<typeof mount> | null = null;
const onClose = vi.fn<() => void>();

/** A V60 with a bloom and a pour, stored. */
function v60(): RecipeDocJson {
	let doc = blankRecipeDoc(mintRecipeId(), 1);
	doc = editRecipe(doc, { type: 'addStep', content: { kind: StepKindName.Bloom, method: 'v60' } }).doc;
	doc = editRecipe(doc, { type: 'addStep', content: { kind: StepKindName.Pour } }).doc;
	return editRecipe(doc, { type: 'setName', content: { name: 'Example V60' } }).doc;
}

function open(doc: RecipeDocJson, isNew = false): HTMLElement {
	component = mount(RecipeDocEditor, { target: document.body, props: { doc, isNew, onClose } });
	flushSync();
	return document.body;
}

const steps = (root: HTMLElement) => [...root.querySelectorAll('[data-testid="recipe-step"]')];
const saveBtn = (root: HTMLElement) => root.querySelector<HTMLButtonElement>('[data-testid="recipe-save"]')!;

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
	const d = getActiveDialog();
	if (d) dismissConfirm(d.options);
	document.body.innerHTML = '';
});

describe('RecipeDocEditor', () => {
	it('makes a read-only built-in a favorite at once, and a recipe of your own on Save (X108)', () => {
		const store = getRecipeStore();
		const V60 = 'builtin:hoffmann-ultimate-v60';
		const toggle = () => document.querySelector<HTMLButtonElement>('[aria-label="Favorite"]')!;
		open(store.doc(V60)!);
		expect(toggle().matches(':disabled')).toBe(false);
		toggle().click();
		flushSync();
		expect(store.isFavorite(V60)).toBe(true);
		expect(toggle().getAttribute('aria-checked') ?? toggle().getAttribute('aria-pressed')).toBe('true');
		unmount(component!);

		const own = v60();
		store.putDoc(own);
		const root = open(own);
		toggle().click();
		flushSync();
		expect(store.isFavorite(own.id as string)).toBe(false);
		saveBtn(root).click();
		expect(store.doc(own.id as string)!.pinRank).toBe(1);
	});

	describe('the icon (#1378)', () => {
		const at = (id: string) => document.querySelector<HTMLElement>(`[data-testid="${id}"]`);
		const tap = (id: string) => {
			at(id)!.click();
			flushSync();
		};
		const shown = () => at('recipe-icon')!;

		it('is picked from a sheet, stored on Save, and given back to the method by Automatic', () => {
			const doc = v60();
			getRecipeStore().putDoc(doc);
			const root = open(doc);
			expect(shown().textContent).toContain('Automatic');
			expect(shown().querySelector('[data-icon]')!.getAttribute('data-icon')).toBe('plain');

			tap('recipe-icon');
			expect((at('icon-auto') as HTMLInputElement).checked).toBe(true);
			tap('icon-sun');
			expect((at('icon-sun') as HTMLInputElement).checked).toBe(true);
			expect((at('icon-auto') as HTMLInputElement).checked).toBe(false);
			expect(shown().textContent).toContain('Morning');
			expect(root.querySelector('.rde-hero-icon [data-icon]')!.getAttribute('data-icon')).toBe('sun');
			tap('icon-done');
			saveBtn(root).click();
			expect(getRecipeStore().doc(doc.id)!.icon).toEqual({ type: 'glyph', name: 'sun' });

			tap('recipe-icon-edit');
			tap('icon-auto');
			expect(shown().textContent).toContain('Automatic');
			saveBtn(root).click();
			expect(getRecipeStore().doc(doc.id)!.icon ?? null).toBeNull();
		});

		it('says so when a newer Crema picked it, and marks no choice', () => {
			open({ ...v60(), icon: { type: 'glyph', name: 'teapot-9000' } });
			expect(shown().textContent).toContain('Not in this version');
			tap('recipe-icon');
			expect(document.querySelectorAll('[data-testid="recipe-icon-sheet"] input:checked')).toHaveLength(0);
		});
	});

	describe('the Grinder settings group (#861)', () => {
		const group = (root: HTMLElement) => [...root.querySelectorAll<HTMLElement>('[data-testid="recipe-grinder-settings"]')];
		const input = (root: HTMLElement, name: string) => root.querySelector<HTMLInputElement>(`input[aria-label$="${name}"]`)!;
		const type = (el: HTMLInputElement, text: string) => {
			el.value = text;
			el.dispatchEvent(new FocusEvent('blur'));
			flushSync();
		};
		const stored = (id: string) => getRecipeStore().doc(id)!.grinderSettings;
		const withSettings = (model: string, settings: object) =>
			editRecipe(v60(), { type: 'setGrinderSettings', content: { model, settingsJson: JSON.stringify(settings) } }).doc;

		beforeEach(() => {
			getBeanStore().clearAll();
			linked.id = linked.live = null;
		});

		it('is there only for a grinder Crema can set', () => {
			getBeanStore().addGrinder('', 'niche-zero');
			expect(group(open(v60()))).toHaveLength(0);
		});

		it('stores what is typed, within the range, on Save only', () => {
			getBeanStore().addGrinder('', 'bookoo-motto-80');
			const doc = v60();
			const root = open(doc);
			expect(group(root)).toHaveLength(1);
			expect(group(root)[0].textContent).toContain('Not connected');
			expect(group(root)[0].querySelector('button')!.disabled).toBe(true);
			type(input(root, 'grind rpm'), '9000');
			expect(input(root, 'grind rpm').value).toBe('1500');
			type(input(root, 'feed rpm'), '30');
			expect(getRecipeStore().doc(doc.id)).toBeNull();
			saveBtn(root).click();
			expect(stored(doc.id)).toEqual([{ grinderModel: 'bookoo-motto-80', settings: { grindRpm: 1500, feedRpm: 30 } }]);
		});

		it("takes the connected grinder's current settings", () => {
			const motto = getBeanStore().addGrinder('', 'bookoo-motto-80')!;
			Object.assign(linked, { id: motto.id, live: { grindRpm: 900, feedRpm: 40 } });
			const doc = v60();
			const root = open(doc);
			expect(group(root)[0].textContent).toContain('Connected');
			group(root)[0].querySelector('button')!.click();
			flushSync();
			saveBtn(root).click();
			expect(stored(doc.id)).toEqual([{ grinderModel: 'bookoo-motto-80', settings: { grindRpm: 900, feedRpm: 40 } }]);
		});

		it("shows settings for a grinder that isn't in Devices, so they can be cleared", () => {
			getBeanStore().addGrinder('', 'niche-zero');
			const doc = withSettings('bookoo-motto-80', { grindRpm: 1200 });
			const root = open(doc);
			expect(group(root)).toHaveLength(1);
			expect(group(root)[0].textContent).toContain('BOOKOO Motto 80');
			expect(group(root)[0].textContent).toContain('Not on Devices');
			expect(root.querySelector('.rde-issues')).toBeNull();
			type(input(root, 'grind rpm'), '');
			expect(group(root)).toHaveLength(0);
			saveBtn(root).click();
			expect(stored(doc.id) ?? []).toEqual([]);
		});

		it("shows settings for a grinder Crema can't set, with a Clear (X58(3))", () => {
			const doc = withSettings('niche-zero', { grindRpm: 600 });
			const root = open(doc);
			expect(group(root)).toHaveLength(1);
			expect(group(root)[0].textContent).toContain('Niche Zero');
			expect(group(root)[0].textContent).toContain("Crema can't set this grinder");
			expect(group(root)[0].textContent).toContain('600 rpm');
			expect(root.querySelector('.rde-issues')).toBeNull();
			group(root)[0].querySelector<HTMLButtonElement>('button[aria-label="Clear the settings for Niche Zero"]')!.click();
			flushSync();
			expect(group(root)).toHaveLength(0);
			saveBtn(root).click();
			expect(stored(doc.id) ?? []).toEqual([]);
		});
	});

	it('a Steam step: by milk with its type and jug, or for a time (#856)', async () => {
		getBeanStore().clearAll();
		getBeanStore().addContainer({ name: 'Small jug', emptyG: 226, capacityG: 350, shape: ContainerShape.Jug, usualScale: UsualScale.Any, usualContents: 'milk' });
		const root = open(editRecipe(blankRecipeDoc(mintRecipeId(), 1), { type: 'addStep', content: { kind: StepKindName.Steam } }).doc);
		const sheet = () => root.querySelector<HTMLElement>('.ss')!;
		const press = async (name: string) => {
			[...sheet().querySelectorAll('button')].find((b) => b.textContent?.trim().startsWith(name))!.click();
			flushSync();
			await tick();
		};
		const rows = () => [...sheet().querySelectorAll('.ss-l')].map((l) => l.textContent?.trim());
		steps(root)[0].querySelector<HTMLButtonElement>('.rde-step-main')!.click();
		flushSync();
		await press('By milk');
		expect(rows()).toEqual(expect.arrayContaining(['Milk', 'Milk type', 'Finish', 'Jug', 'Steam time', 'Steam heater']));
		const type = sheet().querySelector('select')!;
		type.value = 'oat';
		type.dispatchEvent(new Event('change', { bubbles: true }));
		flushSync();
		// Oat scorches sooner: its own finish.
		expect(sheet().textContent).toMatch(/55\s*°C/);
		sheet().querySelector<HTMLButtonElement>('[data-testid="recipe-step-jug"]')!.click();
		flushSync();
		await press('Small jug');
		expect(sheet().querySelector('[data-testid="recipe-step-jug"]')?.textContent).toContain('Small jug');
		expect(steps(root)[0].textContent).toContain('Oat · Small jug');
		await press('For a time');
		expect(rows()).not.toContain('Milk');
		expect(steps(root)[0].textContent).not.toContain('Oat');
	});

	it('draws the hand brew and one row per step from the core view', () => {
		const root = open(v60());
		expect(root.textContent).toContain('Hand brew');
		expect(steps(root)).toHaveLength(2);
		expect(saveBtn(root).disabled).toBe(true);
	});

	it('Remove takes the step out at once, and Undo puts it back', () => {
		const root = open(v60());
		steps(root)[0].querySelector<HTMLButtonElement>('[data-testid="recipe-step-remove"]')!.click();
		flushSync();
		expect(steps(root)).toHaveLength(1);
		expect(saveBtn(root).disabled).toBe(false);
		const undo = getToasts().find((t) => t.action?.label === 'Undo');
		expect(undo).toBeDefined();
		undo!.action!.run();
		flushSync();
		expect(steps(root)).toHaveLength(2);
		expect(saveBtn(root).disabled).toBe(true);
	});

	it('"Weigh on" shows where there is a choice: a dose scale, and no machine step (#877)', () => {
		const row = () => [...document.querySelectorAll('.st-row')].find((r) => r.textContent?.includes('Weigh on'));
		const pick = (label: string) => [...row()!.querySelectorAll('button')].find((b) => b.textContent === label)!;
		const doc = v60();
		open(doc);
		expect(row(), 'no dose scale: nothing to choose').toBeUndefined();
		unmount(component!);
		document.body.innerHTML = '';

		shell.doseScale.remembered = true;
		try {
			const root = open(doc);
			expect(pick('Brew scale').getAttribute('aria-pressed')).toBe('true');
			expect(root.textContent).toContain('with its cup scale');
			pick('Dose scale').click();
			flushSync();
			expect(pick('Dose scale').getAttribute('aria-pressed')).toBe('true');
			expect(root.textContent).toContain('with its dose scale');
			saveBtn(root).click();
			flushSync();
		} finally {
			shell.doseScale.remembered = false;
		}
		const stored = getRecipeStore().doc(doc.id)!;
		expect(stored.weighOn).toBe(DeviceRole.DoseScale);
		unmount(component!);
		document.body.innerHTML = '';

		// The recipe uses it, so the row stays without one set up, until a step needs the machine.
		const root = open(stored);
		expect(pick('Dose scale').getAttribute('aria-pressed')).toBe('true');
		root.querySelector<HTMLButtonElement>('[data-testid="recipe-add-step"]')!.click();
		flushSync();
		[...root.querySelectorAll<HTMLButtonElement>('[data-testid="recipe-add-sheet"] button')].find((b) => b.textContent?.trim() === 'Hot water')!.click();
		flushSync();
		expect(row()).toBeUndefined();
	});

	it('moves a step down, keeping its id', () => {
		const doc = v60();
		const root = open(doc);
		const labels = () => steps(root).map((s) => s.querySelector('.rde-step-label')?.textContent);
		expect(labels()).toEqual(['Bloom', 'Pour']);
		root.querySelector<HTMLButtonElement>('[aria-label="Move Bloom down"]')!.click();
		flushSync();
		expect(labels()).toEqual(['Pour', 'Bloom']);
	});

	it('adds a step from the Add a step sheet and opens its sheet', () => {
		const root = open(v60());
		root.querySelector<HTMLButtonElement>('[data-testid="recipe-add-step"]')!.click();
		flushSync();
		const sheet = root.querySelector('[data-testid="recipe-add-sheet"]')!;
		const wait = [...sheet.querySelectorAll('button')].find((b) => b.textContent?.trim() === 'Wait')!;
		wait.click();
		flushSync();
		expect(steps(root)).toHaveLength(3);
		expect(root.querySelector('[data-testid="recipe-step-sheet"]')).not.toBeNull();
	});

	it('saves only on Save, through the store', () => {
		const doc = v60();
		getRecipeStore().putDoc(doc);
		const root = open(doc);
		const name = root.querySelector<HTMLInputElement>('[data-testid="recipe-name"]')!;
		name.value = 'Renamed V60';
		name.dispatchEvent(new Event('change', { bubbles: true }));
		flushSync();
		expect(getRecipeStore().doc(doc.id)?.name).toBe('Example V60');
		saveBtn(root).click();
		flushSync();
		expect(getRecipeStore().doc(doc.id)?.name).toBe('Renamed V60');
		expect(onClose).toHaveBeenCalledOnce();
	});

	it('a new recipe can be saved as it is', () => {
		const doc = v60();
		const root = open(doc, true);
		expect(saveBtn(root).disabled).toBe(false);
		saveBtn(root).click();
		flushSync();
		expect(getToasts().map((t) => t.message)).toEqual(['Saved Example V60']);
		expect(getRecipeStore().doc(doc.id)).not.toBeNull();
	});

	it('leaving a new recipe asks only once it holds something (#602)', async () => {
		const cancel = (root: HTMLElement) => [...root.querySelectorAll('button')].find((b) => b.textContent?.trim() === 'Cancel')!.click();
		let root = open(blankRecipeDoc(mintRecipeId(), 1), true);
		expect(saveBtn(root).disabled, 'nothing to save either').toBe(true);
		cancel(root);
		await tick();
		expect(getActiveDialog()).toBeNull();
		expect(onClose).toHaveBeenCalledOnce();

		unmount(component!);
		document.body.innerHTML = '';
		onClose.mockReset();
		root = open(v60(), true);
		cancel(root);
		await tick();
		expect(getActiveDialog()).not.toBeNull();
		expect(onClose).not.toHaveBeenCalled();
	});

	it('leaving with changes asks once; keeping them stays open', async () => {
		const root = open(v60());
		steps(root)[0].querySelector<HTMLButtonElement>('[data-testid="recipe-step-remove"]')!.click();
		flushSync();
		[...root.querySelectorAll('button')].find((b) => b.textContent?.trim() === 'Cancel')!.click();
		await tick();
		const d = getActiveDialog();
		expect(d).not.toBeNull();
		dismissConfirm(d!.options);
		await tick();
		await tick();
		expect(onClose).not.toHaveBeenCalled();
	});

	it('Back names where it returns to', () => {
		component = mount(RecipeDocEditor, { target: document.body, props: { doc: v60(), backLabel: 'History', onClose } });
		flushSync();
		expect(document.body.querySelector('.rde-back')?.textContent?.trim()).toBe('History');
	});

	it('leaving without changes closes at once', () => {
		const root = open(v60());
		[...root.querySelectorAll('button')].find((b) => b.textContent?.trim() === 'Cancel')!.click();
		flushSync();
		expect(getActiveDialog()).toBeNull();
		expect(onClose).toHaveBeenCalledOnce();
	});
});
