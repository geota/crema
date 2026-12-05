/**
 * F16a on web: the core holds a state request through the firmware's
 * profile-download guard and asks for the tick that releases it (`WakeAt`);
 * the app's one wake timer delivers that tick, and keeps it when the link goes
 * or the tab is hidden (#706). A real wasm core in a real `CremaApp`, the
 * DE1's GATT write replaced.
 */

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { CoreOutput } from '#lib/core/crema-core.js';
import { getToasts, toast } from '#lib/components/shared/toast.svelte.js';
import { ghcInfoReply } from '#lib/testing/mmr-replies.js';

const IDLE = 2;
/** The RequestedState byte for Steam / Idle (`de1_protocol::requested_state`). */
const STEAM = 5;
const STOP = 2;
const ESPRESSO = 4;
/** The De1State byte for Steam. */
const STEAM_STATE = 5;

function modelReply(): Uint8Array {
	const packet = new Uint8Array(20);
	packet.set([0x80, 0x00, 0x0c], 1);
	new DataView(packet.buffer).setUint32(4, 1, true);
	return packet;
}

beforeEach(() => {
	localStorage.clear();
	vi.useFakeTimers({
		toFake: ['setTimeout', 'clearTimeout', 'setInterval', 'clearInterval', 'performance']
	});
});

afterEach(() => {
	vi.useRealTimers();
	vi.restoreAllMocks();
});

async function setup() {
	const { loadCore } = await import('#lib/core/index.js');
	const { CremaApp } = await import('#lib/state/app.svelte.js');
	const { De1Manager } = await import('#lib/ble/index.js');
	const { getProfileStore, brewTempRange } = await import('#lib/profiles/index.js');
	const requests: number[] = [];
	vi.spyOn(De1Manager.prototype, 'writeCharacteristic').mockImplementation(
		async (target: string, data: Uint8Array, guard?: () => boolean, settled?: (ok: boolean) => void) => {
			if (guard && !guard()) return false;
			if (target === 'De1RequestedState') requests.push(data[0]);
			settled?.(true);
			return true;
		}
	);
	const core = await loadCore();
	core.reset();
	await core.setDesiredProfile(null, 0);
	// A reset keeps this cup (#662): start each test with none.
	await core.loadCupJson(null, 0);
	const app = new CremaApp(core, null);
	const internals = app as unknown as {
		de1: { callbacks: { onState(s: string): void } };
		applyCoreOutput(o: CoreOutput): void;
		wake: { pending: boolean };
	};
	internals.applyCoreOutput(await core.onNotification('De1MmrRead', modelReply(), performance.now()));
	internals.applyCoreOutput(await core.onNotification('De1MmrRead', ghcInfoReply(0), performance.now()));
	internals.de1.callbacks.onState('ready');
	internals.applyCoreOutput(
		await core.onNotification('De1State', new Uint8Array([IDLE, 0]), performance.now())
	);
	const profiles = getProfileStore();
	await profiles.ensureLoaded();
	const profile = profiles.all.find((p) => p.segments.length <= 20 && brewTempRange(p).max > 0)!;
	return { app, core, internals, requests, profile };
}

