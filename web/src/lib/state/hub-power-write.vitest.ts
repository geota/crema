/**
 * A hub's MQTT power command (#828; spec, Commands): it goes through the
 * core's one-way headless asks, is checked again at the head of the GATT
 * queue against the latest state the link reported (which can be ahead of
 * the core's) and against the hub's authority, and nothing of it waits in
 * the core to go out later. A real wasm core in a real `CremaApp`, the DE1's
 * GATT write and its latest-state read replaced.
 */

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useCoreFakeTimers, useRealCoreTimers } from '#lib/testing/core-clock.js';
import type { CoreOutput } from '#lib/core/crema-core.js';
import { getSettingsStore } from '#lib/settings/store.svelte.js';
import { ghcInfoReply } from '#lib/testing/mmr-replies.js';

const SLEEP = 0;
const IDLE = 2;
const ESPRESSO = 4;
/** The core's `UNATTENDED_SLEEP_CAP_MIN`. */
const UNATTENDED_CAP_MIN = 120;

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

async function setup(initial: number | null) {
	const { loadCore } = await import('#lib/core/index.js');
	const { CremaApp } = await import('#lib/state/app.svelte.js');
	const { De1Manager } = await import('#lib/ble/index.js');
	const requests: number[] = [];
	let release: (() => void) | null = null;
	let hold = false;
	/** What the link reported last, ahead of the core. */
	let latest: number | null = initial;
	vi.spyOn(De1Manager.prototype, 'latestMachineStateByte').mockImplementation(() => latest);
	vi.spyOn(De1Manager.prototype, 'writeCharacteristic').mockImplementation(
		async (target: string, data: Uint8Array, guard?: () => boolean) => {
			if (target === 'De1RequestedState' && hold) {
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
	const state = async (s: number) => {
		latest = s;
		internals.applyCoreOutput(await core.onNotification('De1State', new Uint8Array([s, 0]), performance.now()));
	};
	if (initial !== null) await state(initial);
	await vi.advanceTimersByTimeAsync(1_000);
	requests.length = 0;
	return {
		app,
		requests,
		state,
		/** The link reports `s`; the core hasn't read it yet. */
		ahead: (s: number) => (latest = s),
		hold: () => (hold = true),
		released: async () => {
			await vi.waitFor(() => expect(release).not.toBeNull());
			return release as unknown as () => void;
		}
	};
}

describe('a hub power command', () => {
	it('sleeps a resting DE1 and wakes a sleeping one', async () => {
		const t = await setup(IDLE);
		expect(await t.app.hubPower(false, () => true)).toBeNull();
		expect(t.requests).toEqual([SLEEP]);
		await t.state(SLEEP);
		expect(await t.app.hubPower(true, () => true)).toBeNull();
		expect(t.requests).toEqual([SLEEP, IDLE]);
	});

	it('is unattended: the DE1 sleeps after the cap even with "Sleep after" set to Never', async () => {
		// The idle timer runs on the wall clock: it moves with the fake one.
		const t0 = Date.now() - performance.now();
		vi.spyOn(Date, 'now').mockImplementation(() => t0 + performance.now());
		const t = await setup(SLEEP);
		getSettingsStore().set('idleSleepMin', 0);
		t.app.idleSleep.start();
		expect(await t.app.hubPower(true, () => true)).toBeNull();
		expect(t.requests).toEqual([IDLE]);
		await t.state(IDLE);
		await vi.advanceTimersByTimeAsync((UNATTENDED_CAP_MIN - 2) * 60_000);
		expect(t.requests).toEqual([IDLE]);
		await vi.advanceTimersByTimeAsync(4 * 60_000);
		expect(t.requests).toEqual([IDLE, SLEEP]);
		t.app.idleSleep.stop();
	});

	it('is dropped at the queue head when the link already reports a shot', async () => {
		const t = await setup(IDLE);
		t.hold();
		const answer = t.app.hubPower(false, () => true);
		const release = await t.released();
		// A shot started at the group head: the link has it, the core not yet.
		t.ahead(ESPRESSO);
		release();
		expect(await answer).toBe('The DE1 got busy before the sleep went out');
		expect(t.requests).toEqual([]);
	});

	it('wakes only a DE1 the link still reports asleep', async () => {
		const t = await setup(SLEEP);
		t.hold();
		const answer = t.app.hubPower(true, () => true);
		const release = await t.released();
		t.ahead(IDLE);
		release();
		expect(await answer).toBe('The DE1 changed before the wake went out');
		expect(t.requests).toEqual([]);
	});

	it('is dropped when commands go off or the broker link goes before the write', async () => {
		const t = await setup(IDLE);
		let authorized = true;
		t.hold();
		const answer = t.app.hubPower(false, () => authorized);
		const release = await t.released();
		authorized = false;
		release();
		expect(await answer).not.toBeNull();
		expect(t.requests).toEqual([]);
	});

	it('leaves nothing waiting in the core to go out later', async () => {
		// No state reported yet: the core would hold the wake as its intent and
		// send it on the first report. A hub's is withdrawn at once instead.
		const t = await setup(null);
		expect(await t.app.hubPower(true, () => true)).toBe("The DE1 isn't ready for a wake");
		await t.state(SLEEP);
		await vi.advanceTimersByTimeAsync(2_000);
		expect(t.requests).toEqual([]);
	});
});
