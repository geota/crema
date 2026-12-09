/**
 * The phone top bar's contract with a route (`usePhoneBar`) and its Devices
 * sheet, which must act like the rail's device buttons.
 */
import '#lib/testing/dom-stubs.js';
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, unmount, type Component } from 'svelte';
import XIcon from 'phosphor-svelte/lib/XIcon';
import type { CremaApp } from '#lib/state/index.js';
import { initTestWasm } from '#lib/testing/test-init.js';
import { getBeanStore } from '#lib/bean/index.js';
import { getSettingsStore } from '#lib/settings/index.js';
import { getGrinderLinkStore } from '#lib/grinder/connected-link.svelte.js';
import { GrinderState } from '#lib/core/crema-core.js';
import { NO_DOSE_SCALE, NO_GRINDER, type ConnectedGrinderView } from '#lib/state/ui-state.svelte.js';
import PhoneTopBar from './PhoneTopBar.svelte';
import DoseRoleHost from '#lib/components/scale/DoseRoleHost.svelte';
import { rememberDevice } from '#lib/ble/launch-reconnect.js';
import PhoneBarRoute from '#lib/testing/PhoneBarRoute.svelte';
import { phoneBarConfig, phoneDevicesOpen, setPhoneDevicesOpen, type PhoneBarConfig } from './phone-bar.svelte';

// jsdom has no Web Animations, which the sheet's transition starts on open.
Element.prototype.animate = vi.fn(
	() => ({ cancel: vi.fn(), finish: vi.fn() }) as unknown as Animation
);

