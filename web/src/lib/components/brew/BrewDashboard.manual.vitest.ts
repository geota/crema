/**
 * Brew's Manual mode on the wide dashboard (brew modes §2–§4): the Profile
 * picker lists Recipes then Profiles; picking a recipe turns Brew to it,
 * picking a profile turns it back. Here in a page that started without
 * recipes (#1343): they can be read and edited, Start is off, and a line says
 * why.
 */
import '#lib/testing/dom-stubs.js';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, tick, unmount } from 'svelte';
import WithAppContext from '#lib/testing/WithAppContext.svelte';
import BrewDashboard from './BrewDashboard.svelte';
import { getProfileStore } from '#lib/profiles/index.js';
import { getCremaUiState } from '#lib/state/ui-state.svelte.js';
import { MachineState, StartPolicy } from '#lib/core/crema-core.js';
import type { CremaApp, UiSnapshot } from '#lib/state/index.js';
import { getBrewSelectionStore } from '#lib/brew/selection.svelte.js';
import { appBoot, resetAppBootForTest } from '#lib/state/app-boot.svelte.js';
import { getRecipeStore } from '#lib/brew/recipes.svelte.js';

vi.mock('#lib/shell/phone.svelte.js', () => ({ phoneLayout: { current: false } }));

const RECIPE = 'builtin:hoffmann-1-cup-v60';

