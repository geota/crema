/**
 * The Brew steam clock counts only flowing steam (#655): it reads the core's
 * `steamSteamingElapsedMs` on its tick, so it holds at 0 while the DE1 heats
 * in the Steam state and runs once the substate is Steaming, then holds again
 * through the puff. A dashboard that times the whole Steam state fails here.
 * Flush keeps the wall clock.
 */

import '#lib/testing/dom-stubs.js';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, tick, unmount } from 'svelte';
import { MachineState } from '#lib/core/crema-core.js';
import { loadCore, type CremaCore } from '#lib/core/index.js';
import { getProfileStore } from '#lib/profiles/index.js';
import { getCremaUiState } from '#lib/state/ui-state.svelte.js';
import type { CremaApp, UiSnapshot } from '#lib/state/index.js';
import WithAppContext from '#lib/testing/WithAppContext.svelte';
import BrewDashboard from './BrewDashboard.svelte';

/** DE1 state and substate bytes. */
const STEAM = 5;
const FLUSH = 15;
const HEATING = 1;
const STEAMING = 7;
const PUFFING = 20;

describe('the Brew steam clock', () => {
	let component: ReturnType<typeof mount> | null = null;
	let core: CremaCore;

	beforeEach(async () => {
		vi.useFakeTimers({
			toFake: ['setTimeout', 'clearTimeout', 'setInterval', 'clearInterval', 'performance']
		});
		core = await loadCore();
		await core.reset();
		const profiles = getProfileStore();
		await profiles.ensureLoaded();
		profiles.setActive(profiles.all[0].id);
	});

	afterEach(() => {
		if (component) unmount(component);
		component = null;
		document.body.innerHTML = '';
		vi.useRealTimers();
	});

	/** Feed the DE1 state notification at the current (fake) time. */
	async function state(machine: number, sub: number): Promise<void> {
		await core.onNotification('De1State', new Uint8Array([machine, sub]), performance.now());
	}

	async function render(machineStateName: MachineState): Promise<HTMLElement> {
		const ui = { ...getCremaUiState().current, de1State: 'ready', machineStateName } as UiSnapshot;
		const app = {
			setCupValue: vi.fn(async () => {}),
		refreshCup: vi.fn(async () => {}),
		grinderSettingsFor: () => null,
		setCupGrind: vi.fn(),
		// Brew's weight tile (#666): one scale, today's tile.
		weightChip: () => 'Scale',
			setBrewParamsSnapshot: vi.fn(),
			state: getCremaUiState(),
			steamSteamingElapsedMs: (nowMs: number) => core.steamSteamingElapsedMs(nowMs)
		} as unknown as CremaApp;
		const target = document.body.appendChild(document.createElement('div'));
		component = mount(WithAppContext, {
			target,
			props: { app, component: BrewDashboard, props: { ui } }
		});
		flushSync();
		await tick();
		return target;
	}

	/** The running chip's `elapsed / total s` line. */
	function chipSub(root: HTMLElement, label: string): string {
		const chip = root.querySelector(`.mc-chip[aria-label="Cancel ${label}"]`);
		if (!chip) throw new Error(`no running ${label} chip`);
		return chip.querySelector('.mc-chip-sub')?.textContent?.trim() ?? '';
	}

	/** The big clock's caption and time. */
	function bigClock(root: HTMLElement): string {
		return root.querySelector('.crema-timer')?.textContent?.replace(/\s+/g, '') ?? '';
	}

	async function advance(ms: number): Promise<void> {
		vi.advanceTimersByTime(ms);
		flushSync();
		await tick();
	}

	it('holds at 0 while heating, runs while steaming, and holds through the puff', async () => {
		await state(STEAM, HEATING);
		const root = await render(MachineState.Steam);
		await advance(3_000);
		expect(chipSub(root, 'Steam'), 'heating is not steaming').toMatch(/^0\.0 \//);

		await state(STEAM, STEAMING);
		await advance(2_000);
		expect(chipSub(root, 'Steam'), 'steaming counts').toMatch(/^2\.0 \//);
		expect(bigClock(root)).toBe('Steaming00:02.0');

		await state(STEAM, PUFFING);
		await advance(4_000);
		expect(chipSub(root, 'Steam'), 'the puff holds the count').toMatch(/^2\.0 \//);
		expect(bigClock(root)).toBe('Steaming00:02.0');
	});

	it('flush keeps the wall clock', async () => {
		await state(FLUSH, HEATING);
		const root = await render(MachineState.HotWaterRinse);
		await advance(2_000);
		expect(chipSub(root, 'Flush')).toMatch(/^2\.0 \//);
		expect(bigClock(root)).toBe('Ready00:00.0');
	});
});
