/**
 * Values past what runs (#1274): a Shot step's dose saved above the editor's
 * range is kept as it is, and its row says what runs; a Water step's × the
 * shot stops where the shot before it reaches 250 g (X68), and past that says
 * what runs. Through the real core; an invented profile.
 */

import '#lib/testing/dom-stubs.js';
import { afterEach, beforeAll, expect, it, vi } from 'vitest';
import { flushSync, mount, tick, unmount } from 'svelte';

vi.mock('$app/navigation', () => ({
	goto: vi.fn(async () => {}),
	afterNavigate: () => {},
	beforeNavigate: () => {}
}));

import { initTestWasm } from '#lib/testing/test-init.js';
import { blankRecipeDoc, editorView, editRecipe, mintRecipeId, type RecipeDocJson } from '#lib/brew/recipe-doc.js';
import { StepKindName } from '#lib/core/crema-core.js';
import { builtinCremaProfiles } from '#lib/profiles/index.js';
import RecipeStepSheet from './RecipeStepSheet.svelte';

beforeAll(async () => {
	await initTestWasm();
});

let component: ReturnType<typeof mount> | null = null;

afterEach(() => {
	if (component) unmount(component);
	component = null;
	document.body.innerHTML = '';
});

function shotAt(doseG: number): RecipeDocJson {
	const base = builtinCremaProfiles()[0];
	const profile = { ...base, id: 'p-example', name: 'Example Lever' };
	const doc = editRecipe(blankRecipeDoc(mintRecipeId(), 1), {
		type: 'addStep',
		content: { kind: StepKindName.Shot, profile: { id: profile.id, name: profile.name, beanProfile: false } }
	}).doc;
	const steps = doc.steps as Record<string, unknown>[];
	steps[0] = { ...steps[0], doseG };
	return doc;
}

function sheet(doc: RecipeDocJson, onField = vi.fn(), index = 0) {
	const step = editorView(doc).steps[index];
	component = mount(RecipeStepSheet, {
		target: document.body,
		props: { step, profiles: [], onField, onLabel: () => {}, onClose: () => {}, wide: false }
	});
	flushSync();
	return onField;
}

it('a saved 35 g dose survives open and blur, and says it runs as 30 g', async () => {
	const onField = sheet(shotAt(35));
	const note = document.body.querySelector('[data-testid="ss-dose-runs-as"]');
	expect(note?.textContent).toBe('Runs as 30 g');
	document.body.querySelector<HTMLButtonElement>('button[aria-label^="Edit Dose"]')!.click();
	await tick();
	const input = document.body.querySelector<HTMLInputElement>('input[aria-label^="Dose"]')!;
	expect(input.value).toBe('35');
	input.dispatchEvent(new FocusEvent('blur'));
	flushSync();
	expect(onField).not.toHaveBeenCalled();
	expect(document.body.querySelector('[data-testid="ss-dose-runs-as"]')).not.toBeNull();
});

it('a dose inside the range has no note', () => {
	sheet(shotAt(18));
	expect(document.body.querySelector('[data-testid="ss-dose-runs-as"]')).toBeNull();
});

/** A 60 g shot, then Water at `times` × the shot. */
function longBlack(times: number): RecipeDocJson {
	const doc = shotAt(18);
	const steps = doc.steps as Record<string, unknown>[];
	steps[0] = { ...steps[0], yieldTarget: { mode: 'grams', value: 60 } };
	steps.push({ id: 's_water001', kind: 'water', amount: { mode: 'timesShot', value: times } });
	return doc;
}

it('water × the shot stops at 4.1 after a 60 g shot', () => {
	const onField = sheet(longBlack(4), vi.fn(), 1);
	document.body.querySelector<HTMLButtonElement>('button[aria-label="Increase Water"]')!.click();
	flushSync();
	expect(onField).toHaveBeenCalledWith({ type: 'waterAmount', content: { mode: 'timesShot', value: 4.1 } });
	expect(document.body.querySelector('[data-testid="ss-water-runs-as"]')).toBeNull();
});

it('water past 250 g, after the shot was raised, keeps its value and says it runs as 250 g', () => {
	const onField = sheet(longBlack(6), vi.fn(), 1);
	expect(document.body.querySelector('[data-testid="ss-water-runs-as"]')?.textContent).toBe('Runs as 250 g');
	expect(document.body.querySelector('button[aria-label^="Edit Water"]')?.textContent).toBe('6.0');
	expect(onField).not.toHaveBeenCalled();
});
