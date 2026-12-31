/**
 * The scale's own settings rows: a Bookoo Mini's Display mode, with single
 * weight (id 5) from firmware 1.5.1, and its power-on press, an Ultra's
 * auto-stop per mode and the modes it offers, and the line on newer firmware.
 */
import '#lib/testing/dom-stubs.js';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import type { ModeInfo, ScaleCapabilities } from '#lib/core/crema-core.js';
import {
	INITIAL_SNAPSHOT,
	NO_DOSE_SCALE,
	NO_DOSE_SCALE_SETTINGS,
	type DoseScaleSettings,
	type DoseScaleView,
	type UiSnapshot
} from '#lib/state/ui-state.svelte.js';
import type { CremaApp } from '#lib/state/index.js';
import { getSettingsStore } from '#lib/settings/index.js';
import ScaleCapabilityRows from './ScaleCapabilityRows.svelte';

let cmp: ReturnType<typeof mount> | null = null;

afterEach(() => {
	if (cmp) unmount(cmp);
	cmp = null;
	document.body.innerHTML = '';
	getSettingsStore().reset();
});

const OLDER: ModeInfo[] = [
	{ id: 0, name: 'Flow Rate' },
	{ id: 1, name: 'Timer' },
	{ id: 2, name: 'Auto' }
];

function render(caps: Partial<ScaleCapabilities>, snap: Partial<UiSnapshot> = {}) {
	const current = {
		...INITIAL_SNAPSHOT,
		scaleState: 'ready',
		scaleCapabilities: { modes: [], auto_stop_targets: [], auto_stop_modes: [], ...caps },
		...snap
	} as UiSnapshot;
	const setScaleMode = vi.fn();
	const setScaleModeOffered = vi.fn();
	const setScalePowerOn = vi.fn();
	const applyScaleTimerModes = vi.fn();
	const app = { state: { current }, setScaleMode, setScaleModeOffered, setScalePowerOn, applyScaleTimerModes } as unknown as CremaApp;
	const target = document.body.appendChild(document.createElement('div'));
	cmp = mount(ScaleCapabilityRows, { target, props: { app } });
	flushSync();
	return { target, setScaleMode, setScaleModeOffered, setScalePowerOn, applyScaleTimerModes };
}

