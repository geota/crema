/**
 * The start policy on Brew (#653, #808, #811): every tap sends, as de1app's
 * do. On a DE1 that starts flows only from its group head the buttons read
 * Ready, and the button whose group-head light a tap lit draws the core's
 * "Press … on the group head" prompt; a tap on it cancels. Before the
 * GhcInfo read Brew is as on any machine. The policy reaches the snapshot
 * from the core's own read, end to end.
 */
import '#lib/testing/dom-stubs.js';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, tick, unmount } from 'svelte';
import { MachineState, StartPolicy, SubState } from '#lib/core/crema-core.js';
import { getProfileStore } from '#lib/profiles/index.js';
import { applyEvent, getCremaUiState } from '#lib/state/ui-state.svelte.js';
import type { CremaApp, UiSnapshot } from '#lib/state/index.js';
import WithAppContext from '#lib/testing/WithAppContext.svelte';
import { ghcInfoReply } from '#lib/testing/mmr-replies.js';
import BrewDashboard from './BrewDashboard.svelte';

describe('Brew under the start policy (#653, #808, #811)', () => {
	let component: ReturnType<typeof mount> | null = null;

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

	/** The policy the real core reports after reading `ghcInfo`. */
	async function policyFor(ghcInfo: number): Promise<StartPolicy> {
		const { loadCore } = await import('#lib/core/index.js');
		const core = await loadCore();
		await core.reset();
		const out = await core.onNotification('De1MmrRead', ghcInfoReply(ghcInfo), 0);
		let snapshot = getCremaUiState().current;
		for (const event of out.events) snapshot = applyEvent(snapshot, event);
		return snapshot.startPolicy;
	}

	async function render(patch: Partial<UiSnapshot>) {
		const ui = {
			...getCremaUiState().current,
			de1State: 'ready',
			machineStateName: MachineState.Idle,
			machineSubstate: SubState.Ready,
			...patch
		} as UiSnapshot;
		const requestMachineState = vi.fn();
		const startShot = vi.fn();
		const stopShot = vi.fn();
		const app = {
			setCupValue: vi.fn(async () => {}),
		refreshCup: vi.fn(async () => {}),
			state: getCremaUiState(),
			requestMachineState,
			setBrewParamsSnapshot: vi.fn(),
			steamSteamingElapsedMs: () => 0,
			startShot,
			stopShot
		} as unknown as CremaApp;
		const target = document.body.appendChild(document.createElement('div'));
		component = mount(WithAppContext, {
			target,
			props: { app, component: BrewDashboard, props: { ui } }
		});
		flushSync();
		await tick();
		return { target, requestMachineState, startShot, stopShot };
	}

	const chips = (root: Element) => [...root.querySelectorAll<HTMLButtonElement>('.mc-chip')];

	it('the core reports GhcInfo 3 as GroupHeadOnly and 0 as AppStart; unread is Unknown', async () => {
		expect(getCremaUiState().current.startPolicy).toBe(StartPolicy.Unknown);
		expect(await policyFor(3)).toBe(StartPolicy.GroupHeadOnly);
		expect(await policyFor(0)).toBe(StartPolicy.AppStart);
	});

	it('GhcInfo 3: the buttons read Ready and every tap sends', async () => {
		const startPolicy = await policyFor(3);
		const { target, requestMachineState, startShot } = await render({ startPolicy });
		expect(target.querySelector('[data-testid="press-prompt"]')).toBeNull();
		const coffee = target.querySelector<HTMLButtonElement>('button.crema-bigbtn')!;
		expect(coffee.textContent).toContain('Ready');
		expect(coffee.disabled).toBe(false);
		coffee.click();
		await vi.waitFor(() => expect(startShot).toHaveBeenCalledOnce());
		expect(chips(target).map((c) => c.getAttribute('aria-label'))).toEqual([
			'Ready Steam',
			'Ready Hot water',
			'Ready Flush'
		]);
		for (const c of chips(target)) c.click();
		expect(requestMachineState.mock.calls.map((c) => c[0])).toEqual([
			MachineState.Steam,
			MachineState.HotWater,
			MachineState.HotWaterRinse
		]);
	});

	it('GhcInfo 3: a lit button shows the prompt, and a tap on it cancels', async () => {
		const { target, requestMachineState, stopShot } = await render({
			startPolicy: StartPolicy.GroupHeadOnly,
			groupHeadArmed: MachineState.Espresso,
			shotStarting: true
		});
		const prompt = target.querySelector<HTMLButtonElement>('[data-testid="press-prompt"]')!;
		expect(prompt.textContent).toContain('Press Espresso on the group head');
		expect(prompt.querySelector('strong')?.textContent).toBe('Espresso');
		expect(prompt.classList.contains('is-live')).toBe(true);
		prompt.click();
		await vi.waitFor(() => expect(stopShot).toHaveBeenCalledOnce());
		unmount(component!);
		component = null;

		const steam = await render({ startPolicy: StartPolicy.GroupHeadOnly, groupHeadArmed: MachineState.Steam });
		const [chip, water] = chips(steam.target);
		expect(chip.getAttribute('aria-label')).toBe('Press Steam on the group head. Tap to cancel.');
		expect(chip.classList.contains('is-prompt')).toBe(true);
		expect(water.classList.contains('is-prompt')).toBe(false);
		chip.click();
		expect(steam.requestMachineState).toHaveBeenCalledWith(MachineState.Idle);
	});

	it('GhcInfo unread: Brew is as on any machine, and the buttons send (#811)', async () => {
		const { target, requestMachineState, startShot } = await render({ startPolicy: StartPolicy.Unknown });
		expect(target.querySelector('[data-testid="press-prompt"]')).toBeNull();
		expect(target.textContent).not.toContain('Checking the machine');
		const coffee = target.querySelector<HTMLButtonElement>('button.crema-bigbtn')!;
		expect(coffee.textContent).toContain('Coffee');
		coffee.click();
		await vi.waitFor(() => expect(startShot).toHaveBeenCalledOnce());
		for (const c of chips(target)) c.click();
		expect(requestMachineState).toHaveBeenCalledTimes(3);
	});

	it('the buttons are greyed only while the DE1 is disconnected', async () => {
		for (const startPolicy of [StartPolicy.Unknown, StartPolicy.GroupHeadOnly, StartPolicy.AppStart]) {
			const { target } = await render({ startPolicy, de1State: 'idle' });
			expect(target.querySelector<HTMLButtonElement>('button.crema-bigbtn')!.disabled).toBe(true);
			expect(chips(target).every((c) => c.disabled)).toBe(true);
			unmount(component!);
			component = null;
		}
	});

	it('GhcInfo 0: Coffee starts and the chips send', async () => {
		const startPolicy = await policyFor(0);
		const { target, requestMachineState, startShot } = await render({ startPolicy });
		expect(target.querySelector('[data-testid="press-prompt"]')).toBeNull();
		target.querySelector<HTMLButtonElement>('button.crema-bigbtn')!.click();
		await vi.waitFor(() => expect(startShot).toHaveBeenCalledOnce());
		for (const c of chips(target)) c.click();
		expect(requestMachineState.mock.calls.map((c) => c[0])).toEqual([
			MachineState.Steam,
			MachineState.HotWater,
			MachineState.HotWaterRinse
		]);
	});

	it('the prompt is static and says why while the machine heats or sleeps', async () => {
		const heating = await render({
			startPolicy: StartPolicy.GroupHeadOnly,
			groupHeadArmed: MachineState.Espresso,
			shotStarting: true,
			machineSubstate: SubState.Heating
		});
		const prompt = heating.target.querySelector<HTMLElement>('[data-testid="press-prompt"]')!;
		expect(prompt.classList.contains('is-live')).toBe(false);
		expect(prompt.textContent).toContain('Heating');
		unmount(component!);
		component = null;

		const asleep = await render({
			startPolicy: StartPolicy.GroupHeadOnly,
			groupHeadArmed: MachineState.Espresso,
			shotStarting: true,
			machineStateName: MachineState.Sleep
		});
		const sleeping = asleep.target.querySelector<HTMLElement>('[data-testid="press-prompt"]')!;
		expect(sleeping.classList.contains('is-live')).toBe(false);
		expect(sleeping.textContent).toContain('Asleep');
		expect(chips(asleep.target).every((c) => !c.classList.contains('is-live'))).toBe(true);
	});

	it('a group-head shot still stops, and a group-head steam still cancels', async () => {
		const shot = await render({
			startPolicy: StartPolicy.GroupHeadOnly,
			machineStateName: MachineState.Espresso,
			shotInProgress: true
		});
		const stop = shot.target.querySelector<HTMLButtonElement>('button.crema-bigbtn')!;
		expect(stop.textContent).toContain('Stop');
		stop.click();
		await vi.waitFor(() => expect(shot.stopShot).toHaveBeenCalledOnce());
		unmount(component!);
		component = null;

		const steam = await render({
			startPolicy: StartPolicy.GroupHeadOnly,
			machineStateName: MachineState.Steam
		});
		const chip = steam.target.querySelector<HTMLButtonElement>('.mc-chip[aria-label="Cancel Steam"]')!;
		chip.click();
		expect(steam.requestMachineState).toHaveBeenCalledWith(MachineState.Idle);
	});
});
