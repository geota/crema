/**
 * Devices › Scale › "Scale buttons" (`scale-buttons.md` § Settings UI, #672):
 * the section shows only when the capabilities carry `buttons` (never by
 * model name); a row per button with the defaults, the "During a recipe"
 * override ("Same as above" = no `manual` entry), long-press rows only on a
 * layout that tells them apart, press-to-find, the pill switch and Reset to
 * defaults; the phone list opens a bottom-sheet picker.
 */
import '#lib/testing/dom-stubs.js';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { page } from '$app/state';
import {
	ButtonAction,
	ButtonContext,
	ButtonKind,
	ScaleRole,
	type ButtonLayout,
	type ScaleCapabilities
} from '#lib/core/crema-core.js';
import { getSettingsStore } from '#lib/settings/index.js';
import { getScaleButtonFeedback } from '#lib/scale/button-feedback.svelte.js';
import { INITIAL_SNAPSHOT, type UiSnapshot } from '#lib/state/ui-state.svelte.js';
import type { CremaApp } from '#lib/state/index.js';
import WithAppContext from '#lib/testing/WithAppContext.svelte';
import DevicesPage from '../../../routes/scale/+page.svelte';
import ScaleButtonsSection from './ScaleButtonsSection.svelte';

// jsdom has no Web Animations: the bottom sheet's transition needs one.
Element.prototype.animate = vi.fn(() => ({ cancel: vi.fn(), finish: vi.fn() }) as unknown as Animation);

const settings = getSettingsStore();
const SKALE: ButtonLayout = { kind: ButtonKind.CircleSquare, long_press: false };
const DECENT_LONG: ButtonLayout = { kind: ButtonKind.OSquare, long_press: true };

let cmp: ReturnType<typeof mount> | null = null;

beforeEach(() => {
	settings.reset();
	settings.set('scaleButtons', []);
	localStorage.clear();
	getScaleButtonFeedback().resetForTest();
	page.url = new URL('http://localhost/scale');
});
afterEach(() => {
	if (cmp) unmount(cmp);
	cmp = null;
	document.body.innerHTML = '';
});

function render(props: { layout: ButtonLayout; model: string; role?: ScaleRole; phone?: boolean }): HTMLElement {
	const target = document.body.appendChild(document.createElement('div'));
	cmp = mount(ScaleButtonsSection, { target, props });
	flushSync();
	return target;
}

function selects(el: HTMLElement): HTMLSelectElement[] {
	return [...el.querySelectorAll<HTMLSelectElement>('select')];
}

function choose(select: HTMLSelectElement, value: string): void {
	select.value = value;
	select.dispatchEvent(new Event('change', { bubbles: true }));
	flushSync();
}

/** The Devices page over a fake app whose scale reports `caps`, its settings open. */
function renderPage(caps: Partial<ScaleCapabilities> | null, model: string | null): HTMLElement {
	const snapshot: UiSnapshot = {
		...INITIAL_SNAPSHOT,
		scaleState: 'ready',
		scaleName: model,
		scaleModel: model,
		scaleCapabilities: caps
			? ({ ...(caps as ScaleCapabilities), modes: caps.modes ?? [] } as ScaleCapabilities)
			: null
	};
	const app = { state: { current: snapshot } } as unknown as CremaApp;
	const target = document.body.appendChild(document.createElement('div'));
	cmp = mount(WithAppContext, { target, props: { app, component: DevicesPage } });
	flushSync();
	// The section sits in the brew scale's settings, behind its cog (#988).
	target.querySelector<HTMLButtonElement>('[aria-label="Brew scale settings"]')?.click();
	flushSync();
	return target;
}

describe('visibility', () => {
	it('shows from capabilities.buttons, never from the model name', () => {
		const shown = renderPage({ buttons: SKALE }, 'Skale II');
		expect(shown.querySelector('#scale-buttons')).not.toBeNull();
		expect(shown.textContent).toContain('Saved for every Skale II you connect');
		unmount(cmp!);
		cmp = null;
		document.body.innerHTML = '';

		// A Decent Scale before its first press (or an HDS clone): hidden.
		const hidden = renderPage({}, 'Decent Scale');
		expect(hidden.querySelector('#scale-buttons')).toBeNull();
		unmount(cmp!);
		cmp = null;
		document.body.innerHTML = '';

		expect(renderPage(null, null).querySelector('#scale-buttons')).toBeNull();
	});
});

