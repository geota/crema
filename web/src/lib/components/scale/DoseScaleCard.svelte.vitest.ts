/**
 * Devices' Dose scale card and role sheet (#666, the dual-scale design's Main
 * and RoleSheet boards).
 */

import { afterEach, beforeEach, beforeAll, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { initTestWasm } from '#lib/testing/test-init.js';
import { ButtonKind, DoseFollowStatus } from '#lib/core/crema-core.js';
import { NO_DOSE_SCALE, type DoseScaleView } from '#lib/state/ui-state.svelte.js';
import { rememberDevice } from '#lib/ble/launch-reconnect.js';
import type { CremaApp } from '#lib/state/index.js';
import type { ScaleCapabilities } from '#lib/core/index.js';
import DoseScaleCard from './DoseScaleCard.svelte';
import DoseRoleSheet from './DoseRoleSheet.svelte';

let component: ReturnType<typeof mount> | null = null;

beforeAll(async () => {
	await initTestWasm();
});

beforeEach(() => localStorage.clear());
afterEach(() => {
	if (component) unmount(component);
	component = null;
	document.body.innerHTML = '';
});

function card(dose: DoseScaleView) {
	const cbs = {
		connectDoseScale: vi.fn(),
		forgetDoseScale: vi.fn(),
		chooseAnotherScale: vi.fn(),
		onTare: vi.fn(),
		onFill: vi.fn(),
		disconnectDoseScale: vi.fn()
	};
	if (dose.remembered) rememberDevice('dose-scale', { id: 'abcd4f21', name: 'Skale II' });
	const app = { state: { current: { doseScale: dose } }, ...cbs } as unknown as CremaApp;
	const target = document.body.appendChild(document.createElement('div'));
	component = mount(DoseScaleCard, {
		target,
		props: { app, dose, weightUnit: 'g', onTare: cbs.onTare, onFill: cbs.onFill }
	});
	flushSync();
	const button = (name: string) =>
		[...target.querySelectorAll('button')].find((b) => b.textContent?.trim() === name) ?? null;
	return { target, cbs, button, text: () => target.textContent?.replace(/\s+/g, ' ') ?? '' };
}

const CONNECTED: DoseScaleView = {
	...NO_DOSE_SCALE,
	state: 'ready',
	deviceId: 'abcd4f21',
	name: 'Skale II',
	remembered: true,
	weight: 18.1,
	follow: { status: DoseFollowStatus.Captured, doseG: 18.1 }
};

describe('DoseScaleCard', () => {
	it('no dose scale: what it is for, and Pair', () => {
		const c = card(NO_DOSE_SCALE);
		expect(c.text()).toContain('No scale assigned');
		c.button('Pair')!.click();
		expect(c.cbs.connectDoseScale).toHaveBeenCalledOnce();
		expect(c.button('Tare')).toBeNull();
	});

	it('connected: name and short id, live weight, status, Tare', () => {
		const c = card(CONNECTED);
		expect(c.text()).toContain('…4F21');
		expect(c.text()).toContain('18.1g');
		expect(c.text()).toContain("Steady · Brew's dose is 18.1 g");
		c.button('Tare')!.click();
		expect(c.cbs.onTare).toHaveBeenCalledOnce();
	});

	it('Fill Brew\'s dose is a switch that turns it off', () => {
		const c = card(CONNECTED);
		const sw = c.target.querySelector<HTMLButtonElement>('[role="switch"]')!;
		expect(sw.getAttribute('aria-checked')).toBe('true');
		sw.click();
		expect(c.cbs.onFill).toHaveBeenCalledWith(false);
	});

	it('the Buttons row shows for a scale whose buttons reach Crema', () => {
		expect(card(CONNECTED).text()).not.toContain('tares this scale');
		component && unmount(component);
		const caps = { buttons: { kind: ButtonKind.CircleSquare, long_press: false } } as unknown as ScaleCapabilities;
		expect(card({ ...CONNECTED, capabilities: caps }).text()).toContain(
			"Circle tares this scale. Start / stop shot isn't offered here."
		);
	});

	it('Disconnect dose scale', () => {
		const c = card(CONNECTED);
		c.button('Disconnect')!.click();
		expect(c.cbs.disconnectDoseScale).toHaveBeenCalledOnce();
	});

	it('remembered but down: reconnect, choose another, and forget are separate', () => {
		const c = card({ ...NO_DOSE_SCALE, remembered: true, state: 'disconnected' });
		expect(c.text()).toContain('Not connected');
		c.button('Reconnect')!.click();
		c.button('Choose another')!.click();
		c.button('Forget')!.click();
		expect(c.cbs.connectDoseScale).toHaveBeenCalledOnce();
		expect(c.cbs.chooseAnotherScale).toHaveBeenCalledWith('dose-scale');
		expect(c.cbs.forgetDoseScale).toHaveBeenCalledOnce();
	});
});

describe('DoseRoleSheet', () => {
	function sheet(cupWeight: number, doseWeight: number) {
		const cbs = { onConfirm: vi.fn(), onNotNow: vi.fn() };
		const props = $state({
			role: 'Dose scale',
			candidateLabel: 'Skale II · …4F21',
			otherLabel: 'Skale II · …D66A',
			candidateWeight: doseWeight,
			otherWeight: cupWeight,
			canConfirm: true,
			locked: false,
			weightUnit: 'g' as const,
			...cbs
		});
		const target = document.body.appendChild(document.createElement('div'));
		component = mount(DoseRoleSheet, { target, props });
		flushSync();
		const primary = () => target.querySelector<HTMLButtonElement>('.drs-primary')!;
		return { target, cbs, props, primary };
	}

	it('confirms only the newly selected scale and identity', () => {
		const s = sheet(0, 0);
		expect(s.target.textContent).toContain('Confirm dose scale');
		expect(s.primary().textContent?.trim()).toBe('Use Skale II · …4F21 as dose scale');
		s.primary().click();
		expect(s.cbs.onConfirm).toHaveBeenCalledWith();
	});

	it('movement on the other scale highlights its weight without changing the confirmation', () => {
		const s = sheet(0, 0);
		s.props.otherWeight = 42.6;
		flushSync();
		expect(s.target.querySelector('.drs-opt.is-moved')!.textContent).toContain('…D66A');
		expect(s.primary().textContent?.trim()).toBe('Use Skale II · …4F21 as dose scale');
	});

	it('Not now, and Escape, decline', () => {
		const s = sheet(0, 0);
		[...s.target.querySelectorAll('button')].find((b) => b.textContent?.trim() === 'Cancel')!.click();
		document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
		expect(s.cbs.onNotNow).toHaveBeenCalledTimes(2);
		expect(s.cbs.onConfirm).not.toHaveBeenCalled();
	});
});
