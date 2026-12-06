/**
 * Devices' Dose scale card and role sheet (#666, the dual-scale design's Main
 * and RoleSheet boards).
 */

import { afterEach, beforeAll, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { initTestWasm } from '#lib/testing/test-init.js';
import { ButtonKind, DoseFollowStatus } from '#lib/core/crema-core.js';
import { NO_DOSE_SCALE, type DoseScaleView } from '#lib/state/ui-state.svelte.js';
import type { ScaleCapabilities } from '#lib/core/index.js';
import DoseScaleCard from './DoseScaleCard.svelte';
import DoseRoleSheet from './DoseRoleSheet.svelte';

let component: ReturnType<typeof mount> | null = null;

beforeAll(async () => {
	await initTestWasm();
});

afterEach(() => {
	if (component) unmount(component);
	component = null;
	document.body.innerHTML = '';
});

function card(dose: DoseScaleView, manualReconnect = false) {
	const cbs = {
		onAdd: vi.fn(),
		onReconnect: vi.fn(),
		onTare: vi.fn(),
		onFill: vi.fn(),
		onDisconnect: vi.fn()
	};
	const target = document.body.appendChild(document.createElement('div'));
	component = mount(DoseScaleCard, {
		target,
		props: { dose, weightUnit: 'g', manualReconnect, ...cbs }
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
	it('no dose scale: what it is for, and Add a dose scale', () => {
		const c = card(NO_DOSE_SCALE);
		expect(c.text()).toContain("Its steady weight fills Brew's dose");
		c.button('Add a dose scale')!.click();
		expect(c.cbs.onAdd).toHaveBeenCalledOnce();
		expect(c.button('Tare')).toBeNull();
	});

	it('connected: name and short id, live weight, status, Tare', () => {
		const c = card(CONNECTED);
		expect(c.text()).toContain('Skale II · …4F21');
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
		c.button('Disconnect dose scale')!.click();
		expect(c.cbs.onDisconnect).toHaveBeenCalledOnce();
	});

	it("remembered but down: Reconnect only where the browser can't reconnect by itself", () => {
		const down = { ...NO_DOSE_SCALE, remembered: true, state: 'disconnected' as const };
		expect(card(down).button('Reconnect dose scale')).toBeNull();
		component && unmount(component);
		const c = card(down, true);
		expect(c.text()).toContain('Not connected');
		c.button('Reconnect dose scale')!.click();
		expect(c.cbs.onReconnect).toHaveBeenCalledOnce();
	});
});

describe('DoseRoleSheet', () => {
	function sheet(cupWeight: number, doseWeight: number) {
		const cbs = { onConfirm: vi.fn(), onNotNow: vi.fn() };
		const props = $state({
			cupLabel: 'BOOKOO · …D66A',
			cupName: 'BOOKOO',
			cupWeight,
			doseLabel: 'Skale II · …4F21',
			doseName: 'Skale II',
			doseWeight,
			weightUnit: 'g' as const,
			...cbs
		});
		const target = document.body.appendChild(document.createElement('div'));
		component = mount(DoseRoleSheet, { target, props });
		flushSync();
		const primary = () => target.querySelector<HTMLButtonElement>('.drs-primary')!;
		return { target, cbs, props, primary };
	}

	it('asks which one weighs the dose; the new scale by default', () => {
		const s = sheet(0, 0);
		expect(s.target.textContent).toContain('Which one weighs the dose?');
		expect(s.primary().textContent?.trim()).toBe('Skale II weighs the dose');
		s.primary().click();
		expect(s.cbs.onConfirm).toHaveBeenCalledWith(true);
	});

	it('the scale something goes on lights up and is named: the old cup scale means a swap', () => {
		const s = sheet(0, 0);
		s.props.cupWeight = 42.6;
		flushSync();
		expect(s.target.textContent).toContain('Something just went on this one');
		expect(s.target.querySelector('.drs-opt.is-picked')!.textContent).toContain('BOOKOO');
		expect(s.primary().textContent?.trim()).toBe('BOOKOO weighs the dose');
		s.primary().click();
		expect(s.cbs.onConfirm).toHaveBeenCalledWith(false);
	});

	it('Not now, and Escape, decline', () => {
		const s = sheet(0, 0);
		[...s.target.querySelectorAll('button')].find((b) => b.textContent?.trim() === 'Not now')!.click();
		document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
		expect(s.cbs.onNotNow).toHaveBeenCalledTimes(2);
		expect(s.cbs.onConfirm).not.toHaveBeenCalled();
	});
});