describe('state requests wait out the profile-download guard (F16a, web)', () => {
	it('a request right after an upload goes out 500 ms later, on the wake tick', async () => {
		const { app, requests, profile, internals } = await setup();
		await app.setDesiredProfile(profile);
		// The core's 0.5 s settle, then the upload's acks land.
		await vi.advanceTimersByTimeAsync(500);
		requests.length = 0;
		await app.requestMachineState('Steam' as never);
		expect(requests, 'held inside the guard').toEqual([]);
		expect(internals.wake.pending).toBe(true);
		await vi.advanceTimersByTimeAsync(499);
		expect(requests).toEqual([]);
		await vi.advanceTimersByTimeAsync(1);
		expect(requests).toEqual([STEAM]);
	});

	it('Stop is never held', async () => {
		const { app, requests, profile } = await setup();
		await app.setDesiredProfile(profile);
		await vi.advanceTimersByTimeAsync(500); // the core's settle, then the upload
		requests.length = 0;
		await app.requestMachineState('Idle' as never);
		expect(requests).toEqual([STOP]);
	});

	it('the wake tick outlasts the link going and a hidden tab (#706)', async () => {
		const { core, internals } = await setup();
		const ticks = vi.spyOn(core, 'onTick');
		// A deadline the drop doesn't end: a silent scale's dead timeout.
		internals.applyCoreOutput({
			events: [{ type: 'WakeAt', content: { at_ms: performance.now() + 500 } }],
			commands: []
		} as CoreOutput);
		expect(internals.wake.pending).toBe(true);
		internals.de1.callbacks.onState('disconnected');
		Object.defineProperty(document, 'hidden', { configurable: true, get: () => true });
		document.dispatchEvent(new Event('visibilitychange'));
		expect(internals.wake.pending).toBe(true);
		await vi.advanceTimersByTimeAsync(500);
		expect(ticks).toHaveBeenCalledTimes(1);
		expect(internals.wake.pending).toBe(false);
		Object.defineProperty(document, 'hidden', { configurable: true, get: () => false });
	});
});

describe('the user hears about a held, dropped or refused request (F16a validation)', () => {
	it('a held request says it waits; one the machine moved on from is dropped and said so', async () => {
		const info = vi.spyOn(toast, 'info');
		const { app, core, requests, profile, internals } = await setup();
		// An upload in flight (its acks don't land yet): hold the writes.
		const { De1Manager } = await import('#lib/ble/index.js');
		vi.spyOn(De1Manager.prototype, 'writeCharacteristic').mockImplementation(
			async (target: string, data: Uint8Array) => {
				if (target === 'De1RequestedState') requests.push(data[0]);
				return true;
			}
		);
		await app.setDesiredProfile(profile);
		// The core's 0.5 s settle: then the upload starts, and its acks hang.
		await vi.advanceTimersByTimeAsync(500);
		requests.length = 0;
		await app.requestMachineState('Steam' as never);
		expect(info).toHaveBeenCalledWith('Waiting for the profile to load…', 2500);
		// A shot starts at the group head; the hold runs out.
		internals.applyCoreOutput(
			await core.onNotification('De1State', new Uint8Array([ESPRESSO, 4]), performance.now())
		);
		await vi.advanceTimersByTimeAsync(3_100);
		expect(requests, 'Steam never sent: it would stop the shot').toEqual([]);
		expect(info).toHaveBeenCalledWith('Steam cancelled: a shot started', 6000);
	});

	it('a refused maintenance request is a toast', async () => {
		const error = vi.spyOn(toast, 'error');
		const { app, core, internals, requests } = await setup();
		internals.applyCoreOutput(
			await core.onNotification('De1State', new Uint8Array([ESPRESSO, 4]), performance.now())
		);
		requests.length = 0;
		await app.requestMachineState('Descale' as never);
		expect(requests).toEqual([]);
		expect(error).toHaveBeenCalledWith('Descale needs the DE1 idle or asleep (it is in Espresso).');
	});
});

