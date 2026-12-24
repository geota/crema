/**
 * A Wake may only ever wake (#1301). Every Wake control asks the core's
 * one-way wake, which is checked again as it leaves the GATT queue, against
 * the state the link reported last (which can be ahead of the core's). A real
 * wasm core in a real `CremaApp`, the DE1's GATT write and its latest-state
 * read replaced.
 */

import '#lib/testing/dom-stubs.js';
import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import PowerButton from '#lib/components/PowerButton.svelte';
import { MachineState, type CoreOutput } from '#lib/core/crema-core.js';
import { getScaleButtonFeedback } from '#lib/scale/button-feedback.svelte.js';
import { useCoreFakeTimers, useRealCoreTimers } from '#lib/testing/core-clock.js';
import { ghcInfoReply } from '#lib/testing/mmr-replies.js';

const SLEEP = 0;
const IDLE = 2;
const ESPRESSO = 4;

function modelReply(): Uint8Array {
	const packet = new Uint8Array(20);
	packet.set([0x80, 0x00, 0x0c], 1);
	new DataView(packet.buffer).setUint32(4, 1, true);
	return packet;
}

beforeEach(() => {
	localStorage.clear();
	useCoreFakeTimers();
});

afterEach(() => {
	useRealCoreTimers();
	vi.restoreAllMocks();
	document.body.innerHTML = '';
});

async function setup() {
	const { loadCore } = await import('#lib/core/index.js');
	const { CremaApp } = await import('#lib/state/app.svelte.js');
	const { De1Manager } = await import('#lib/ble/index.js');
	const requests: number[] = [];
	const held: (() => void)[] = [];
	let hold = false;
	let latest: number | null = SLEEP;
	vi.spyOn(De1Manager.prototype, 'latestMachineStateByte').mockImplementation(() => latest);
	vi.spyOn(De1Manager.prototype, 'writeCharacteristic').mockImplementation(
		async (target: string, data: Uint8Array, guard?: () => boolean) => {
			if (target === 'De1RequestedState' && hold) await new Promise<void>((resolve) => held.push(resolve));
			if (guard && !guard()) return false;
			if (target === 'De1RequestedState') requests.push(data[0]);
			return true;
		}
	);
	// The urgent lane: a Stop, recorded as the Idle byte it writes.
	const stops = vi.spyOn(De1Manager.prototype, 'writeStop').mockImplementation(async () => true as never);
	const core = await loadCore();
	core.reset();
	await core.setDesiredProfile(null, 0);
	const app = new CremaApp(core, null);
	const internals = app as unknown as {
		de1: { callbacks: { onState(s: string): void } };
		applyCoreOutput(o: CoreOutput): void;
	};
	internals.applyCoreOutput(await core.onNotification('De1MmrRead', modelReply(), performance.now()));
	internals.applyCoreOutput(await core.onNotification('De1MmrRead', ghcInfoReply(0), performance.now()));
	internals.de1.callbacks.onState('ready');
	const state = async (s: number) => {
		latest = s;
		internals.applyCoreOutput(await core.onNotification('De1State', new Uint8Array([s, 0]), performance.now()));
	};
	await state(SLEEP);
	await vi.advanceTimersByTimeAsync(1_000);
	requests.length = 0;
	return {
		app,
		core,
		requests,
		stops,
		state,
		/** The link reports `s`; the core hasn't read it yet. */
		ahead: (s: number | null) => (latest = s),
		tick: async () => {
			internals.applyCoreOutput(await core.onTick(performance.now()));
			await vi.advanceTimersByTimeAsync(10);
		},
		hold: () => (hold = true),
		release: async () => {
			await vi.waitFor(() => expect(held.length).toBeGreaterThan(0));
			hold = false;
			for (const go of held.splice(0)) go();
			await vi.advanceTimersByTimeAsync(10);
		}
	};
}

