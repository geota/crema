/**
 * Devices › Scale, direction C (#988, `scale-page-redesign.md`): the table's
 * rows are the instruments. Mounted with a stand-in `CremaApp` whose snapshot
 * each test sets; the actions are spies, so the test checks that Tare and the
 * timer still call the same methods.
 */

import '#lib/testing/dom-stubs.js';
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';

const layout = vi.hoisted(() => ({ current: false }));
vi.mock('#lib/shell/phone.svelte.js', () => ({ phoneLayout: layout }));
vi.mock('$app/navigation', () => ({ goto: vi.fn(), beforeNavigate: vi.fn(), afterNavigate: vi.fn() }));

import { page } from '$app/state';
import { initTestWasm } from '#lib/testing/test-init.js';
import { ContainerShape, DoseFollowStatus, ScaleRole, UsualScale, VesselSource } from '#lib/core/crema-core.js';
import { getBeanStore } from '#lib/bean/index.js';
import { NO_DOSE_SCALE, NO_VESSEL, type DoseScaleView, type VesselView } from '#lib/state/ui-state.svelte.js';
import { rememberDevice } from '#lib/ble/launch-reconnect.js';
import type { CremaApp } from '#lib/state/index.js';
import { getSettingsStore } from '#lib/settings/index.js';
import { ReactiveBox } from '#lib/testing/reactive-box.svelte.js';
import WithAppContext from '#lib/testing/WithAppContext.svelte';
import DevicesPage from './+page.svelte';

// jsdom has no Web Animations, which a sheet's transition starts on open.
// Each one ends at once, so a closed sheet leaves the page.
Element.prototype.animate = vi.fn(() => {
	const animation = { cancel: vi.fn(), finish: vi.fn(), onfinish: null as (() => void) | null };
	queueMicrotask(() => animation.onfinish?.());
	return animation as unknown as Animation;
});
const settled = () => new Promise((done) => setTimeout(done));

let component: ReturnType<typeof mount> | null = null;

beforeAll(async () => {
	await initTestWasm();
});
beforeEach(() => {
	localStorage.clear();
	getSettingsStore().reset();
	page.url = new URL('http://localhost/scale');
	layout.current = false;
});
afterEach(() => {
	if (component) unmount(component);
	component = null;
	document.body.innerHTML = '';
	vi.useRealTimers();
});

const DOSE: DoseScaleView = {
	...NO_DOSE_SCALE,
	state: 'ready',
	deviceId: 'dose9c07',
	name: 'Dose Mini',
	remembered: true,
	weight: 18.1,
	follow: { status: DoseFollowStatus.Captured, doseG: 18.1 }
};

interface Snap {
	scaleState?: string;
	scaleWeight?: number | null;
	doseScale?: DoseScaleView;
	scaleCapabilities?: Record<string, unknown> | null;
	scaleTimer?: number | null;
	scaleNet?: number | null;
	vessels?: Record<ScaleRole, VesselView>;
	machineStateName?: string;
}

function render(snap: Snap = {}) {
	if (snap.scaleState && snap.scaleState !== 'idle') rememberDevice('scale', { id: 'brew4f21', name: 'Brew Lunar' });
	if (snap.doseScale?.remembered) rememberDevice('dose-scale', { id: 'dose9c07', name: 'Dose Mini' });
	const calls = {
		tareScale: vi.fn(async () => {}),
		tareDoseScale: vi.fn(async () => {}),
		retryReconnect: vi.fn(),
		connectScale: vi.fn(async () => {}),
		connectDoseScale: vi.fn(async () => {}),
		startTimer: vi.fn(async () => {}),
		stopTimer: vi.fn(async () => {}),
		resetTimer: vi.fn(async () => {}),
		resetScalePeaks: vi.fn(async () => {}),
		scaleBeep: vi.fn(async () => {}),
		powerOffScale: vi.fn(async () => {}),
		applyScaleOffOnSleep: vi.fn(async () => {}),
		setDoseFillBrew: vi.fn(async () => {}),
		setDoseCupTare: vi.fn(async () => {}),
		setDoseAvoidAuto: vi.fn(async () => {}),
		pickContainer: vi.fn(async () => {}),
		sayTareRefused: vi.fn(),
		steadyWeightG: () => null
	};
	const box = new ReactiveBox({
				scaleState: 'idle',
				scaleWeight: null,
				scaleName: 'Brew Lunar',
				scaleBattery: 82,
				scaleCapabilities: null,
				scaleTimer: null,
				scaleFlow: null,
				doseScale: NO_DOSE_SCALE,
				activeProfileName: null,
				grinder: { state: 'idle' },
				...snap
	});
	const app = {
		state: {
			get current() {
				return box.value;
			}
		},
		scalePairing: null,
		scaleAssignmentLocked: false,
		scaleAssignmentsVersion: 0,
		resolvedCup: { dose: { value: 18 } },
		...calls
	} as unknown as CremaApp;
	const target = document.body.appendChild(document.createElement('div'));
	component = mount(WithAppContext, { target, props: { app, component: DevicesPage } });
	flushSync();
	const rows = () => [...target.querySelectorAll<HTMLElement>('.sir')];
	const button = (root: ParentNode, name: string) =>
		[...root.querySelectorAll('button')].find((b) => b.textContent?.trim() === name || b.getAttribute('aria-label') === name) ?? null;
	const text = (el: Element | null = target) => el?.textContent?.replace(/\s+/g, ' ').trim() ?? '';
	const set = (next: Snap) => {
		box.value = { ...box.value, ...next };
		flushSync();
	};
	return { target, calls, rows, button, text, set };
}

