/**
 * Brew's Coffee button (#1299): Wake while the DE1 sleeps, and a tap then
 * only wakes it; otherwise it starts or stops a shot. It does what it showed
 * when it was touched.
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

describe("Brew's Coffee button (#1299)", () => {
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
		const wakeMachine = vi.fn(async () => {});
		const startShot = vi.fn();
		const stopShot = vi.fn();
		const app = {
			setCupValue: vi.fn(async () => {}),
			refreshCup: vi.fn(async () => {}),
			grinderSettingsFor: () => null,
			setCupGrind: vi.fn(),
			weightChip: () => 'Scale',
			state,
			requestMachineState,
			wakeMachine,
			setBrewParamsSnapshot: vi.fn(),
			steamSteamingElapsedMs: () => 0,
			startShot,
			stopShot
		} as unknown as CremaApp;
		const target = document.body.appendChild(document.createElement('div'));
		component = mount(WithAppContext, {
			target,
			props: { app, component: BrewDashboard, props: { get ui() { return state.current; } } }
		});
		flushSync();
		await tick();
		const button = () => {
			flushSync();
			return [...target.querySelectorAll<HTMLButtonElement>('.crema-bigbtn')].find((b) => /Coffee|Wak|Stop/.test(b.textContent ?? ''))!;
		};
		const sent = () => requestMachineState.mock.calls.map((c) => c[0]);
		return { button, sent, wakeMachine, startShot, stopShot };
	}

	const down = (b: HTMLElement) => b.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, buttons: 1 }));
	/** A release on the chip: the browser's pointerup, then its click. */
	const up = (b: HTMLElement) => {
		b.dispatchEvent(new PointerEvent('pointerup', { bubbles: true }));
		b.dispatchEvent(new MouseEvent('click', { bubbles: true, detail: 1 }));
	};

	it('shows Wake while the DE1 sleeps, and one tap only wakes it', async () => {
		const { button, sent, wakeMachine, startShot } = await render({ machineStateName: MachineState.Sleep });
		expect(button().textContent?.trim()).toBe('Wake');
		down(button());
		up(button());
		expect(wakeMachine).toHaveBeenCalledTimes(1);
		expect(sent()).toEqual([]);
		expect(startShot).not.toHaveBeenCalled();
	});

	it('shows Waking… while a tapped Wake is under way, and still takes a tap', async () => {
		const { button, wakeMachine } = await render({ machineStateName: MachineState.Sleep });
		state.applyEvent({ type: 'WakePending', content: { pending: true } });
		expect(button().textContent?.trim()).toBe('Waking…');
		down(button());
		up(button());
		expect(wakeMachine).toHaveBeenCalledTimes(1);
		state.applyEvent({ type: 'WakePending', content: { pending: false } });
		expect(button().textContent?.trim()).toBe('Wake');
	});

	it('does nothing for a Wake touched as the DE1 woke', async () => {
		const { button, sent, wakeMachine, startShot } = await render({ machineStateName: MachineState.Sleep });
		down(button());
		state.applyEvent(machine(MachineState.Idle));
		expect(button().textContent?.trim()).toBe('Coffee');
		up(button());
		expect(sent()).toEqual([]);
		expect(wakeMachine).not.toHaveBeenCalled();
		expect(startShot).not.toHaveBeenCalled();
	});

	it('starts a shot when awake, and stops one', async () => {
		const { button, sent, startShot, stopShot } = await render({});
		expect(button().textContent?.trim()).toBe('Coffee');
		down(button());
		up(button());
		await vi.waitFor(() => expect(startShot).toHaveBeenCalledTimes(1));
		state.patch({ shotStarting: true });
		expect(button().textContent?.trim()).toBe('Stop');
		down(button());
		up(button());
		await vi.waitFor(() => expect(stopShot).toHaveBeenCalledTimes(1));
		expect(sent()).toEqual([]);
		state.patch({ shotStarting: false });
	});
});