describe('a wake on the web', () => {
	it('wakes a sleeping DE1, once', async () => {
		const t = await setup();
		await t.app.wakeMachine();
		await t.app.wakeMachine();
		await vi.advanceTimersByTimeAsync(3_000);
		expect(t.requests).toEqual([IDLE]);
	});

	it('is dropped at the queue head once the link reports a shot', async () => {
		const t = await setup();
		t.hold();
		await t.app.wakeMachine();
		t.ahead(ESPRESSO);
		await t.release();
		await t.state(ESPRESSO);
		await vi.advanceTimersByTimeAsync(3_000);
		expect(t.requests).toEqual([]);
	});

	it('goes out once the link knows the state, when it did not yet', async () => {
		const t = await setup();
		t.ahead(null);
		await t.app.wakeMachine();
		await vi.advanceTimersByTimeAsync(10);
		expect(t.requests).toEqual([]);
		t.ahead(SLEEP);
		await t.tick();
		expect(t.requests).toEqual([IDLE]);
	});

	it('is written once for two taps behind a blocked queue', async () => {
		const t = await setup();
		t.hold();
		await t.app.wakeMachine();
		await t.app.wakeMachine();
		await t.release();
		expect(t.requests).toEqual([IDLE]);
	});

	it('that runs out says so', async () => {
		const { toast } = await import('#lib/components/shared/toast.svelte.js');
		const info = vi.spyOn(toast, 'info');
		const t = await setup();
		await t.app.wakeMachine();
		await vi.advanceTimersByTimeAsync(59_000);
		await t.tick();
		expect(info).not.toHaveBeenCalledWith('The DE1 didn’t wake. Try again.', expect.anything());
		await vi.advanceTimersByTimeAsync(2_000);
		await t.tick();
		expect(info).toHaveBeenCalledWith('The DE1 didn’t wake. Try again.', 6000);
	});

	it('sends nothing to a running DE1', async () => {
		const t = await setup();
		await t.state(IDLE);
		await t.state(ESPRESSO);
		await t.app.wakeMachine();
		await vi.advanceTimersByTimeAsync(3_000);
		expect(t.requests).toEqual([]);
		// The Stop beside it still goes.
		expect(t.stops).not.toHaveBeenCalled();
		await t.app.requestMachineState(MachineState.Idle);
		await vi.advanceTimersByTimeAsync(10);
		expect(t.stops).toHaveBeenCalledTimes(1);
	});

	it('is dropped by a Sleep asked while it waited', async () => {
		const t = await setup();
		t.hold();
		await t.app.wakeMachine();
		await t.app.requestMachineState(MachineState.Sleep);
		await t.release();
		await vi.advanceTimersByTimeAsync(3_000);
		expect(t.requests).not.toContain(IDLE);
	});
});

describe('every Wake control asks it', () => {
	it('the power button', async () => {
		const wakeMachine = vi.fn(async () => {});
		const requestMachineState = vi.fn();
		const app = {
			state: { current: { de1State: 'ready', machineStateName: MachineState.Sleep } },
			wakeMachine,
			requestMachineState
		};
		const target = document.body.appendChild(document.createElement('div'));
		const cmp = mount(PowerButton, { target, props: { app: app as never } });
		flushSync();
		target.querySelector('button')!.click();
		expect(wakeMachine).toHaveBeenCalledTimes(1);
		expect(requestMachineState).not.toHaveBeenCalled();
		unmount(cmp);
	});

	it("the scale button's pill", async () => {
		const t = await setup();
		const wake = vi.spyOn(t.app, 'wakeMachine');
		const action = vi.spyOn(getScaleButtonFeedback(), 'action').mockImplementation(() => {});
		(t.app as unknown as { applyCoreOutput(o: CoreOutput): void }).applyCoreOutput({
			events: [
				{
					type: 'ScaleButtonAction',
					content: { role: 'Cup', button: 2, long: false, action: 'StartStopShot', outcome: { type: 'Done' }, message: '' }
				}
			],
			commands: []
		} as never);
		expect(action).toHaveBeenCalledTimes(1);
		action.mock.calls[0][1].onWake?.();
		expect(wake).toHaveBeenCalledTimes(1);
	});

	// The Coffee button is `BrewDashboard.coffee-tap.vitest.ts`; this keeps the
	// menu, the screensaver and any later control off Stop's Idle.
	it('and only a Stop requests Idle', () => {
		const src = join(process.cwd(), 'src');
		const asks = readdirSync(src, { recursive: true, encoding: 'utf8' })
			.filter((f) => /\.(svelte|ts)$/.test(f) && !/\.vitest\.ts$/.test(f))
			.flatMap((f) =>
				[...readFileSync(join(src, f), 'utf8').matchAll(/requestMachineState\([^)]*MachineState\.Idle/g)].map(() => f)
			)
			.sort();
		expect(asks, 'a Wake is wakeMachine(); a new Stop goes in this list').toEqual([
			'lib/components/brew/BrewDashboard.svelte',
			'lib/components/steam/CalibrateSteamSheet.svelte',
			'lib/state/app.svelte.ts'
		]);
	});
});