describe('PhoneTopBar', () => {
	const mounted: ReturnType<typeof mount>[] = [];

	beforeAll(async () => {
		await initTestWasm();
	});

	beforeEach(() => {
		localStorage.clear();
		getBeanStore().clearAll();
		getGrinderLinkStore().reload();
		getSettingsStore().reset();
	});

	afterEach(() => {
		while (mounted.length) unmount(mounted.pop()!);
		setPhoneDevicesOpen(false);
		flushSync();
		document.body.innerHTML = '';
	});

	function render(state: Record<string, unknown> = {}) {
		const target = document.body.appendChild(document.createElement('div'));
		const current = $state({
			de1State: 'idle',
			scaleState: 'idle',
			de1Diagnostics: {},
			doseScale: { ...NO_DOSE_SCALE },
			grinder: NO_GRINDER,
			...state
		});
		let pairing = $state<{ role: 'scale' | 'dose-scale'; stage: 'choosing' | 'connecting' | 'identifying' } | null>(null);
		let locked = $state(false);
		let identification = $state<{ role: 'scale' | 'dose-scale'; candidate: { id: string; name: string }; other: { id: string; name: string } } | null>(null);
		const app = {
			get scaleAssignmentLocked() { return locked; },
			set scaleAssignmentLocked(v) { locked = v; },
			get scalePairing() { return pairing; },
			set scalePairing(v) { pairing = v; },
			get scaleIdentification() { return identification; },
			set scaleIdentification(v) { identification = v; },
			state: { current },
			connectDe1: vi.fn(),
			connectScale: vi.fn(),
			connectDoseScale: vi.fn(),
			disconnectDoseScale: vi.fn(),
			chooseAnotherScale: vi.fn(),
			forgetScale: vi.fn(),
			forgetDoseScale: vi.fn(),
			confirmScaleIdentification: vi.fn(),
			dismissScaleIdentification: vi.fn(),
			disconnectDe1: vi.fn(),
			disconnectScale: vi.fn(),
			connectGrinder: vi.fn(),
			reconnectGrinder: vi.fn(),
			disconnectGrinder: vi.fn(),
			retryReconnect: vi.fn()
		};
		mounted.push(mount(PhoneTopBar, { target, props: { app: app as unknown as CremaApp } }));
		mounted.push(mount(DoseRoleHost, { target, props: { app: app as unknown as CremaApp } }));
		flushSync();
		return { app, target, current };
	}
	const route = (props: { config: () => PhoneBarConfig }) => {
		const c = mount(PhoneBarRoute, { target: document.body, props });
		flushSync();
		return c;
	};
	const labels = (root: Element) =>
		[...root.querySelectorAll('.ptop-action')].map((a) => a.getAttribute('aria-label'));
	const button = (name: string): HTMLButtonElement => {
		const found = [...document.querySelectorAll('button')].find(
			(b) => b.textContent?.trim() === name
		);
		if (!found) throw new Error(`no ${name} button`);
		return found;
	};
	function openDevices(): void {
		setPhoneDevicesOpen(true);
		flushSync();
	}

	it('shows the nav title and only the gear with no route config, as Android', () => {
		const { target } = render();
		expect(target.querySelector('.ptop-title')?.textContent).toBe('Brew');
		expect(labels(target)).toEqual(['Settings']);
	});

	it('a route that asks for Bluetooth gets the action, and it opens the Devices sheet', () => {
		const { target } = render();
		mounted.push(route({ config: () => ({ actions: ['devices', 'settings'] }) }));
		expect(labels(target)).toEqual(['Devices', 'Settings']);
		target.querySelector<HTMLButtonElement>('[aria-label="Devices"]')!.click();
		flushSync();
		expect(document.querySelector('[role="dialog"]')?.textContent).toContain('Devices');
	});

	it('a pushed screen swaps the mark and title for ←, and its name is the h1', () => {
		const { target } = render();
		const onBack = vi.fn();
		mounted.push(
			route({
				config: () => ({
					title: 'Water & maintenance',
					back: { label: 'Back to Settings', onBack, subtitle: 'Sey' },
					actions: []
				})
			})
		);
		expect(target.querySelector('.ptop-mark')).toBeNull();
		expect(target.querySelector('.ptop-title')).toBeNull();
		expect(labels(target)).toEqual(['Back to Settings']);
		const h1 = target.querySelector('h1')!;
		expect(h1.textContent).toBe('Water & maintenance');
		expect(document.activeElement).toBe(h1);
		expect(target.textContent).toContain('Sey');
		target.querySelector<HTMLButtonElement>('[aria-label="Back to Settings"]')!.click();
		expect(onBack).toHaveBeenCalledOnce();
	});

	it('an editor bar carries worded actions, and a disabled action stays inert', () => {
		const { target } = render();
		const save = vi.fn();
		mounted.push(
			route({
				config: () => ({
					title: 'Untitled bag',
					back: { label: 'Back to Beans', onBack: vi.fn(), breadcrumb: 'New bean' },
					actions: [
						{ id: 'save', label: 'Save', text: 'Save', primary: true, onclick: save },
						{ id: 'x', label: 'Export', icon: XIcon as Component, disabled: true }
					]
				})
			})
		);
		expect(target.textContent).toContain('New bean ›');
		button('Save').click();
		expect(save).toHaveBeenCalledOnce();
		expect(target.querySelector<HTMLButtonElement>('[aria-label="Export"]')!.disabled).toBe(true);
	});

	it('keeps the title out of the heading outline', () => {
		const { target } = render();
		expect(target.querySelector('h1')).toBeNull();
		expect(target.querySelector('.ptop-title')?.getAttribute('aria-hidden')).toBe('true');
	});

	it('takes the title and actions from the route, and gives them back on unmount', () => {
		const { target } = render();
		const onclick = vi.fn();
		const r = route({
			config: () => ({
				title: 'Beans',
				actions: [{ id: 'x', label: 'Import', icon: XIcon as Component, onclick }, 'settings']
			})
		});
		flushSync();
		expect(target.querySelector('.ptop-title')?.textContent).toBe('Beans');
		expect(labels(target)).toEqual(['Import', 'Settings']);
		target.querySelector<HTMLButtonElement>('[aria-label="Import"]')!.click();
		expect(onclick).toHaveBeenCalledOnce();

		unmount(r);
		flushSync();
		expect(phoneBarConfig()).toBeNull();
		expect(target.querySelector('.ptop-title')?.textContent).toBe('Brew');
	});

	it('a route unmounting late does not clear the next route', () => {
		render();
		const first = route({ config: () => ({ title: 'One' }) });
		route({ config: () => ({ title: 'Two' }) });
		unmount(first);
		flushSync();
		expect(phoneBarConfig()?.title).toBe('Two');
	});

	it('a route that re-reads its config on the way out keeps off the next route', () => {
		render();
		let title = $state('One');
		const first = route({ config: () => ({ title }) });
		route({ config: () => ({ title: 'Two' }) });
		title = 'One again';
		flushSync();
		expect(phoneBarConfig()?.title).toBe('Two');
		unmount(first);
		flushSync();
		expect(phoneBarConfig()?.title).toBe('Two');
	});

	it('Pair connects the device from the Devices sheet', () => {
		const { app } = render();
		openDevices();
		document.querySelector<HTMLButtonElement>('[aria-label="Pair machine"]')!.click();
		expect(app.connectDe1).toHaveBeenCalledOnce();
		document.querySelector<HTMLButtonElement>('[aria-label="Pair brew scale"]')!.click();
		expect(app.connectScale).toHaveBeenCalledOnce();
		document.querySelector<HTMLButtonElement>('[aria-label="Pair dose scale"]')!.click();
		expect(app.connectDoseScale).toHaveBeenCalledOnce();
	});

	it('a connected device offers Disconnect, a reconnecting one Retry now', () => {
		rememberDevice('scale', { id: 'lunar-id', name: 'Lunar' });
		const { app } = render({ de1State: 'ready', scaleState: 'reconnecting', scaleName: 'Lunar' });
		openDevices();
		expect(document.body.textContent).toContain('Lunar');
		button('Disconnect').click();
		expect(app.disconnectDe1).toHaveBeenCalledOnce();
		button('Retry now').click();
		expect(app.retryReconnect).toHaveBeenCalledWith('scale');
	});

	it('dose scale actions are independent of the cup scale', () => {
		const { app, current } = render({ doseScale: { ...NO_DOSE_SCALE, state: 'reconnecting' } });
		openDevices();
		document.querySelector<HTMLButtonElement>('[aria-label="Retry dose scale now"]')!.click();
		expect(app.retryReconnect).toHaveBeenCalledWith('dose-scale');
		current.doseScale = { ...NO_DOSE_SCALE, state: 'ready', name: 'Skale II' };
		flushSync();
		document.querySelector<HTMLButtonElement>('[aria-label="Disconnect dose scale"]')!.click();
		expect(app.disconnectDoseScale).toHaveBeenCalledOnce();
		expect(app.disconnectScale).not.toHaveBeenCalled();
	});

	it('both scale pair buttons wait for the open chooser and recover when it closes', () => {
		const { app, current } = render();
		openDevices();
		app.connectDoseScale.mockImplementation(() => {
			current.doseScale = { ...NO_DOSE_SCALE, state: 'connecting' };
			app.scalePairing = { role: 'dose-scale', stage: 'choosing' };
		});
		const cup = document.querySelector<HTMLButtonElement>('[aria-label="Pair brew scale"]')!;
		const dose = document.querySelector<HTMLButtonElement>('[aria-label="Pair dose scale"]')!;
		dose.click();
		flushSync();
		expect(document.body.textContent).toContain('Choosing in browser…');
		expect(cup.disabled).toBe(true);
		expect(dose.disabled).toBe(true);
		cup.click();
		dose.click();
		expect(app.connectScale).not.toHaveBeenCalled();
		expect(app.connectDoseScale).toHaveBeenCalledOnce();
		current.doseScale = { ...NO_DOSE_SCALE, state: 'idle' };
		app.scalePairing = null;
		flushSync();
		expect(cup.disabled).toBe(false);
		expect(dose.disabled).toBe(false);
	});

	it('remembered scales have independent reconnect, choose and forget controls', () => {
		rememberDevice('scale', { id: 'cup-id', name: 'BOOKOO' });
		rememberDevice('dose-scale', { id: 'dose-id', name: 'Skale II' });
		const { app } = render();
		openDevices();
		expect(document.body.textContent).toContain('…UPID');
		expect(document.body.textContent).toContain('…SEID');
		expect(document.body.textContent).not.toContain('Swap roles');
		document.querySelector<HTMLButtonElement>('[aria-label="Reconnect brew scale"]')!.click();
		document.querySelector<HTMLButtonElement>('[aria-label="Choose another dose scale"]')!.click();
		document.querySelector<HTMLButtonElement>('[aria-label="Forget dose scale"]')!.click();
		expect(app.connectScale).toHaveBeenCalledOnce();
		expect(app.chooseAnotherScale).toHaveBeenCalledWith('dose-scale');
		expect(app.forgetDoseScale).toHaveBeenCalledOnce();
	});

	it('the global identification prompt confirms only the candidate', () => {
		const { app, current, target } = render();
		openDevices();
		current.doseScale = { ...NO_DOSE_SCALE, state: 'ready', name: 'Skale II' };
		app.scalePairing = { role: 'dose-scale', stage: 'identifying' };
		app.scaleIdentification = { role: 'dose-scale', candidate: { id: 'dose-id', name: 'Skale II' }, other: { id: 'cup-id', name: 'Skale II' } };
		flushSync();
		expect(phoneDevicesOpen()).toBe(false);
		expect(target.querySelector('.drs-panel')?.textContent).toContain('Confirm dose scale');
		button('Use Skale II · …SEID as dose scale').click();
		expect(app.confirmScaleIdentification).toHaveBeenCalledOnce();
	});

	it('identification scrim disappears during active flow and returns when idle', () => {
		const { app, current, target } = render();
		current.doseScale = { ...NO_DOSE_SCALE, state: 'ready', name: 'Skale II' };
		app.scalePairing = { role: 'dose-scale', stage: 'identifying' };
		app.scaleIdentification = { role: 'dose-scale', candidate: { id: 'dose-id', name: 'Skale II' }, other: { id: 'cup-id', name: 'Skale II' } };
		flushSync();
		expect(target.querySelector('.drs-scrim')).not.toBeNull();
		app.scaleAssignmentLocked = true;
		flushSync();
		expect(target.querySelector('.drs-scrim')).toBeNull();
		app.scaleAssignmentLocked = false;
		flushSync();
		expect(target.querySelector('.drs-scrim')).not.toBeNull();
	});

	it('nothing to tap while a device is connecting', () => {
		const { app } = render({ de1State: 'connecting' });
		openDevices();
		const pair = document.querySelector<HTMLButtonElement>('[aria-label="Pair machine"]')!;
		expect(pair.disabled).toBe(true);
		expect(app.connectDe1).not.toHaveBeenCalled();
	});

	it('the Bluetooth action turns copper when the DE1 is connected', () => {
		const { target } = render({ de1State: 'ready' });
		mounted.push(route({ config: () => ({ actions: ['devices'] }) }));
		const action = target.querySelector('.ptop-action[aria-label^="Devices"]')!;
		expect(action.getAttribute('aria-label')).toBe('Devices, DE1 connected');
		expect(action.classList.contains('is-accent')).toBe(true);
	});

	describe('the grinder row', () => {
		const MOTTO = 'bookoo-motto-80';
		/** One of the user's grinders connects over Bluetooth: a device links to it. */
		function linkMotto(): void {
			const motto = getBeanStore().addGrinder('', MOTTO)!;
			getGrinderLinkStore().link('dev-1', motto.id);
		}
		const kinds = () =>
			[...document.querySelectorAll('.pdev-kind, .role-title')].map((k) => k.textContent?.trim());
		const connected = (over: Partial<ConnectedGrinderView> = {}): ConnectedGrinderView => ({
			...NO_GRINDER,
			state: 'ready',
			deviceId: 'dev-1',
			name: 'BOOKOO MT80',
			model: MOTTO,
			reading: {
				at_ms: 1,
				state: GrinderState.Idle,
				raw_state: 'IDLE',
				setting: { value: '2.4', number: 2.4 },
				settings: {}
			},
			...over
		});

		it('toggle off: no grinder row, even with a Bluetooth grinder', () => {
			linkMotto();
			render({ grinder: connected() });
			openDevices();
			expect(kinds()).toEqual(['Machine', 'Brew scale', 'Dose scale']);
		});

		it('toggle on without a Bluetooth grinder: no grinder row', () => {
			getBeanStore().addGrinder('Niche Zero');
			getSettingsStore().set('grinderInDevices', true);
			render();
			openDevices();
			expect(kinds()).toEqual(['Machine', 'Brew scale', 'Dose scale']);
		});

		it('toggle on with one: a Beta grinder row whose status is the grind, never the battery', () => {
			linkMotto();
			getSettingsStore().set('grinderInDevices', true);
			const { app } = render({ grinder: connected(), scaleBattery: 82 });
			openDevices();
			expect(kinds()).toEqual(['Machine', 'Brew scale', 'Dose scale', 'GrinderBeta']);
			const row = document.querySelectorAll('.pdev-row')[3]!;
			expect(row.querySelector('.pdev-name')?.textContent).toBe('BOOKOO Motto 80');
			expect(row.querySelector('.pdev-stat')?.textContent?.trim()).toBe('Connected · Grind 2.4');
			expect(row.textContent).not.toContain('%');
			row.querySelector<HTMLButtonElement>('[aria-label="Disconnect grinder"]')!.click();
			expect(app.disconnectGrinder).toHaveBeenCalledOnce();
		});

		it('Pair connects the grinder', () => {
			linkMotto();
			getSettingsStore().set('grinderInDevices', true);
			const { app } = render();
			openDevices();
			expect(document.body.textContent).toContain('Not connected');
			document.querySelector<HTMLButtonElement>('[aria-label="Pair grinder"]')!.click();
			expect(app.connectGrinder).toHaveBeenCalledOnce();
		});

		it('a reconnecting grinder offers Retry now', () => {
			linkMotto();
			getSettingsStore().set('grinderInDevices', true);
			const { app } = render({ grinder: connected({ state: 'reconnecting' }) });
			openDevices();
			document.querySelector<HTMLButtonElement>('[aria-label="Retry grinder now"]')!.click();
			expect(app.retryReconnect).toHaveBeenCalledWith('grinder');
		});

		it('a grinder that stopped sending data reconnects the same device', () => {
			linkMotto();
			getSettingsStore().set('grinderInDevices', true);
			const { app } = render({
				grinder: { ...NO_GRINDER, state: 'failed', problem: { kind: 'no-data' } }
			});
			openDevices();
			document.querySelector<HTMLButtonElement>('[aria-label="Pair grinder"]')!.click();
			expect(app.reconnectGrinder).toHaveBeenCalledOnce();
			expect(app.connectGrinder).not.toHaveBeenCalled();
		});
	});
});