describe('Brew in Manual mode (wide)', () => {
	let component: ReturnType<typeof mount> | null = null;
	let app: CremaApp;

	beforeEach(async () => {
		await getProfileStore().ensureLoaded();
		getProfileStore().setActive(getProfileStore().all[0].id);
		appBoot.kind = 'facade';
	});

	afterEach(() => {
		if (component) unmount(component);
		component = null;
		document.body.innerHTML = '';
		resetAppBootForTest();
	});

	async function render(ui: Partial<UiSnapshot> = {}): Promise<HTMLElement> {
		app = {
			setCupValue: vi.fn(async () => {}),
		refreshCup: vi.fn(async () => {}),
		grinderSettingsFor: () => null,
		setCupGrind: vi.fn(),
		recipeToSave: () => null,
		// Brew's weight tile (#666): one scale, today's tile.
		weightChip: () => 'Scale',
			recipeReadyView: () => null,
			localRecipesEnabled: false,
			state: getCremaUiState(),
			stopShot: vi.fn(async () => {})
		} as unknown as typeof app;
		const target = document.body.appendChild(document.createElement('div'));
		component = mount(WithAppContext, {
			target,
			props: { app, component: BrewDashboard, props: { ui: { ...getCremaUiState().current, startPolicy: StartPolicy.AppStart, ...ui } } }
		});
		flushSync();
		await tick();
		return target;
	}

	const text = (root: ParentNode, sel: string) => root.querySelector(sel)?.textContent?.replace(/\s+/g, ' ').trim();
	const buttons = (root: ParentNode) => [...root.querySelectorAll('button')];
	const button = (root: ParentNode, label: string) =>
		buttons(root).find((b) => b.textContent?.replace(/\s+/g, ' ').trim() === label);
	function openPicker(root: HTMLElement): HTMLElement {
		root.querySelector<HTMLElement>('.bh-block-profile .bh-block-tap')!.click();
		flushSync();
		return root.querySelector<HTMLElement>('.hpick')!;
	}
	const section = (root: ParentNode, id: 'profiles' | 'recipes') =>
		[...root.querySelectorAll<HTMLElement>('.hpick-section')][id === 'recipes' ? 0 : 1];
	const rowNamed = (root: ParentNode, name: string) =>
		buttons(root).find((b) => b.querySelector('.hpick-primary')?.textContent === name);

	it('shows the recipe, its steps, Duplicate to edit, Hot water, and why Start is off', async () => {
		getBrewSelectionStore().pickRecipe(RECIPE);
		const recipe = getRecipeStore().get(RECIPE)!;
		const root = await render();

		expect(text(root, '.bh-block-profile .t-eyebrow')).toMatch(/^Recipe · /);
		expect(text(root, '.bh-block-profile .bh-title')).toBe(recipe.name);
		expect(button(root, 'Duplicate to edit'), 'Quick Controls gives way').toBeDefined();
		expect(button(root, 'Quick Controls')).toBeUndefined();

		expect(root.querySelectorAll('.rr-ready-steps li')).toHaveLength(recipe.steps!.length);
		expect(text(root, '[data-testid="recipes-off"]')).toBe('Recipes can’t run until your shot history opens.');

		const foot = root.querySelector<HTMLElement>('.crema-foot-actions')!;
		expect(foot.textContent).toContain('Hot water');
		expect(foot.textContent).not.toContain('Steam');
		expect(foot.textContent).not.toContain('Flush');
		expect(button(foot, 'Start')?.disabled).toBe(true);
		expect(button(foot, 'Coffee')).toBeUndefined();
	});

	it('lists Recipes then Profiles, and a profile pick goes back to Espresso', async () => {
		getBrewSelectionStore().pickRecipe(RECIPE);
		const root = await render();
		const picker = openPicker(root);
		expect(root.querySelector('[role="tab"]'), 'no tabs').toBeNull();
		expect([...picker.querySelectorAll('.hpick-section-head')].map((h) => h.textContent)).toEqual([
			'Recipes',
			'Profiles'
		]);
		expect(text(section(picker, 'recipes'), '.hpick-item.is-active .hpick-primary')).toBe(getRecipeStore().get(RECIPE)!.name);
		expect(section(picker, 'profiles').querySelector('.hpick-item.is-active'), 'no profile is the selection').toBeNull();

		const other = getProfileStore().all[1];
		rowNamed(section(picker, 'profiles'), other.name)!.click();
		flushSync();

		expect(getBrewSelectionStore().manual).toBe(false);
		expect(getProfileStore().activeId).toBe(other.id);
		expect(text(root, '.bh-block-profile .t-eyebrow')).toBe('Profile');
		expect(button(root, 'Quick Controls')).toBeDefined();
	});

	it('picks a recipe from the Recipes section, and the search filters both', async () => {
		getBrewSelectionStore().pickProfile(getProfileStore().all[0].id);
		const root = await render();
		const picker = openPicker(root);
		const recipe = getRecipeStore().get(RECIPE)!;
		const input = picker.querySelector<HTMLInputElement>('input')!;
		input.value = 'aeropress';
		input.dispatchEvent(new Event('input', { bubbles: true }));
		flushSync();
		const recipeRows = [...section(picker, 'recipes').querySelectorAll('.hpick-primary')].map((e) => e.textContent);
		expect(recipeRows.length).toBeGreaterThan(0);
		expect(recipeRows.every((n) => /aeropress/i.test(n ?? ''))).toBe(true);
		expect(section(picker, 'profiles').querySelector('.hpick-empty')?.textContent).toBe('No matches');

		input.value = '';
		input.dispatchEvent(new Event('input', { bubbles: true }));
		flushSync();
		rowNamed(section(picker, 'recipes'), recipe.name)!.click();
		flushSync();
		expect(getBrewSelectionStore().recipe?.id).toBe(RECIPE);
		expect(button(root, 'Start')).toBeDefined();
	});

	it('a shot started at the group head can be stopped from the recipe page', async () => {
		getBrewSelectionStore().pickRecipe(RECIPE);
		const root = await render({ de1State: 'ready', machineStateName: MachineState.Espresso, shotInProgress: true });
		const stop = button(root.querySelector('.crema-foot-actions')!, 'Stop')!;
		expect(stop.disabled).toBe(false);
		stop.click();
		await tick();
		expect(app.stopShot).toHaveBeenCalledOnce();
	});

	it('locks only the profile rows while a shot runs', async () => {
		getBrewSelectionStore().pickProfile(getProfileStore().all[0].id);
		const root = await render({ shotInProgress: true });
		const picker = openPicker(root);
		expect(text(section(picker, 'profiles'), '.hpick-locked')).toBe('Finish the current shot first');
		expect(section(picker, 'profiles').querySelector<HTMLButtonElement>('.hpick-item')!.disabled).toBe(true);
		expect(section(picker, 'recipes').querySelector('.hpick-locked')).toBeNull();
		expect(section(picker, 'recipes').querySelector<HTMLButtonElement>('.hpick-item')!.disabled).toBe(false);
	});
});
