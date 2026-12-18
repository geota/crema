/**
 * Brew under the start policy (#653, #808, #811): one experience on every
 * machine. Coffee and the Steam / Water / Flush chips look and act the same
 * whatever the DE1's GhcInfo says, read or not: greyed only while the DE1 is
 * disconnected, and every tap sends (a group-head machine lights the
 * matching button and waits for the press). The policy reaches the snapshot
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
		grinderSettingsFor: () => null,
		setCupGrind: vi.fn(),
		// Brew's weight tile (#666): one scale, today's tile.
		weightChip: () => 'Scale',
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

	/** What Brew draws and sends, for one policy. */
	async function brewUnder(startPolicy: StartPolicy) {
		const { target, requestMachineState, startShot } = await render({ startPolicy });
		const coffee = target.querySelector<HTMLButtonElement>('button.crema-bigbtn')!;
		const drawn = {
			coffee: coffee.textContent?.trim(),
			chips: chips(target).map((c) => c.getAttribute('aria-label')),
			prompts: target.querySelectorAll('[data-testid="press-prompt"]').length
		};
		coffee.click();
		await vi.waitFor(() => expect(startShot).toHaveBeenCalledOnce());
		for (const c of chips(target)) c.click();
		const sent = requestMachineState.mock.calls.map((c) => c[0]);
		unmount(component!);
		component = null;
		return { drawn, sent };
	}

	it('every policy draws the same Brew, and every tap sends', async () => {
		const policies = [await policyFor(3), await policyFor(0), StartPolicy.Unknown];
		expect(policies).toEqual([StartPolicy.GroupHeadOnly, StartPolicy.AppStart, StartPolicy.Unknown]);
		const seen = [];
		for (const policy of policies) seen.push(await brewUnder(policy));
		expect(seen[0].drawn).toEqual({
			coffee: 'Coffee',
			chips: ['Start Steam', 'Start Hot water', 'Start Flush'],
			prompts: 0
		});
		for (const s of seen) {
			expect(s.drawn).toEqual(seen[0].drawn);
			expect(s.sent).toEqual([MachineState.Steam, MachineState.HotWater, MachineState.HotWaterRinse]);
		}
	});

	it('the buttons are greyed only while the DE1 is disconnected, whatever the policy', async () => {
		for (const startPolicy of [StartPolicy.Unknown, StartPolicy.GroupHeadOnly, StartPolicy.AppStart]) {
			for (const [de1State, greyed] of [['idle', true], ['ready', false]] as const) {
				const { target } = await render({ startPolicy, de1State });
				expect(target.querySelector<HTMLButtonElement>('button.crema-bigbtn')!.disabled).toBe(greyed);
				expect(chips(target).every((c) => c.disabled === greyed)).toBe(true);
				unmount(component!);
				component = null;
			}
		}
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