describe('the start policy on web (#653, #808, #811)', () => {
	it('a GHC-required machine gets the steam request, and Brew shows the prompt until 60 s pass', async () => {
		const error = vi.spyOn(toast, 'error');
		const action = vi.spyOn(toast, 'action');
		const { app, core, internals, requests } = await setup();
		internals.applyCoreOutput(await core.onNotification('De1MmrRead', ghcInfoReply(3), performance.now()));
		expect(app.state.current.startPolicy).toBe('GroupHeadOnly');
		requests.length = 0;
		await app.requestMachineState('Steam' as never);
		expect(requests, 'the request lights Steam on the group head').toEqual([STEAM]);
		expect(app.state.current.groupHeadArmed).toBe('Steam');
		// No 5 s "didn't start": the walk to the machine takes longer.
		await vi.advanceTimersByTimeAsync(10_000);
		expect(action).not.toHaveBeenCalled();
		expect(app.state.current.groupHeadArmed).toBe('Steam');
		// Unpressed for 60 s: the prompt ends, quietly.
		await vi.advanceTimersByTimeAsync(51_000);
		expect(app.state.current.groupHeadArmed).toBeNull();
		expect(action).not.toHaveBeenCalled();
		expect(error).not.toHaveBeenCalled();
	});

	it('a cancel, or the flow beginning, takes the prompt down', async () => {
		const { app, core, internals, requests } = await setup();
		internals.applyCoreOutput(await core.onNotification('De1MmrRead', ghcInfoReply(3), performance.now()));
		await app.requestMachineState('HotWaterRinse' as never);
		expect(app.state.current.groupHeadArmed).toBe('HotWaterRinse');
		requests.length = 0;
		await app.requestMachineState('Idle' as never);
		expect(requests).toEqual([STOP]);
		expect(app.state.current.groupHeadArmed).toBeNull();
		await app.requestMachineState('Steam' as never);
		expect(app.state.current.groupHeadArmed).toBe('Steam');
		internals.applyCoreOutput(
			await core.onNotification('De1State', new Uint8Array([STEAM_STATE, 0]), performance.now())
		);
		expect(app.state.current.groupHeadArmed).toBeNull();
	});

	it("Coffee's start lights Espresso at its request, and its end takes the prompt down", async () => {
		const { applyEvent, getCremaUiState } = await import('#lib/state/ui-state.svelte.js');
		const ev = (type: string, content: unknown) => ({ type, content }) as never;
		let ui = { ...getCremaUiState().current, startPolicy: 'GroupHeadOnly' } as ReturnType<typeof getCremaUiState>['current'];
		ui = applyEvent(ui, ev('ShotStartProgress', { phase: 'Syncing' }));
		expect(ui.groupHeadArmed, 'not while the profile syncs').toBeNull();
		ui = applyEvent(ui, ev('ShotStartProgress', { phase: 'Requested' }));
		expect(ui.groupHeadArmed).toBe('Espresso');
		ui = applyEvent(ui, ev('ShotStartEnded', { end: { kind: 'NotPressed' }, message: null }));
		expect(ui.groupHeadArmed).toBeNull();
		// On a machine that takes the app's start there is no prompt.
		ui = applyEvent({ ...ui, startPolicy: 'AppStart' } as typeof ui, ev('ShotStartProgress', { phase: 'Requested' }));
		expect(ui.groupHeadArmed).toBeNull();
	});

	for (const [name, late] of [
		['the steam entering late', STEAM],
		['a shot started at the group head', ESPRESSO]
	] as const) {
		it(`Try again never stops a running flow: ${name} takes it down`, async () => {
			const action = vi.spyOn(toast, 'action');
			const { app, core, internals, requests } = await setup();
			requests.length = 0;
			await app.requestMachineState('Steam' as never);
			await vi.advanceTimersByTimeAsync(5_100);
			expect(action).toHaveBeenCalledOnce();
			const run = action.mock.calls[0][2];
			const toasts = getToasts();
			expect(toasts.some((t) => t.message === 'Didn’t start · press it on the machine')).toBe(true);
			internals.applyCoreOutput(
				await core.onNotification('De1State', new Uint8Array([late, 4]), performance.now())
			);
			// The toast went with the flow's start…
			expect(getToasts().some((t) => t.message === 'Didn’t start · press it on the machine')).toBe(false);
			// …and a tap that raced it writes nothing: no Idle bounce.
			requests.length = 0;
			run();
			await vi.advanceTimersByTimeAsync(0);
			expect(requests).toEqual([]);
		});
	}

	it('a steam the machine never reports says so after 5 s, with Try again that asks again', async () => {
		const action = vi.spyOn(toast, 'action');
		const { app, requests } = await setup();
		requests.length = 0;
		await app.requestMachineState('Steam' as never);
		expect(requests).toEqual([STEAM]);
		await vi.advanceTimersByTimeAsync(4_900);
		expect(action).not.toHaveBeenCalled();
		await vi.advanceTimersByTimeAsync(200);
		expect(action).toHaveBeenCalledOnce();
		const [message, label, run] = action.mock.calls[0];
		expect(message).toBe('Didn’t start · press it on the machine');
		expect(label).toBe('Try again');
		run();
		await vi.advanceTimersByTimeAsync(0);
		expect(requests).toEqual([STEAM, STEAM]);
	});
});
