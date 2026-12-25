/**
 * A request the core prepared (#864: the water after a shot; a wake and a
 * sleep are in one-way-wake.vitest.ts) is written at most once, and only if
 * the core says yes as the write leaves the GATT queue. A real wasm core in a
 * real `CremaApp`; the core's answer and the DE1's GATT writes replaced.
 */

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { WriteTarget, type CoreOutput } from '#lib/core/crema-core.js';
import { useCoreFakeTimers, useRealCoreTimers } from '#lib/testing/core-clock.js';

const IDLE = 2;
const HOT_WATER = 6;

const WATER: CoreOutput = {
	events: [{ type: 'RequestAdmission', content: { token: 'water-1' } }],
	commands: [
		{ type: 'WriteCharacteristic', content: { target: WriteTarget.De1RequestedState, data: [HOT_WATER] } }
	]
};

beforeEach(() => {
	localStorage.clear();
	useCoreFakeTimers();
});

afterEach(() => {
	useRealCoreTimers();
	vi.restoreAllMocks();
});

async function setup(yes: boolean, written = true) {
	const { loadCore } = await import('#lib/core/index.js');
	const { CremaApp } = await import('#lib/state/app.svelte.js');
	const { De1Manager } = await import('#lib/ble/index.js');
	const requests: number[] = [];
	const held: (() => void)[] = [];
	vi.spyOn(De1Manager.prototype, 'latestMachineStateByte').mockImplementation(() => IDLE);
	vi.spyOn(De1Manager.prototype, 'writeStop').mockImplementation(async () => true);
	vi.spyOn(De1Manager.prototype, 'writeCharacteristic').mockImplementation(
		async (target: string, data: Uint8Array, guard?: () => boolean) => {
			if (target !== 'De1RequestedState') return true;
			await new Promise<void>((resolve) => held.push(resolve));
			if (guard && !guard()) return false;
			requests.push(data[0]);
			return written;
		}
	);
	const core = await loadCore();
	core.reset();
	const app = new CremaApp(core, null);
	const accept = vi.spyOn(core, 'acceptRequest').mockImplementation(() => yes);
	(app as unknown as { applyCoreOutput(o: CoreOutput): void }).applyCoreOutput(WATER);
	await vi.waitFor(() => expect(held).toHaveLength(1));
	expect(accept, 'not asked while it waits').not.toHaveBeenCalled();
	const release = async () => {
		for (const go of held.splice(0)) go();
		await vi.advanceTimersByTimeAsync(10_000);
		expect(held, 'not queued again').toHaveLength(0);
	};
	return { app, accept, requests, release };
}

describe('a request the core prepared', () => {
	it('is written once the core says yes at the queue head', async () => {
		const t = await setup(true);
		await t.release();
		expect(t.requests).toEqual([HOT_WATER]);
		expect(t.accept).toHaveBeenCalledExactlyOnceWith('water-1', expect.any(Number), IDLE);
	});

	it('is dropped on a no', async () => {
		const t = await setup(false);
		await t.release();
		expect(t.requests).toEqual([]);
		expect(t.accept).toHaveBeenCalledTimes(1);
	});

	it('is not sent or asked about again when the write fails', async () => {
		const t = await setup(true, false);
		await t.release();
		expect(t.requests).toEqual([HOT_WATER]);
		expect(t.accept).toHaveBeenCalledTimes(1);
	});

	it('is dropped by a Stop, and the core is not asked', async () => {
		const t = await setup(true);
		await t.app.requestMachineState('Idle' as never);
		await t.release();
		expect(t.requests).toEqual([]);
		expect(t.accept).not.toHaveBeenCalled();
	});
});
