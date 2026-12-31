/**
 * The recipe Shot step's profile chooser: what it shows comes from the core
 * (`profile_chooser_view`), and a Shot step's Profile opens it in the step
 * sheet. One test per behaviour, through the real core. Invented profiles.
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
import { resetRecipeStoreForTest } from '#lib/brew/recipes.svelte.js';
import { blankRecipeDoc, editorView, editRecipe, mintRecipeId, type RecipeDocJson } from '#lib/brew/recipe-doc.js';
import { StepKindName } from '#lib/core/crema-core.js';
import { builtinCremaProfiles, type CremaProfile } from '#lib/profiles/index.js';
import ProfileChooser from './ProfileChooser.svelte';
import RecipeStepSheet from './RecipeStepSheet.svelte';
import RecipeDocEditor from './RecipeDocEditor.svelte';

beforeAll(async () => {
	await initTestWasm();
});

let component: ReturnType<typeof mount> | null = null;

/** Invented profiles on a built-in's curve: four used lately, one pinned. */
function library(): CremaProfile[] {
	const base = builtinCremaProfiles()[0];
	const make = (id: string, name: string, extra: Partial<CremaProfile> = {}): CremaProfile => ({
		...base,
		id,
		name,
		author: 'Example Roaster',
		notes: '',
		tags: [],
		pinned: false,
		lastUsed: null,
		...extra
	});
	return [
		make('p-amber', 'Amber Ridge', { lastUsed: '2026-12-10T08:00:00Z' }),
		make('p-bloom', 'Bloom Garden', { lastUsed: '2026-12-12T08:00:00Z' }),
		make('p-cedar', 'Cedar Lever', { lastUsed: '2026-12-08T08:00:00Z' }),
		make('p-dune', 'Dune Turbo', { lastUsed: '2026-12-13T08:00:00Z' }),
		make('p-ember', 'Ember Lever', { lastUsed: '2026-11-01T08:00:00Z' }),
		make('p-fjord', 'Fjord Filter', { beverageType: 'pourover' }),
		make('p-grove', 'Grove Classic', { pinned: true })
	];
}

function chooser(props: Partial<{ selectedId: string | null; wide: boolean; onChoose: (p: CremaProfile) => void }> = {}): HTMLElement {
	component = mount(ProfileChooser, {
		target: document.body,
		props: { profiles: library(), selectedId: 'p-fjord', onChoose: () => {}, ...props }
	});
	flushSync();
	return document.body;
}

const names = (root: HTMLElement) =>
	[...root.querySelectorAll('[data-testid="profile-chooser-row"] .pc-nm')].map((n) => n.textContent?.trim());
const sections = (root: HTMLElement) => [...root.querySelectorAll('.pc-sec')].map((n) => n.firstChild?.textContent?.trim());
const chip = (root: HTMLElement, label: string) =>
	[...root.querySelectorAll<HTMLButtonElement>('.pp-tag')].find((b) => b.textContent?.includes(label))!;

function search(root: HTMLElement, text: string): void {
	const input = root.querySelector<HTMLInputElement>('input[aria-label="Search profiles"]')!;
	input.value = text;
	input.dispatchEvent(new Event('input', { bubbles: true }));
	flushSync();
}

/** A stored-free recipe with one Shot step on `profile`, under `id`. */
function shotRecipe(id: string, profile: CremaProfile): RecipeDocJson {
	const doc = blankRecipeDoc(id, 1);
	return editRecipe(doc, {
		type: 'addStep',
		content: { kind: StepKindName.Shot, profile: { id: profile.id, name: profile.name, beanProfile: false } }
	}).doc;
}

beforeEach(() => {
	localStorage.clear();
	resetStorageStateForTest();
	resetRecipeStoreForTest();
});

afterEach(() => {
	if (component) unmount(component);
	component = null;
	document.body.innerHTML = '';
});

