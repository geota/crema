/**
 * The recipe editor keeps a draft until Save (#649): the scrim, Escape, ×
 * and Cancel ask "Discard unsaved changes?" when the draft has changes and
 * close at once when it has none; a link or a tab change while it is open
 * is held too. Before the fix every way out dropped the draft silently.
 */

import '#lib/testing/dom-stubs.js';
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, tick, unmount } from 'svelte';

const nav = vi.hoisted(() => ({ hooks: [] as ((n: unknown) => void)[], goto: vi.fn(async () => {}) }));
vi.mock('$app/navigation', () => ({
	goto: nav.goto,
	afterNavigate: () => {},
	beforeNavigate: (fn: (n: unknown) => void) => nav.hooks.push(fn)
}));

import type { BrewRecipe } from '#lib/core/crema-core.js';
import { BrewStepKind, StepAdvance } from '#lib/core/crema-core.js';
import { initTestWasm } from '#lib/testing/test-init.js';
import { changeEveryField } from '#lib/testing/edit-every-field.js';
import { dismissConfirm, getActiveDialog } from '#lib/components/shared/confirm-dialog.svelte.js';
import { hasUnsavedEdits } from '#lib/beans/unsaved-guard.js';
import { newRecipeFor } from '#lib/brew/recipes.svelte.js';
import RecipeEditor from './RecipeEditor.svelte';

beforeAll(async () => {
	await initTestWasm();
});

let component: ReturnType<typeof mount> | null = null;
const onSave = vi.fn<(r: BrewRecipe) => void>();
const onClose = vi.fn<() => void>();

function recipe(): BrewRecipe {
	return {
		...newRecipeFor('pourover'),
		id: 'recipe:test',
		name: 'Morning V60',
		notes: 'Rinse the filter',
		steps: [
			{ kind: BrewStepKind.Bloom, label: 'Bloom', targetWaterG: 50, durationS: 40, advance: StepAdvance.Auto },
			{ kind: BrewStepKind.Pour, label: undefined, targetWaterG: 250, durationS: undefined, advance: StepAdvance.Auto }
		]
	};
}

function open(r: BrewRecipe = recipe()): HTMLElement {
	component = mount(RecipeEditor, { target: document.body, props: { recipe: r, onSave, onClose } });
	flushSync();
	return document.body;
}

function button(root: HTMLElement, text: string): HTMLButtonElement {
	const b = [...root.querySelectorAll('button')].find((el) => el.textContent?.trim() === text);
	if (!b) throw new Error(`no ${text} button`);
	return b;
}

function nameInput(root: HTMLElement): HTMLInputElement {
	return [...root.querySelectorAll('input')].find((i) => i.value === 'Morning V60')!;
}

/** Change the second step's pour target. */
function editStep(root: HTMLElement): void {
	const target = [...root.querySelectorAll<HTMLInputElement>('input[type=number]')].find((i) => i.value === '250')!;
	target.value = '260';
	target.dispatchEvent(new Event('input', { bubbles: true }));
	flushSync();
}

/** Answer the open dialog, and close it as the dialog host would. */
function answer(value: boolean): void {
	const d = getActiveDialog();
	if (!d) throw new Error('no dialog open');
	d.resolve(value);
	dismissConfirm(d.options);
}

const ways: [string, (root: HTMLElement) => void][] = [
	['the scrim', (root) => root.querySelector<HTMLElement>('.re-scrim')!.click()],
	[
		'Escape',
		(root) =>
			root.querySelector('[role=dialog]')!.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))
	],
	['×', (root) => root.querySelector<HTMLButtonElement>('button[aria-label=Close]')!.click()],
	['Cancel', (root) => button(root, 'Cancel').click()]
];

beforeEach(() => {
	nav.hooks.length = 0;
	nav.goto.mockClear();
	onSave.mockClear();
	onClose.mockClear();
});

afterEach(() => {
	const d = getActiveDialog();
	if (d) dismissConfirm(d.options);
	if (component) unmount(component);
	component = null;
	document.body.innerHTML = '';
});