describe('Devices › Scale (direction C)', () => {
	it('no scale: one card and one Connect, which opens the Scales sheet', () => {
		const p = render();
		expect(p.text()).toContain('No scales connected');
		expect(p.text()).toContain('Crema works with one scale or two.');
		expect(p.rows()).toHaveLength(0);
		expect(p.text(), 'no Recent activity, no Quick settings').not.toMatch(/Recent activity|Quick settings|No settings yet/);
		p.button(p.target, 'Connect')!.click();
		flushSync();
		const sheet = document.querySelector('[role="dialog"]');
		expect(sheet?.textContent).toContain('Scales');
		expect(sheet?.textContent).toContain('Bluetooth · one scale or both');
		expect(sheet?.querySelectorAll('.role-control')).toHaveLength(2);
		expect(sheet?.textContent, 'scales only').not.toContain('Machine');
	});

	it('one brew scale is the hero, with the dose bar; Tare calls tareScale', () => {
		const p = render({ scaleState: 'ready', scaleWeight: 12.6 });
		const [row] = p.rows();
		expect(p.rows()).toHaveLength(1);
		expect(row.classList.contains('is-hero')).toBe(true);
		expect(p.text(row)).toContain('Brew scale');
		expect(p.text(row)).toContain('Brew Lunar · …4F21 · 82%');
		expect(p.text(row.querySelector('.sir-num'))).toBe('12.6g');
		expect(p.text(row)).toContain('Live');
		expect(p.text(row.querySelector('.sc-dosebar'))).toContain('12.6 / 18.0 g');
		p.button(row, 'Tare')!.click();
		expect(p.calls.tareScale).toHaveBeenCalledOnce();
		expect(p.calls.tareDoseScale).not.toHaveBeenCalled();
	});

	it('both scales: equal rows, Dose first, each Tare its own', () => {
		const p = render({ scaleState: 'ready', scaleWeight: 0, doseScale: DOSE });
		const rows = p.rows();
		expect(rows.map((r) => r.dataset.role)).toEqual(['dose-scale', 'scale']);
		expect(rows.some((r) => r.classList.contains('is-hero'))).toBe(false);
		expect(p.target.querySelector('.sc-dosebar'), 'the dose scale weighs the dose').toBeNull();
		expect(p.text(rows[0])).toContain("Steady · fills Brew's dose");
		p.button(rows[0], 'Tare')!.click();
		expect(p.calls.tareDoseScale).toHaveBeenCalledOnce();
		expect(p.calls.tareScale).not.toHaveBeenCalled();
	});

	it('the timer shows only for a scale that reports one, and still sends start, stop and reset', () => {
		expect(render({ scaleState: 'ready', scaleWeight: 0 }).button(document, 'Start scale timer')).toBeNull();
		unmount(component!);
		document.body.innerHTML = '';
		const p = render({ scaleState: 'ready', scaleWeight: 0, scaleCapabilities: { reports_timer: true, modes: [] }, scaleTimer: 0 });
		p.button(p.target, 'Start scale timer')!.click();
		flushSync();
		expect(p.calls.startTimer).toHaveBeenCalledOnce();
		p.button(p.target, 'Stop scale timer')!.click();
		p.button(p.target, 'Reset scale timer')!.click();
		expect(p.calls.stopTimer).toHaveBeenCalledOnce();
		expect(p.calls.resetTimer).toHaveBeenCalledOnce();
	});

	it('the brew scale drops: its row keeps its place, offers Retry now, and the notice explains', () => {
		const p = render({ scaleState: 'reconnecting', doseScale: DOSE });
		const brew = p.rows()[1];
		expect(p.text(brew.querySelector('.sir-num'))).toBe('--.-g');
		expect(p.button(brew, 'Tare')!.disabled).toBe(true);
		expect(p.text()).toContain("Brew scale is reconnecting. Shots stop by volume and time until it's back.");
		p.button(brew, 'Retry now')!.click();
		expect(p.calls.retryReconnect).toHaveBeenCalledWith('scale');
	});

	it('the dose scale drops: its last weigh holds, greyed', () => {
		const p = render({ scaleState: 'ready', scaleWeight: 0, doseScale: { ...DOSE, state: 'reconnecting', weight: null } });
		const dose = p.rows()[0];
		expect(p.text(dose.querySelector('.sir-num'))).toBe('18.1g');
		expect(dose.querySelector('.sir-num')!.classList.contains('is-stale')).toBe(true);
		expect(p.text(dose)).toContain('Reconnecting… · last weigh holds');
		expect(p.text(), 'only the brew scale changes a shot').not.toContain('Shots stop by volume');
	});

	it('Tare a dosing cup is a dose scale setting, never the brew scale\'s', () => {
		const p = render({ scaleState: 'ready', scaleWeight: 0, doseScale: DOSE });
		p.button(p.rows()[0], 'Dose scale settings')!.click();
		flushSync();
		const toggle = p.target.querySelector<HTMLButtonElement>('[aria-labelledby="sset-cup-tare"]')!;
		expect(toggle.getAttribute('aria-checked')).toBe('false');
		toggle.click();
		expect(p.calls.setDoseCupTare).toHaveBeenCalledWith(true);
		p.button(p.target, 'Back to scales')!.click();
		flushSync();
		p.button(p.rows()[1], 'Brew scale settings')!.click();
		flushSync();
		expect(p.target.querySelector('.sc-panel')).not.toBeNull();
		expect(p.text()).not.toContain('Tare a dosing cup');
	});

	it('the dose scale shows its own settings, and Avoid Auto when dosing where it can', () => {
		const capabilities = { modes: [], auto_stop_targets: [], auto_stop_modes: [], anti_mistouch: true, avoid_auto: 'Switches it to another mode.' } as unknown as DoseScaleView['capabilities'];
		const p = render({ scaleState: 'ready', scaleWeight: 0, doseScale: { ...DOSE, capabilities } });
		p.button(p.rows()[0], 'Dose scale settings')!.click();
		flushSync();
		const panel = p.target.querySelector('.sc-panel');
		expect(p.text(panel)).toContain('On the scale');
		expect(p.text(panel)).toContain('Anti-mistouch');
		expect(p.text(panel)).toContain('Switches it to another mode.');
		const toggle = panel!.querySelector<HTMLButtonElement>('[aria-labelledby="sset-avoid-auto"]')!;
		expect(toggle.getAttribute('aria-checked')).toBe('false');
		toggle.click();
		expect(p.calls.setDoseAvoidAuto).toHaveBeenCalledWith(true);
	});

	it('each scale beeps and powers off by itself, where the model can', () => {
		const capabilities = { modes: [], can_beep: true, can_power_off: true } as unknown as DoseScaleView['capabilities'];
		for (const [title, role] of [['Dose scale settings', ScaleRole.Dose], ['Brew scale settings', ScaleRole.Cup]] as const) {
			const p = render({
				scaleState: 'ready', scaleWeight: 0, scaleCapabilities: capabilities as unknown as Record<string, unknown>,
				doseScale: { ...DOSE, battery: 64, capabilities }
			});
			p.button(p.target, title)!.click();
			flushSync();
			const panel = p.target.querySelector('.sc-panel')!;
			p.button(panel, 'Beep')!.click();
			p.button(panel, 'Power off')!.click();
			expect(p.calls.scaleBeep).toHaveBeenCalledExactlyOnceWith(role);
			expect(p.calls.powerOffScale).toHaveBeenCalledExactlyOnceWith(role);
			expect(p.text(panel)).toContain(role === ScaleRole.Dose ? '64%' : '82%');
			unmount(component!);
			component = null;
			document.body.innerHTML = '';
		}
	});

	it('each scale that can be turned off has its own switch to go off with the DE1', () => {
		const settings = getSettingsStore();
		const capabilities = { modes: [], can_power_off: true } as unknown as DoseScaleView['capabilities'];
		const off = () => [settings.current.scaleOffOnSleep, settings.current.doseScaleOffOnSleep];
		for (const [title, role, on] of [
			['Dose scale settings', ScaleRole.Dose, [false, true]],
			['Brew scale settings', ScaleRole.Cup, [true, false]]
		] as const) {
			settings.reset();
			const p = render({
				scaleState: 'ready', scaleWeight: 0, scaleCapabilities: capabilities as unknown as Record<string, unknown>,
				doseScale: { ...DOSE, capabilities }
			});
			p.button(p.target, title)!.click();
			flushSync();
			const toggle = p.target.querySelector<HTMLButtonElement>('.sc-panel [aria-labelledby="sset-off-on-sleep"]')!;
			expect(toggle.getAttribute('aria-checked')).toBe('false');
			toggle.click();
			flushSync();
			expect(toggle.getAttribute('aria-checked')).toBe('true');
			expect(off()).toEqual(on);
			expect(p.calls.applyScaleOffOnSleep).toHaveBeenCalledExactlyOnceWith(role, true);
			unmount(component!);
			component = null;
			document.body.innerHTML = '';
		}
		settings.reset();
	});

	it('a dose scale with no such settings has no empty group', () => {
		const p = render({ scaleState: 'ready', scaleWeight: 0, doseScale: DOSE });
		p.button(p.rows()[0], 'Dose scale settings')!.click();
		flushSync();
		const text = p.text(p.target.querySelector('.sc-panel'));
		expect(text).not.toContain('On the scale');
		expect(text).not.toContain('Avoid Auto');
		expect(text).not.toMatch(/Beep|Power off|when the DE1 sleeps/);
	});

	it('wide: the cog opens that scale\'s settings beside the table, and Back closes them', () => {
		const p = render({ scaleState: 'ready', scaleWeight: 0, doseScale: DOSE });
		p.button(p.rows()[0], 'Dose scale settings')!.click();
		flushSync();
		const panel = p.target.querySelector('.sc-panel');
		expect(panel?.getAttribute('aria-label')).toBe('Dose scale settings');
		expect(p.text(panel)).toContain("Fill Brew's dose");
		expect(p.rows(), 'the weights stay on screen').toHaveLength(2);
		p.button(panel!, 'Back to scales')!.click();
		flushSync();
		expect(p.target.querySelector('.sc-panel')).toBeNull();
	});

	it('phone: the cog opens a bottom sheet; Reset peak lives in the brew scale\'s settings', () => {
		layout.current = true;
		const p = render({ scaleState: 'ready', scaleWeight: 0 });
		expect(p.button(p.target, 'Reset peak'), 'not on the page').toBeNull();
		p.button(p.rows()[0], 'Brew scale settings')!.click();
		flushSync();
		const sheet = document.querySelector('[role="dialog"]')!;
		expect(sheet.textContent).toContain('Brew scale');
		p.button(sheet, 'Reset peak')!.click();
		expect(p.calls.resetScalePeaks).toHaveBeenCalledOnce();
	});

	it('the number flashes copper after a tare', () => {
		vi.useFakeTimers();
		const p = render({ scaleState: 'ready', scaleWeight: 0 });
		p.button(p.rows()[0], 'Tare')!.click();
		flushSync();
		expect(p.rows()[0].querySelector('.sir-num')!.classList.contains('is-pulse')).toBe(true);
		vi.advanceTimersByTime(600);
		flushSync();
		expect(p.rows()[0].querySelector('.sir-num')!.classList.contains('is-pulse')).toBe(false);
	});
});

