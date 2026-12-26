/**
 * A request the core prepared (#864: the water after a shot; a wake and a
 * sleep are in one-way-wake.vitest.ts) is written at most once, and only if
 * the core says yes as the write leaves the GATT queue. A real wasm core in a
 * real `CremaApp`; the core's answer and the DE1's GATT writes replaced.
 */

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { WriteTarget, type Command, type CoreOutput } from '#lib/core/crema-core.js';
import { useCoreFakeTimers, useRealCoreTimers } from '#lib/testing/core-clock.js';

const IDLE = 2;
const STEAM = 5;
const HOT_WATER = 6;

const steam: Command = {
	type: 'WriteCharacteristic',
	content: { target: WriteTarget.De1RequestedState, data: [STEAM] }
};
const water: Command = {
	type: 'WriteCharacteristic',
	content: { target: WriteTarget.De1RequestedState, data: [HOT_WATER], token: 'water-1' }
};

beforeEach(() => {
	localStorage.clear();
	useCoreFakeTimers();
});

afterEach(() => {
	useRealCoreTimers();
	vi.restoreAllMocks();
});

async function setup(yes: boolean, written = true, commands: Command[] = [water]) {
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
	(app as unknown as { applyCoreOutput(o: CoreOutput): void }).applyCoreOutput({
		events: [],
		commands
	});
	await vi.waitFor(() => expect(held).toHaveLength(commands.length));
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
		expect(t.accept).toHaveBeenCalledExactlyOnceWith('water-1', expect.any(Number), IDLE, false);
	});

	// #864: the cup may be coming off in what the core hasn't handled yet.
	it.each(['stateBehind', 'inputBehind'] as const)('says when the core is behind: %s', async (which) => {
		const { De1Manager, ScaleManager } = await import('#lib/ble/index.js');
		const t = await setup(true);
		if (which === 'stateBehind') vi.spyOn(De1Manager.prototype, 'stateBehind', 'get').mockReturnValue(true);
		else vi.spyOn(ScaleManager.prototype, 'inputBehind', 'get').mockReturnValue(true);
		await t.release();
		expect(t.accept).toHaveBeenCalledExactlyOnceWith('water-1', expect.any(Number), IDLE, true);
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

	// #1456: the token belongs to its write. Another machine-state write of the
	// same output neither uses it up nor waits on it.
	it.each([
		{ order: [steam, water], yes: true, sent: [STEAM, HOT_WATER] },
		{ order: [water, steam], yes: true, sent: [HOT_WATER, STEAM] },
		{ order: [steam, water], yes: false, sent: [STEAM] },
		{ order: [water, steam], yes: false, sent: [STEAM] }
	])('is the only write its token decides: $sent', async ({ order, yes, sent }) => {
		const t = await setup(yes, true, order);
		await t.release();
		expect(t.requests).toEqual(sent);
		expect(t.accept).toHaveBeenCalledExactlyOnceWith('water-1', expect.any(Number), IDLE, false);
	});
});
