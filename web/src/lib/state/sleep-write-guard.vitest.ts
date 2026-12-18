/**
 * #1104 review 1: a Sleep queued while the DE1 rests goes out only if it
 * still rests when the Sleep reaches the head of the GATT queue. A shot
 * started at the group head while it waited is never slept. A real wasm
 * core in a real `CremaApp`, the DE1's GATT write replaced.
 */

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useCoreFakeTimers, useRealCoreTimers } from '#lib/testing/core-clock.js';
import type { CoreOutput } from '#lib/core/crema-core.js';
import { ghcInfoReply } from '#lib/testing/mmr-replies.js';

const IDLE = 2;
const ESPRESSO = 4;
/** The RequestedState byte for Sleep (`de1_protocol::requested_state`). */
const SLEEP = 0;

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
	vi.spyOn(De1Manager.prototype, 'writeCharacteristic').mockImplementation(
		async (target: string, data: Uint8Array, guard?: () => boolean) => {
			if (target === 'De1RequestedState' && hold) {
				// Behind another GATT op: the guard runs at the head.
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

describe('a queued Sleep checks the machine again at the head of the queue (#1104)', () => {
	it('a shot started while the Sleep waited is not slept', async () => {
		const { app, requests, state, released } = await setup();
		const asked = app.requestMachineState('Sleep' as never);
		const go = await released();
		await state(ESPRESSO);
		go();
		await asked;
		await vi.advanceTimersByTimeAsync(0);
		expect(requests).not.toContain(SLEEP);
	});

	it('a Sleep asked while the machine works goes as the user asked', async () => {
		const { app, requests, state, released } = await setup();
		await state(ESPRESSO);
		const asked = app.requestMachineState('Sleep' as never);
		(await released())();
		await asked;
		await vi.advanceTimersByTimeAsync(0);
		expect(requests).toContain(SLEEP);
	});

	it('a machine still idle is slept', async () => {
		const { app, requests, released } = await setup();
		const asked = app.requestMachineState('Sleep' as never);
		(await released())();
		await asked;
		await vi.advanceTimersByTimeAsync(0);
		expect(requests).toEqual([SLEEP]);
	});
});