describe('Devices › Scale: the container on a scale (#670)', () => {
	const library = getBeanStore();
	const add = (name: string, emptyG: number, usualScale: UsualScale) => {
		const out = library.addContainer({ name, emptyG, shape: ContainerShape.Mug, usualScale });
		if (out.kind !== 'saved') throw new Error(out.details);
		return out.details;
	};
	const onCup = (containerId: string, others: string[] = []) => ({
		[ScaleRole.Cup]: { ...NO_VESSEL, containerId, source: VesselSource.Recognised, others },
		[ScaleRole.Dose]: NO_VESSEL
	});
	const hold = (el: Element) => {
		el.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true }));
		flushSync();
	};
	beforeEach(() => library.clearAll());

	it('tapping the weight sends the same tare as the Tare button', () => {
		const p = render({ scaleState: 'ready', scaleWeight: 12.6 });
		p.rows()[0].querySelector<HTMLButtonElement>('.sir-num')!.click();
		expect(p.calls.tareScale).toHaveBeenCalledOnce();
		expect(p.calls.tareDoseScale).not.toHaveBeenCalled();
	});

	it('a recognised container shows its chip, the net and its line', () => {
		const glass = add('Example glass', 350, UsualScale.Cup);
		const p = render({ scaleState: 'ready', scaleWeight: 350, scaleNet: 0, vessels: onCup(glass.id) });
		const row = p.rows()[0];
		expect(p.text(row.querySelector('.sir-num'))).toBe('0.0g net');
		expect(p.text(row.querySelector('.sir-vessel'))).toBe('Example glass gross 350.0 g · tap to tare');
		expect(p.text(row.querySelector('.sc-dosebar')), 'the dose bar leaves the glass out').toContain('0.0 / 18.0 g');
	});

	it('a long press lists what fits the scale, with Tare now and No container', () => {
		const glass = add('Example glass', 350, UsualScale.Cup);
		add('Example dosing cup', 42.6, UsualScale.Dose);
		const p = render({ scaleState: 'ready', scaleWeight: 350, scaleNet: 0, vessels: onCup(glass.id) });
		const open = () => hold(p.rows()[0].querySelector('.sir-num')!);
		const menu = () => [...p.target.querySelectorAll<HTMLButtonElement>('.vmenu-row')];
		const tap = (name: string) => {
			open();
			menu().find((b) => p.text(b).startsWith(name))!.click();
			flushSync();
		};
		open();
		expect(menu().map((b) => p.text(b))).toEqual(['Example glass 350.0 g', 'Tare now', 'No container', 'Edit containers…']);
		tap('Example glass');
		expect(p.calls.pickContainer).toHaveBeenLastCalledWith(ScaleRole.Cup, glass.id);
		tap('No container');
		expect(p.calls.pickContainer).toHaveBeenLastCalledWith(ScaleRole.Cup, null);
		expect(p.calls.tareScale).not.toHaveBeenCalled();
		tap('Tare now');
		expect(p.calls.tareScale).toHaveBeenCalledOnce();
	});

	it('the chip switches to the one other match', () => {
		const glass = add('Example glass', 350, UsualScale.Cup);
		const mug = add('Example mug', 350.5, UsualScale.Cup);
		const p = render({ scaleState: 'ready', scaleWeight: 350, scaleNet: 0, vessels: onCup(glass.id, [mug.id]) });
		p.button(p.target, 'Example glass · or Example mug?')!.click();
		expect(p.calls.pickContainer).toHaveBeenCalledWith(ScaleRole.Cup, mug.id);
		expect(p.calls.tareScale).not.toHaveBeenCalled();
	});

	it.each(['Espresso', 'HotWater'])('a long press opens the picker when idle, not during %s', (busy) => {
		for (const [machineStateName, opens] of [['Idle', true], [busy, false]] as const) {
			const p = render({ scaleState: 'ready', scaleWeight: 20, machineStateName });
			hold(p.rows()[0].querySelector('.sir-num')!);
			expect(p.target.querySelector('.vmenu') != null, machineStateName).toBe(opens);
			unmount(component!);
			component = null;
			document.body.innerHTML = '';
		}
	});

	it.each([['Espresso', false], ['HotWater', true]])('a tap on the weight during %s says why, and sends nothing', (machineStateName, hotWater) => {
		const p = render({ scaleState: 'ready', scaleWeight: 20, machineStateName });
		p.rows()[0].querySelector<HTMLButtonElement>('.sir-num')!.click();
		expect(p.calls.tareScale).not.toHaveBeenCalled();
		expect(p.calls.sayTareRefused).toHaveBeenCalledExactlyOnceWith(hotWater);
		// The Tare button is as it was: the core decides.
		p.button(p.rows()[0], 'Tare')!.click();
		expect(p.calls.tareScale).toHaveBeenCalledOnce();
	});

	it('the picker closes when its scale drops, and stays closed when it is back', async () => {
		const p = render({ scaleState: 'ready', scaleWeight: 20 });
		hold(p.rows()[0].querySelector('.sir-num')!);
		expect(p.target.querySelector('.vmenu')).not.toBeNull();
		p.set({ scaleState: 'reconnecting' });
		await settled();
		expect(p.target.querySelector('.vmenu')).toBeNull();
		p.set({ scaleState: 'ready' });
		await settled();
		expect(p.target.querySelector('.vmenu')).toBeNull();
	});

	it('the dose scale\'s weight still tares while the machine is busy', () => {
		const p = render({ doseScale: DOSE, machineStateName: 'HotWater' });
		p.rows()[0].querySelector<HTMLButtonElement>('.sir-num')!.click();
		expect(p.calls.tareDoseScale).toHaveBeenCalledOnce();
	});
});