describe('ProfileChooser', () => {
	it('opens on Used lately, then the rest A to Z with the step’s and pinned first', () => {
		const root = chooser();
		expect(sections(root)).toEqual(['Used lately', 'All profiles']);
		expect(names(root)).toEqual(['Dune Turbo', 'Bloom Garden', 'Amber Ridge', 'Cedar Lever', 'Fjord Filter', 'Grove Classic', 'Ember Lever']);
	});

	it('a search narrows the rows', () => {
		const root = chooser();
		search(root, 'lever');
		expect(names(root)).toEqual(['Cedar Lever', 'Ember Lever']);
		expect(sections(root)).toEqual(['2 matches']);
		expect(chip(root, 'All').textContent).toContain('2');
	});

	it('a chip filters the rows', () => {
		const root = chooser();
		chip(root, 'Pourover').click();
		flushSync();
		expect(names(root)).toEqual(['Fjord Filter']);
		expect(chip(root, 'Pourover').getAttribute('aria-pressed')).toBe('true');
		chip(root, 'Favorites').click();
		flushSync();
		expect(names(root)).toEqual(['Grove Classic']);
	});

	it('ticks the step’s profile, and only that one', () => {
		const root = chooser({ selectedId: 'p-bloom' });
		const ticked = [...root.querySelectorAll('[aria-current="true"] .pc-nm')].map((n) => n.textContent?.trim());
		expect(ticked).toEqual(['Bloom Garden']);
		expect(root.querySelector('[aria-current="true"] [aria-label="In this step"]')).not.toBeNull();
	});

	it('on a phone a tap chooses; on a wide screen a tap previews and Use this profile chooses', () => {
		const onChoose = vi.fn<(p: CremaProfile) => void>();
		let root = chooser({ onChoose });
		root.querySelectorAll<HTMLButtonElement>('[data-testid="profile-chooser-row"]')[1].click();
		expect(onChoose).toHaveBeenLastCalledWith(expect.objectContaining({ id: 'p-bloom' }));
		unmount(component!);
		document.body.innerHTML = '';

		onChoose.mockReset();
		root = chooser({ onChoose, wide: true });
		expect(root.querySelector('.pc-pname')?.textContent).toBe('Fjord Filter');
		root.querySelectorAll<HTMLButtonElement>('[data-testid="profile-chooser-row"]')[0].click();
		flushSync();
		expect(onChoose).not.toHaveBeenCalled();
		expect(root.querySelector('.pc-pname')?.textContent).toBe('Dune Turbo');
		root.querySelector<HTMLButtonElement>('.pc-use')!.click();
		expect(onChoose).toHaveBeenLastCalledWith(expect.objectContaining({ id: 'p-dune' }));
	});
});

describe('the Shot step’s Profile', () => {
	it('opens the chooser in the sheet, and choosing sets the step', () => {
		const profiles = library();
		const onField = vi.fn();
		const step = editorView(shotRecipe(mintRecipeId(), profiles[5])).steps[0];
		component = mount(RecipeStepSheet, {
			target: document.body,
			props: { step, profiles, onField, onLabel: () => {}, onClose: () => {}, wide: false }
		});
		flushSync();
		const root = document.body;
		root.querySelector<HTMLButtonElement>('[data-testid="recipe-step-profile"]')!.click();
		flushSync();
		expect(root.querySelector('[data-testid="profile-chooser"]')).not.toBeNull();
		expect(root.querySelector('#ss-title')?.textContent).toContain('Choose a profile');
		[...root.querySelectorAll<HTMLButtonElement>('[data-testid="profile-chooser-row"]')].find((b) => b.textContent?.includes('Cedar Lever'))!.click();
		flushSync();
		expect(onField).toHaveBeenCalledWith({
			type: 'profile',
			content: { profile: { id: 'p-cedar', name: 'Cedar Lever', beanProfile: false } }
		});
		expect(root.querySelector('[data-testid="profile-chooser"]')).toBeNull();
	});

	it('on a read-only recipe, neither the step nor its Profile opens the chooser', () => {
		const profiles = library();
		const doc = shotRecipe('builtin:hoffmann-moka', profiles[0]);
		const step = editorView(doc).steps[0];
		expect(editorView(doc).readOnly).toBe(true);
		component = mount(RecipeStepSheet, {
			target: document.body,
			props: { step, profiles, readOnly: true, onField: () => {}, onLabel: () => {}, onClose: () => {} }
		});
		flushSync();
		const pick = document.body.querySelector<HTMLButtonElement>('[data-testid="recipe-step-profile"]')!;
		expect(pick.disabled).toBe(true);
		pick.click();
		flushSync();
		expect(document.body.querySelector('[data-testid="profile-chooser"]')).toBeNull();
		unmount(component);
		document.body.innerHTML = '';

		component = mount(RecipeDocEditor, { target: document.body, props: { doc, isNew: false, onClose: () => {} } });
		flushSync();
		expect(document.body.querySelector<HTMLButtonElement>('.rde-step-main')!.closest('fieldset')!.disabled).toBe(true);
	});
});