describe('the rows', () => {
	it('show the defaults: Circle = Tare, Square = Nothing, recipes "Same as above"', () => {
		const el = render({ layout: SKALE, model: 'Skale II' });
		const [circle, circleRecipe, square, squareRecipe] = selects(el);
		expect(selects(el)).toHaveLength(4);
		expect(circle.getAttribute('aria-label')).toBe('Circle does');
		expect(circle.value).toBe(ButtonAction.Tare);
		expect(circleRecipe.value).toBe('Same as above');
		expect(square.getAttribute('aria-label')).toBe('Square does');
		expect(square.value).toBe(ButtonAction.Nothing);
		expect(squareRecipe.value).toBe('Same as above');
		// The picker's order, divider before the scale timer.
		expect([...circle.options].map((o) => o.textContent)).toEqual([
			'Tare',
			'Start / stop shot',
			'Stop what’s running',
			'Next step',
			'──────────',
			'Scale timer start / stop',
			'Wake / sleep DE1',
			'Nothing'
		]);
		expect(el.textContent).toContain('This scale reports only short presses.');
	});

	it('a pick writes this model’s entry; "Same as above" removes the recipe one', () => {
		settings.set('scaleButtons', [{ model: 'Decent Scale', button: 2, action: ButtonAction.Tare }]);
		const el = render({ layout: SKALE, model: 'Skale II' });
		const [, , square, squareRecipe] = selects(el);
		choose(square, ButtonAction.StartStopShot);
		choose(squareRecipe, ButtonAction.NextStep);
		expect(settings.current.scaleButtons).toEqual([
			{ model: 'Decent Scale', button: 2, action: ButtonAction.Tare },
			{ model: 'Skale II', role: ScaleRole.Cup, button: 2, action: ButtonAction.StartStopShot },
			{
				model: 'Skale II',
				role: ScaleRole.Cup,
				button: 2,
				context: ButtonContext.Manual,
				action: ButtonAction.NextStep
			}
		]);
		choose(selects(el)[3], 'Same as above');
		expect(settings.current.scaleButtons.filter((e) => e.context === ButtonContext.Manual)).toEqual([]);
	});

	it('long-press rows only when the layout tells long presses apart, with O / [] names', () => {
		const el = render({ layout: DECENT_LONG, model: 'Decent Scale' });
		const labels = selects(el).map((s) => s.getAttribute('aria-label'));
		expect(labels).toEqual([
			'O does',
			'O, long press, does',
			'O, during a recipe, does',
			'[] does',
			'[], long press, does',
			'[], during a recipe, does'
		]);
		expect(selects(el)[1].value).toBe(ButtonAction.Nothing);
		choose(selects(el)[1], ButtonAction.WakeSleep);
		expect(settings.current.scaleButtons).toEqual([
			{ model: 'Decent Scale', role: ScaleRole.Cup, button: 1, long: true, action: ButtonAction.WakeSleep }
		]);
		expect(el.textContent).not.toContain('not on this scale');
	});

	it('press-to-find lights the pressed button’s rows', () => {
		const el = render({ layout: SKALE, model: 'Skale II' });
		getScaleButtonFeedback().pressed(2);
		flushSync();
		const lit = [...el.querySelectorAll('.is-found')].map((r) => r.getAttribute('data-button'));
		expect(lit.length).toBeGreaterThan(0);
		expect(new Set(lit)).toEqual(new Set(['2']));
	});

	it('the pill switch and Reset to defaults (this model only)', () => {
		settings.set('scaleButtons', [
			{ model: 'Decent Scale', button: 2, action: ButtonAction.Tare },
			{ model: 'Skale II', button: 2, action: ButtonAction.StartStopShot }
		]);
		const el = render({ layout: SKALE, model: 'Skale II' });
		const toggle = el.querySelector<HTMLButtonElement>('[aria-label="Show what a press did"]')!;
		expect(toggle.getAttribute('aria-pressed')).toBe('true');
		toggle.click();
		flushSync();
		expect(settings.current.showButtonFeedback).toBe(false);

		const reset = [...el.querySelectorAll('button')].find((b) => b.textContent === 'Reset to defaults')!;
		reset.click();
		flushSync();
		expect(settings.current.scaleButtons).toEqual([{ model: 'Decent Scale', button: 2, action: ButtonAction.Tare }]);
		expect(reset.disabled).toBe(true);
		expect(selects(el)[2].value).toBe(ButtonAction.Nothing);
	});
});

describe('the dose scale', () => {
	it('offers what the core lets it do, and keeps its own entries', () => {
		const brew = { model: 'Skale II', button: 2, action: ButtonAction.StartStopShot };
		settings.set('scaleButtons', [brew]);
		const el = render({ layout: SKALE, model: 'Skale II', role: ScaleRole.Dose });
		expect(selects(el)).toHaveLength(2);
		expect([...selects(el)[1].options].map((o) => o.value)).toEqual([
			ButtonAction.Tare, ButtonAction.WakeSleep, ButtonAction.Nothing
		]);
		expect(selects(el).map((s) => s.value)).toEqual([ButtonAction.Tare, ButtonAction.Nothing]);
		expect(el.textContent).not.toContain('Show what a press did');
		choose(selects(el)[1], ButtonAction.WakeSleep);
		expect(settings.current.scaleButtons).toEqual([
			brew,
			{ model: 'Skale II', role: ScaleRole.Dose, button: 2, action: ButtonAction.WakeSleep }
		]);
		getScaleButtonFeedback().pressed(1);
		flushSync();
		expect(el.querySelector('.is-found'), "the brew scale's press").toBeNull();
		getScaleButtonFeedback().pressed(1, ScaleRole.Dose);
		flushSync();
		expect(el.querySelector('.is-found')).not.toBeNull();
		[...el.querySelectorAll('button')].find((b) => b.textContent === 'Reset to defaults')!.click();
		flushSync();
		expect(settings.current.scaleButtons).toEqual([brew]);
	});
});

describe('phone', () => {
	it('lists the rows and picks from a bottom sheet', () => {
		const el = render({ layout: SKALE, model: 'Skale II', phone: true });
		expect(el.querySelectorAll('select')).toHaveLength(0);
		const rows = [...el.querySelectorAll<HTMLButtonElement>('.sbs-prow')];
		expect(rows.map((r) => r.getAttribute('aria-label'))).toEqual([
			'Circle does Tare',
			'Circle, during a recipe, does Same as above',
			'Square does Nothing',
			'Square, during a recipe, does Same as above'
		]);
		rows[2].click();
		flushSync();
		const sheet = document.querySelector('[role="dialog"]')!;
		expect(sheet.textContent).toContain('Square button · press');
		const start = [...sheet.querySelectorAll<HTMLButtonElement>('button')].find(
			(b) => b.textContent?.trim() === 'Start / stop shot'
		)!;
		start.click();
		flushSync();
		expect(settings.current.scaleButtons).toEqual([
			{ model: 'Skale II', role: ScaleRole.Cup, button: 2, action: ButtonAction.StartStopShot }
		]);
	});
});