describe('ScaleCapabilityRows', () => {
	it('shows single weight as the mode a Mini reports, under the title, and picks another', () => {
		const { target, setScaleMode } = render(
			{ modes: [...OLDER, { id: 5, name: 'Single weight' }] },
			{ scaleActiveMode: 5 }
		);
		const buttons = [...target.querySelectorAll('button')];
		expect(buttons.map((b) => b.textContent)).toEqual(['Flow Rate', 'Timer', 'Auto', 'Single weight']);
		expect(buttons.map((b) => b.getAttribute('aria-pressed'))).toEqual(['false', 'false', 'false', 'true']);
		expect(target.querySelector('.sc-set-row')?.classList.contains('is-stacked')).toBe(true);
		buttons[1].click();
		expect(setScaleMode).toHaveBeenCalledExactlyOnceWith(1, 'cup');
	});

	it('keeps three modes beside the title', () => {
		const { target } = render({ modes: OLDER }, { scaleActiveMode: 0 });
		expect(target.querySelectorAll('button')).toHaveLength(3);
		expect(target.querySelector('.sc-set-row')?.classList.contains('is-stacked')).toBe(false);
	});

	it('offers grams or ounces only where Crema can set both', () => {
		expect(render({ can_choose_unit: true, can_lcd: true }).target.textContent).toContain('Display unit');
		unmount(cmp!);
		cmp = null;
		expect(render({ can_lcd: true, can_set_unit_grams: true }).target.textContent).not.toContain('Display unit');
	});

	it("names an Ultra's auto-stop rows as the scale does", () => {
		const { target } = render({
			auto_stop: true,
			auto_stop_targets: [
				{ id: 1, name: 'Flow rate' },
				{ id: 2, name: 'Ratio' }
			],
			auto_stop_modes: [{ id: 0, name: 'Flow stops' }]
		});
		const titles = [...target.querySelectorAll('.sc-set-title')].map((t) => t.textContent);
		expect(titles).toEqual(['Auto-stop · Flow rate mode', 'Auto-stop · Ratio mode']);
	});

	const offered_modes = {
		title: 'Modes on the scale',
		sub: 'Which modes the scale offers.',
		options: [
			{ id: 0, name: 'Weight' },
			{ id: 1, name: 'Flow rate' },
			{ id: 3, name: 'ESP auto' }
		]
	};
	const switches = (target: HTMLElement) => [...target.querySelectorAll<HTMLButtonElement>('[role="switch"]')];

	it('switches each mode an Ultra offers on or off', () => {
		const { target, setScaleModeOffered } = render({ offered_modes }, { scaleOfferedModes: [0, 3] });
		const all = switches(target);
		expect(all.map((s) => s.getAttribute('aria-checked'))).toEqual(['true', 'false', 'true']);
		expect(all.every((s) => !s.disabled)).toBe(true);
		all[1].click();
		all[2].click();
		expect(setScaleModeOffered.mock.calls).toEqual([[1, true, 'cup'], [3, false, 'cup']]);
	});

	it('keeps the last mode on, and waits for the scale to say which are', () => {
		const last = render({ offered_modes }, { scaleOfferedModes: [1] });
		expect(switches(last.target).map((s) => s.disabled)).toEqual([false, true, false]);
		if (cmp) unmount(cmp);
		const unknown = render({ offered_modes });
		expect(switches(unknown.target).map((s) => s.disabled)).toEqual([true, true, true]);
	});

	it("shows a Mini's power-on press once it says, and sets the other", () => {
		const power_on = { title: 'Power on', sub: 'Which press.', options: [{ id: 0, name: 'Long press' }, { id: 1, name: 'Short press' }] };
		const { target, setScalePowerOn } = render({ power_on }, { scalePowerOn: 0 });
		const buttons = [...target.querySelectorAll('button')];
		expect(buttons.map((b) => b.getAttribute('aria-pressed'))).toEqual(['true', 'false']);
		buttons[1].click();
		expect(setScalePowerOn).toHaveBeenCalledExactlyOnceWith(1, 'cup');
	});

	it('keeps the mode a shot switches each kind of scale to, and tells the core', () => {
		const other = { scale: 'Bookoo Mini', mode: 1 };
		getSettingsStore().set('scaleTimerModes', [other]);
		const setting = {
			title: 'Shot timer on the scale',
			sub: 'The mode a shot switches to.',
			options: [
				{ id: 0, name: 'Leave the mode alone' },
				{ id: 1, name: 'Flow rate' },
				{ id: 2, name: 'Ratio' }
			]
		};
		const { target, applyScaleTimerModes } = render({ shot_timer: { scale: 'Bookoo Ultra', setting } });
		const select = target.querySelector('select')!;
		expect([...select.options].map((o) => o.textContent)).toEqual(['Leave the mode alone', 'Flow rate', 'Ratio']);
		expect(select.selectedOptions[0].textContent).toBe('Leave the mode alone');
		for (const mode of [1, 2]) {
			select.value = String(mode);
			select.dispatchEvent(new Event('change', { bubbles: true }));
			flushSync();
			const kept = [other, { scale: 'Bookoo Ultra', mode }];
			expect(getSettingsStore().current.scaleTimerModes).toEqual(kept);
			expect(applyScaleTimerModes).toHaveBeenLastCalledWith(kept);
			expect(select.value).toBe(String(mode));
		}
	});
	it('shows the line on newer firmware as plain text', () => {
		const { target } = render({ update_hint: 'Update the scale in the BOOKOO N app.' });
		expect(target.textContent?.trim()).toBe('Update the scale in the BOOKOO N app.');
		expect(target.querySelectorAll('button')).toHaveLength(0);
	});

	describe('for the dose scale', () => {
		const caps = {
			modes: OLDER,
			anti_mistouch: true,
			volume: { min: 0, max: 3 },
			standby: { min: 5, max: 30 },
			mode_warning: { mode: 2, text: 'In Auto, the scale may zero your beans.' }
		};
		function renderDose(settings: Partial<DoseScaleSettings>) {
			const doseScale = {
				...NO_DOSE_SCALE,
				state: 'ready',
				capabilities: caps,
				settings: { ...NO_DOSE_SCALE_SETTINGS, ...settings }
			} as unknown as DoseScaleView;
			// The brew scale's own values are others.
			const current = { ...INITIAL_SNAPSHOT, scaleActiveMode: 1, scaleVolume: 3, scaleAntiMistouch: true, doseScale } as UiSnapshot;
			const app = { state: { current }, setScaleMode: vi.fn(), setScaleVolume: vi.fn(), setScaleAntiMistouch: vi.fn(), setScaleStandby: vi.fn() };
			const target = document.body.appendChild(document.createElement('div'));
			cmp = mount(ScaleCapabilityRows, { target, props: { app: app as unknown as CremaApp, role: 'dose-scale' } });
			flushSync();
			return { target, app };
		}
		const pressed = (target: HTMLElement) =>
			[...target.querySelectorAll('[aria-pressed="true"]')].map((b) => b.textContent);

		it('shows no value for what it has not said', () => {
			const { target } = renderDose({});
			expect([...target.querySelectorAll('.sc-set-title')].map((t) => t.textContent)).toEqual([
				'Anti-mistouch', 'Auto-sleep', 'Beeper volume', 'Display mode'
			]);
			expect(pressed(target)).toEqual([]);
			expect([...target.querySelectorAll('span.sc-set-sub')].map((s) => s.textContent)).toEqual(['—', '—']);
			expect(target.textContent).not.toContain('may zero');
		});

		it('shows and sets its own, with the line on Auto while in it', () => {
			const { target, app } = renderDose({ activeMode: 2, volume: 1, antiMistouch: false, standby: 10 });
			expect(pressed(target)).toEqual(['1', 'Auto']);
			expect(target.textContent).toContain('In Auto, the scale may zero your beans.');
			const button = (name: string) => [...target.querySelectorAll('button')].find((b) => b.textContent === name)!;
			button('Timer').click();
			expect(app.setScaleMode).toHaveBeenCalledExactlyOnceWith(1, 'dose');
			button('2').click();
			expect(app.setScaleVolume).toHaveBeenCalledExactlyOnceWith(2, 'dose');
			expect(target.querySelector('[aria-label="Edit Auto-sleep: 10 min"]')).not.toBeNull();
			target.querySelector<HTMLButtonElement>('[aria-label="Increase Auto-sleep"]')!.click();
			expect(app.setScaleStandby).toHaveBeenCalledExactlyOnceWith(11, 'dose');
			target.querySelector<HTMLButtonElement>('[aria-label="Anti-mistouch"]')!.click();
			expect(app.setScaleAntiMistouch).toHaveBeenCalledExactlyOnceWith(true, 'dose');
		});

		it('has no line on Auto in another mode', () => {
			expect(renderDose({ activeMode: 1 }).target.textContent).not.toContain('may zero');
		});
	});
});
