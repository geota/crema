/**
 * Brew's Steam, Hot water and Flush chips (X60): a tap does what the chip
 * showed when it was touched, a start does nothing for a second after a run
 * ends, and a Stop always goes at once. The snapshot stamps when a run ends.
 */
import '#lib/testing/dom-stubs.js';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, tick, unmount } from 'svelte';
import { MachineState, SubState } from '#lib/core/crema-core.js';
import { getProfileStore } from '#lib/profiles/index.js';
import { applyEvent, getCremaUiState } from '#lib/state/ui-state.svelte.js';
import type { CremaApp, UiSnapshot } from '#lib/state/index.js';
import WithAppContext from '#lib/testing/WithAppContext.svelte';
import BrewDashboard from './BrewDashboard.svelte';

const machine = (state: MachineState) =>
	({ type: 'MachineStateChanged', content: { state, substate: SubState.Ready } }) as const;

describe('the snapshot stamps when a run ends (X60)', () => {
	it('on leaving a shot, steam, hot water or a flush, and on nothing else', () => {
		const base = { ...getCremaUiState().current, runEndedAt: null } as UiSnapshot;
		for (const run of [MachineState.Espresso, MachineState.Steam, MachineState.HotWater, MachineState.HotWaterRinse]) {
			const during = applyEvent(applyEvent(base, machine(MachineState.Idle)), machine(run));
			expect(during.runEndedAt).toBeNull();
			for (const after of [MachineState.Idle, MachineState.Sleep]) {
				expect(applyEvent(during, machine(after)).runEndedAt, `${run} → ${after}`).not.toBeNull();
			}
		}
		const resting = applyEvent(base, machine(MachineState.Sleep));
		expect(applyEvent(resting, machine(MachineState.Idle)).runEndedAt).toBeNull();
		const stamped = { ...applyEvent(base, machine(MachineState.Idle)), runEndedAt: 42 };
		expect(applyEvent(stamped, machine(MachineState.Idle)).runEndedAt).toBe(42);
	});
});

