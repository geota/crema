/**
 * The "Steam eco mode" row says what eco mode does (#655): after the core's
 * eco delay without steaming the idle steam heater drops to the core's eco
 * temperature, in the user's unit. The old text described a lower-flow steam
 * profile eco mode never ran.
 */

import '#lib/testing/dom-stubs.js';
import { afterEach, beforeAll, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { initTestWasm } from '#lib/testing/test-init.js';
import { getSettingsStore } from '#lib/settings/index.js';
import { getFlowCalStore } from '#lib/flow-cal/store.svelte.js';
import { FlowCalMachine, type RetentionView, type WaterFollowSetting } from '#lib/core/crema-core.js';
import BrewDefaultsSection from './BrewDefaultsSection.svelte';

const shell = vi.hoisted(() => ({ app: null as unknown }));
vi.mock('#lib/shell/app-context.js', async (importOriginal) => {
	const actual = await importOriginal<typeof import('#lib/shell/app-context.js')>();
	return { ...actual, getCremaAppContext: () => actual.getCremaAppContext() ?? (() => shell) };
});

/** "Hot water after the shot" (#864): the core says whether there is a row, and what it reads. */
describe('BrewDefaultsSection hot water after the shot', () => {
	let component: ReturnType<typeof mount> | null = null;

	beforeAll(async () => {
		await initTestWasm();
	});

	afterEach(() => {
		if (component) unmount(component);
		component = null;
		shell.app = null;
		getSettingsStore().set('waterAfterShot', false);
		document.body.innerHTML = '';
	});

	function row(setting: Partial<WaterFollowSetting> | null) {
		const applyWaterFollow = vi.fn(async () => {});
		shell.app = { waterFollowSetting: setting && { shown: true, enabled: true, needsDe1: false, note: 'The note.', untested: false, ...setting }, applyWaterFollow };
		const target = document.body.appendChild(document.createElement('div'));
		component = mount(BrewDefaultsSection, { target });
		flushSync();
		const el = [...target.querySelectorAll('.st-row')].find((r) => r.querySelector('.st-row-title')?.textContent?.includes('Hot water after the shot'));
		return { el, toggle: el?.querySelector('button'), applyWaterFollow };
	}

	it('has no row where the core offers none', () => {
		expect(row(null).el).toBeUndefined();
		expect(row({ shown: false }).el).toBeUndefined();
	});

	it('switches on in the settings and the core, and is grey when the core says so', () => {
		const on = row({});
		expect(on.el?.textContent).toContain('The note.');
		on.toggle!.click();
		expect(getSettingsStore().current.waterAfterShot).toBe(true);
		expect(on.applyWaterFollow).toHaveBeenCalledWith(true);
		unmount(component!);
		const grey = row({ enabled: false, needsDe1: true });
		expect(grey.toggle?.disabled).toBe(true);
		expect(grey.el?.textContent).toContain('Connect DE1');
	});
});

describe('BrewDefaultsSection steam eco text', () => {
	let component: ReturnType<typeof mount> | null = null;

	beforeAll(async () => {
		await initTestWasm();
	});

	afterEach(() => {
		if (component) unmount(component);
		component = null;
		document.body.innerHTML = '';
	});

	function ecoSub(): string {
		const target = document.body.appendChild(document.createElement('div'));
		component = mount(BrewDefaultsSection, { target });
		flushSync();
		const row = [...target.querySelectorAll('.st-row')].find(
			(r) => r.querySelector('.st-row-title')?.textContent?.trim() === 'Steam eco mode'
		);
		const sub = row?.querySelector('.st-row-sub')?.textContent?.trim() ?? '';
		unmount(component);
		component = null;
		document.body.innerHTML = '';
		return sub;
	}

	it('describes the idle heater drop in °C and in °F', () => {
		getSettingsStore().set('tempUnit', 'C');
		expect(ecoSub()).toBe(
			'After 10 minutes without steaming, the steam heater idles at 136 °C to save power. ' +
				'Steaming or using Crema brings it back to your steam temperature.'
		);
		getSettingsStore().set('tempUnit', 'F');
		expect(ecoSub()).toContain('idles at 277 °F to save power');
	});
});

/**
 * The "Weight estimate model" row (#675, spec §9.6.8) sits below "Stop on
 * estimated weight without a scale" and shows the core's words and button
 * for each state; the button runs Use defaults, or Learn again after it.
 */
describe('BrewDefaultsSection weight estimate model row', () => {
	let component: ReturnType<typeof mount> | null = null;

	beforeAll(async () => {
		await initTestWasm();
	});

	afterEach(() => {
		if (component) unmount(component);
		component = null;
		document.body.innerHTML = '';
		getFlowCalStore().retention = null;
	});

	function view(over: Partial<RetentionView>): RetentionView {
		return {
			machine: FlowCalMachine.Ready,
			useDefaults: false,
			fit: { baseG: 6, shots: 0, adopted: false },
			baseInUseG: 6,
			row: 'Using standard values. Weigh 8 or more shots with a scale to learn this machine\'s.',
			button: 'Use defaults',
			buttonEnabled: true,
			useDefaultsToast: 'The weight estimate uses standard values again.',
			...over
		};
	}

	function row(): { titles: string[]; sub: string; button: HTMLButtonElement | null } {
		const target = document.body.appendChild(document.createElement('div'));
		component = mount(BrewDefaultsSection, { target });
		flushSync();
		const rows = [...target.querySelectorAll('.st-row')];
		const titles = rows.map((r) => r.querySelector('.st-row-title')?.textContent?.trim() ?? '');
		const el = rows.find(
			(r) => r.querySelector('.st-row-title')?.textContent?.trim() === 'Weight estimate model'
		);
		return {
			titles,
			sub: el?.querySelector('.st-row-sub')?.textContent?.trim() ?? '',
			button: el?.querySelector<HTMLButtonElement>('[data-testid="retention-button"]') ?? null
		};
	}

	it('sits below the estimate switch and renders each state', () => {
		const states: [Partial<RetentionView>, string, string, boolean][] = [
			[{}, "Using standard values. Weigh 8 or more shots with a scale to learn this machine's.", 'Use defaults', true],
			[
				{ row: 'Learned from 12 weighed shots: the puck and group hold 0.95 g per g of dose + 9.1 g.' },
				'Learned from 12 weighed shots: the puck and group hold 0.95 g per g of dose + 9.1 g.',
				'Use defaults',
				true
			],
			[
				{ row: 'Standard values are still more accurate on your shots.' },
				'Standard values are still more accurate on your shots.',
				'Use defaults',
				true
			],
			[
				{ useDefaults: true, button: 'Learn again', row: 'Using standard values: the puck and group hold 0.95 g per g of dose + 6 g.' },
				'Using standard values: the puck and group hold 0.95 g per g of dose + 6 g.',
				'Learn again',
				true
			],
			[
				{ machine: FlowCalMachine.Remote, buttonEnabled: false, row: 'Change on the hub.' },
				'Change on the hub.',
				'Use defaults',
				false
			]
		];
		for (const [over, sub, button, enabled] of states) {
			getFlowCalStore().retention = view(over);
			const r = row();
			const at = r.titles.indexOf('Weight estimate model');
			expect(r.titles[at - 1]).toBe('Stop on estimated weight without a scale');
			expect(r.sub).toBe(sub);
			expect(r.button?.textContent?.trim()).toBe(button);
			expect(r.button?.disabled).toBe(!enabled);
			unmount(component!);
			component = null;
			document.body.innerHTML = '';
		}
	});

	it('runs Use defaults, or Learn again after it', () => {
		const store = getFlowCalStore();
		const use = vi.spyOn(store, 'useRetentionDefaults').mockResolvedValue();
		const again = vi.spyOn(store, 'learnRetentionAgain').mockResolvedValue();
		store.retention = view({});
		row().button?.click();
		expect(use).toHaveBeenCalledTimes(1);
		unmount(component!);
		component = null;
		document.body.innerHTML = '';
		store.retention = view({ useDefaults: true, button: 'Learn again' });
		row().button?.click();
		expect(again).toHaveBeenCalledTimes(1);
		use.mockRestore();
		again.mockRestore();
	});

	it('is hidden before the core has a view', () => {
		expect(row().titles).not.toContain('Weight estimate model');
	});
});

/**
 * #1095: the Steam time stepper sends the user's own time
 * (`set_steam_time`), which wins over one set from milk weight; the steam
 * temperature still goes in the targets push.
 */
describe('BrewDefaultsSection steam time', () => {
	let component: ReturnType<typeof mount> | null = null;

	beforeAll(async () => {
		await initTestWasm();
	});

	afterEach(() => {
		if (component) unmount(component);
		component = null;
		document.body.innerHTML = '';
	});

	function row(root: HTMLElement, title: string): Element {
		const found = [...root.querySelectorAll('.st-row')].find(
			(r) => r.querySelector('.st-row-title')?.textContent?.trim() === title
		);
		if (!found) throw new Error(`no ${title} row`);
		return found;
	}

	it('the time goes as the user’s, the temperature with the targets', async () => {
		const { default: WithAppContext } = await import('#lib/testing/WithAppContext.svelte');
		const setSteamTime = vi.fn(async () => {});
		const pushSteamHotwater = vi.fn(async () => {});
		const settings = getSettingsStore();
		settings.set('qcSteamTimeS', 30);
		const target = document.body.appendChild(document.createElement('div'));
		component = mount(WithAppContext, {
			target,
			props: { app: { setSteamTime, pushSteamHotwater } as never, component: BrewDefaultsSection }
		});
		flushSync();
		row(target, 'Steam time').querySelector<HTMLButtonElement>('[aria-label^="Increase"]')!.click();
		flushSync();
		expect(setSteamTime).toHaveBeenCalledOnce();
		const sent = (setSteamTime.mock.calls[0] as unknown as [number])[0];
		expect(sent).toBeGreaterThan(30);
		expect(settings.current.qcSteamTimeS).toBe(sent);
		expect(pushSteamHotwater).not.toHaveBeenCalled();
		row(target, 'Steam temperature').querySelector<HTMLButtonElement>('[aria-label^="Increase"]')!.click();
		flushSync();
		expect(pushSteamHotwater).toHaveBeenCalledOnce();
		expect(setSteamTime).toHaveBeenCalledOnce();
	});
});
