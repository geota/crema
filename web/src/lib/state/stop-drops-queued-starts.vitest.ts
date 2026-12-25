/**
 * X60, #1271 review: the person's Stop goes on the urgent lane, ahead of the
 * GATT queue, so a machine-state write queued before it must not land after
 * it. A real wasm core in a real `CremaApp`, the DE1's GATT writes replaced.
 */

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useCoreFakeTimers, useRealCoreTimers } from '#lib/testing/core-clock.js';
import type { CoreOutput } from '#lib/core/crema-core.js';
import { ghcInfoReply } from '#lib/testing/mmr-replies.js';

const IDLE = 2;
const STEAM = 5;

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
});

async function setup() {
	const { loadCore } = await import('#lib/core/index.js');
	const { CremaApp } = await import('#lib/state/app.svelte.js');
	const { De1Manager } = await import('#lib/ble/index.js');
	const requests: number[] = [];
	let release: (() => void) | null = null;
	let hold = false;
	// The urgent lane: written at once, ahead of the queue, as the Idle byte.
	vi.spyOn(De1Manager.prototype, 'writeStop').mockImplementation(async (guard: () => boolean) => {
		if (!guard()) return false;
		requests.push(IDLE);
		return true;
	});
	vi.spyOn(De1Manager.prototype, 'writeCharacteristic').mockImplementation(
		async (target: string, data: Uint8Array, guard?: () => boolean) => {
			if (target === 'De1RequestedState' && hold) {
				// Behind a slow GATT op (an upload): the guard runs at the head.
				release = null;
				await new Promise<void>((resolve) => (release = resolve));
			}
			if (guard && !guard()) return false;
			if (target === 'De1RequestedState') requests.push(data[0]);
			return true;
		}
	);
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
	internals.applyCoreOutput(
		await core.onNotification('De1State', new Uint8Array([IDLE, 0]), performance.now())
	);
	await vi.advanceTimersByTimeAsync(1_000);
	requests.length = 0;
	hold = true;
	const state = async (s: number) =>
		internals.applyCoreOutput(
			await core.onNotification('De1State', new Uint8Array([s, 0]), performance.now())
		);
	const released = async () => {
		await vi.waitFor(() => expect(release).not.toBeNull());
		return release as unknown as () => void;
	};
	return { app, requests, state, released };
}

describe("a Stop drops the machine-state writes queued before it (X60, #1271 review)", () => {
	it('a Steam waiting behind a slow write never lands after the Stop', async () => {
		const { app, requests, released } = await setup();
		const steam = app.requestMachineState('Steam' as never);
		const go = await released();
		// The person taps Stop: it goes on the urgent lane, ahead of the Steam.
		await app.requestMachineState('Idle' as never);
		expect(requests).toEqual([IDLE]);
		go();
		await steam;
		await vi.advanceTimersByTimeAsync(0);
		expect(requests, 'the Steam is dropped, and Idle is the last state written').toEqual([IDLE]);
	});

	it('a start asked after the Stop still goes', async () => {
		const { app, requests, released } = await setup();
		await app.requestMachineState('Idle' as never);
		const steam = app.requestMachineState('Steam' as never);
		(await released())();
		await steam;
		await vi.advanceTimersByTimeAsync(0);
		expect(requests).toEqual([IDLE, STEAM]);
	});
});