describe("Brew's mode chips (X60)", () => {
	let component: ReturnType<typeof mount> | null = null;
	const state = getCremaUiState();

	beforeEach(async () => {
		const profiles = getProfileStore();
		await profiles.ensureLoaded();
		profiles.setActive(profiles.all[0].id);
	});

	afterEach(() => {
		if (component) unmount(component);
		component = null;
		document.body.innerHTML = '';
	});

	async function render(patch: Partial<UiSnapshot>) {
		state.patch({
			de1State: 'ready',
			machineStateName: MachineState.Idle,
			machineSubstate: SubState.Ready,
			shotInProgress: false,
			runEndedAt: null,
			...patch
		});
		const requestMachineState = vi.fn();
		const app = {
			setCupValue: vi.fn(async () => {}),
			refreshCup: vi.fn(async () => {}),
			grinderSettingsFor: () => null,
			setCupGrind: vi.fn(),
			weightChip: () => 'Scale',
			state,
			requestMachineState,
			setBrewParamsSnapshot: vi.fn(),
			steamSteamingElapsedMs: () => 0,
			startShot: vi.fn(),
			stopShot: vi.fn()
		} as unknown as CremaApp;
		const target = document.body.appendChild(document.createElement('div'));
		component = mount(WithAppContext, {
			target,
			props: { app, component: BrewDashboard, props: { get ui() { return state.current; } } }
		});
		flushSync();
		await tick();
		const chip = (label: string) => {
			flushSync();
			return target.querySelector<HTMLButtonElement>(`.mc-chip[aria-label$="${label}"]`)!;
		};
		const sent = () => requestMachineState.mock.calls.map((c) => c[0]);
		return { chip, sent };
	}

	const down = (b: HTMLElement) => b.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, buttons: 1 }));
	/** A release on the chip: the browser's pointerup, then its click. */
	const up = (b: HTMLElement) => {
		b.dispatchEvent(new PointerEvent('pointerup', { bubbles: true }));
		b.dispatchEvent(new MouseEvent('click', { bubbles: true, detail: 1 }));
	};
	/** A click with no press of its own: a keyboard's (`detail` 0), or a pointer click whose press was cleared. */
	const keyClick = (b: HTMLElement) => b.dispatchEvent(new MouseEvent('click', { bubbles: true, detail: 0 }));
	const bareClick = (b: HTMLElement) => b.dispatchEvent(new MouseEvent('click', { bubbles: true, detail: 1 }));

	it('a press begun on Stop stops, though the steam ended under the finger', async () => {
		const { chip, sent } = await render({ machineStateName: MachineState.Steam });
		const steam = chip('Steam');
		expect(steam.getAttribute('aria-label')).toBe('Cancel Steam');
		down(steam);
		state.applyEvent(machine(MachineState.Idle));
		expect(chip('Steam').getAttribute('aria-label')).toBe('Start Steam');
		up(chip('Steam'));
		expect(sent()).toEqual([MachineState.Idle]);
	});

	it('a press begun on a start starts, though a run began under the finger', async () => {
		const { chip, sent } = await render({});
		down(chip('Flush'));
		state.applyEvent(machine(MachineState.HotWaterRinse));
		up(chip('Flush'));
		expect(sent()).toEqual([MachineState.HotWaterRinse]);
	});

	it('a start does nothing for a second after a run ends, and a Stop always goes', async () => {
		const { chip, sent } = await render({ runEndedAt: performance.now() - 200 });
		for (const label of ['Steam', 'Hot water', 'Flush']) {
			down(chip(label));
			up(chip(label));
		}
		chip('Steam').click();
		expect(sent()).toEqual([]);
		// A flush begun at the group head straight after: its Stop goes.
		state.patch({ machineStateName: MachineState.HotWaterRinse });
		down(chip('Flush'));
		up(chip('Flush'));
		expect(sent()).toEqual([MachineState.Idle]);
		// A second on, a start goes.
		state.patch({ machineStateName: MachineState.Idle, runEndedAt: performance.now() - 1_000 });
		down(chip('Hot water'));
		up(chip('Hot water'));
		expect(sent()).toEqual([MachineState.Idle, MachineState.HotWater]);
	});

	it('a start does nothing for a second after a tap on an open dialog, and a Stop goes at once', async () => {
		const { chip, sent } = await render({});
		const dialog = document.body.appendChild(document.createElement('div'));
		dialog.setAttribute('aria-modal', 'true');
		down(dialog);
		up(dialog);
		dialog.remove();
		for (const label of ['Steam', 'Hot water', 'Flush']) {
			down(chip(label));
			up(chip(label));
		}
		expect(sent()).toEqual([]);
		state.patch({ machineStateName: MachineState.HotWater });
		down(chip('Hot water'));
		up(chip('Hot water'));
		expect(sent()).toEqual([MachineState.Idle]);
	});

	it('a press begun on Stop, dragged off and back before the release, stops (#1271 review)', async () => {
		const { chip, sent } = await render({ machineStateName: MachineState.Steam });
		const steam = chip('Steam');
		down(steam);
		steam.dispatchEvent(new PointerEvent('pointerleave', { buttons: 1 }));
		state.applyEvent(machine(MachineState.Idle));
		// The steam ended more than a second ago: a start would go.
		state.patch({ runEndedAt: performance.now() - 2_000 });
		chip('Steam').dispatchEvent(new PointerEvent('pointerenter', { buttons: 1 }));
		up(chip('Steam'));
		expect(sent()).toEqual([MachineState.Idle]);
	});

	for (const [how, end] of [
		['released off the chip', (b: HTMLElement) => document.body.dispatchEvent(new PointerEvent('pointerup', { bubbles: true }))],
		['cancelled', (b: HTMLElement) => b.dispatchEvent(new PointerEvent('pointercancel', { bubbles: true }))],
		['left by the focus', (b: HTMLElement) => b.dispatchEvent(new FocusEvent('blur'))]
	] as const) {
		it(`a press ${how} leaves nothing: a later click acts on what the chip shows (#1271 review)`, async () => {
			const { chip, sent } = await render({});
			down(chip('Steam'));
			end(chip('Steam'));
			// Steam started at the group head; the chip shows Stop.
			state.applyEvent(machine(MachineState.Steam));
			bareClick(chip('Steam'));
			keyClick(chip('Steam'));
			expect(sent()).toEqual([MachineState.Idle, MachineState.Idle]);
		});
	}

	it('a finished press leaves nothing for the next click', async () => {
		const { chip, sent } = await render({ runEndedAt: performance.now() - 200 });
		// A press on Start inside the second's hold: it ends, and does nothing.
		down(chip('Steam'));
		up(chip('Steam'));
		state.applyEvent(machine(MachineState.Steam));
		bareClick(chip('Steam'));
		expect(sent()).toEqual([MachineState.Idle]);
	});
});