describe('the recipe editor asks before dropping a draft', () => {
	it('its changes hold a reload while it is open (#1343)', () => {
		const root = open();
		expect(hasUnsavedEdits()).toBe(false);
		editStep(root);
		expect(hasUnsavedEdits()).toBe(true);
		unmount(component!);
		component = null;
		expect(hasUnsavedEdits()).toBe(false);
	});

	for (const [way, close] of ways) {
		it(`${way} with no changes closes at once`, async () => {
			const root = open();
			close(root);
			await tick();
			expect(getActiveDialog()).toBeNull();
			expect(onClose).toHaveBeenCalledOnce();
		});

		it(`${way} with a changed step asks; Cancel keeps the draft, Discard closes`, async () => {
			const root = open();
			editStep(root);
			close(root);
			await tick();
			expect(getActiveDialog()?.options).toMatchObject({
				title: 'Discard unsaved changes?',
				message: 'Your edits haven’t been saved.',
				confirmLabel: 'Discard',
				cancelLabel: 'Keep editing',
				danger: false
			});
			expect(onClose).not.toHaveBeenCalled();

			answer(false);
			await tick();
			expect(onClose, 'kept open').not.toHaveBeenCalled();
			expect([...root.querySelectorAll('input')].some((i) => i.value === '260'), 'the edit stays').toBe(true);

			close(root);
			await tick();
			answer(true);
			await tick();
			expect(onClose).toHaveBeenCalledOnce();
			expect(onSave).not.toHaveBeenCalled();
		});
	}

	it('every field changed, then Cancel and Discard: nothing is saved', async () => {
		const before = recipe();
		const root = open(structuredClone(before));
		const changed = changeEveryField(root);
		expect(changed, 'the method, name, numbers, steps and notes').toBeGreaterThanOrEqual(10);
		button(root, 'Cancel').click();
		await tick();
		expect(getActiveDialog()?.options).toMatchObject({
			title: 'Discard unsaved changes?',
			message: 'Your edits haven’t been saved.',
			confirmLabel: 'Discard',
			cancelLabel: 'Keep editing',
			danger: false
		});
		answer(true);
		await tick();
		expect(onSave).not.toHaveBeenCalled();
		expect(onClose).toHaveBeenCalledOnce();
	});

	it('every field changed, then Save hands back the edit without asking', () => {
		const root = open();
		changeEveryField(root);
		button(root, 'Save recipe').click();
		expect(getActiveDialog()).toBeNull();
		expect(onSave).toHaveBeenCalledOnce();
		expect(onSave.mock.calls[0][0].name).toBe('Morning V60 changed');
	});

	it('a change undone by hand counts as no change', async () => {
		const root = open();
		const name = nameInput(root);
		name.value = 'Other';
		name.dispatchEvent(new Event('input', { bubbles: true }));
		flushSync();
		name.value = 'Morning V60 ';
		name.dispatchEvent(new Event('input', { bubbles: true }));
		flushSync();
		button(root, 'Cancel').click();
		await tick();
		expect(getActiveDialog(), 'Save would write the same recipe').toBeNull();
		expect(onClose).toHaveBeenCalledOnce();
	});

	it('a link or a tab change while dirty is held and asked about', async () => {
		const root = open();
		const clean = { type: 'link', willUnload: false, to: { url: new URL('http://localhost/brew') }, cancel: vi.fn() };
		for (const h of nav.hooks) h(clean);
		expect(clean.cancel, 'nothing to lose: no question').not.toHaveBeenCalled();

		editStep(root);
		const away = { ...clean, cancel: vi.fn() };
		for (const h of nav.hooks) h(away);
		expect(away.cancel).toHaveBeenCalled();
		expect(getActiveDialog()?.options).toMatchObject({
			title: 'Discard unsaved changes?',
			message: 'Your edits haven’t been saved.',
			confirmLabel: 'Discard',
			cancelLabel: 'Keep editing',
			danger: false
		});
		answer(true);
		await tick();
		await tick();
		expect(nav.goto).toHaveBeenCalledWith(away.to.url);
	});
});
