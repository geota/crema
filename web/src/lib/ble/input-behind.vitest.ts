/**
 * What has arrived and the core hasn't handled yet (#864): the water after a
 * shot doesn't go out ahead of a state report, a cup reading or a scale
 * button press. An input can wait behind others (the app's recipe queue).
 */
import { describe, expect, it, vi } from 'vitest';
import { Exit } from 'effect';
import type { AppRuntime } from '#lib/effect/runtime.js';
import type { CremaCore } from '#lib/core/index.js';
import type { ScaleConnectDeps } from '#lib/services/scale-orchestrator.js';
import { De1Manager } from './de1';
import { De1Uuids } from './de1-uuids';
import { ScaleManager } from './scale';
import type { De1Transport } from './de1-transport';
import type { BleDevice, BleNotification as Notification } from './transport';

const programs: ScaleConnectDeps[] = [];
vi.mock('#lib/services/scale-orchestrator.js', () => ({
	scaleConnectProgram: (deps: ScaleConnectDeps) => {
		programs.push(deps);
		return {};
	}
}));

const settle = () => new Promise((resolve) => setTimeout(resolve, 0));
const nothing = () => undefined;

/** A core whose inputs wait until the test handles them. */
function slowCore() {
	const waiting: { ok: () => void; fail: () => void; handled?: () => void }[] = [];
	const core = {
		onNotification: (_source: string, _data: Uint8Array, _atMs: number, handled?: () => void) =>
			new Promise((resolve, reject) =>
				waiting.push({
					ok: () => resolve({ events: [], commands: [] }),
					fail: () => reject(new Error('bad packet')),
					handled
				})
			),
		de1LinkLost: async () => ({ events: [], commands: [] }),
		disconnectScale: async () => undefined,
		scaleLinkLost: () => new Promise((resolve, reject) => waiting.push({ ok: () => resolve(undefined), fail: () => reject(new Error('gone')) }))
	} as unknown as CremaCore;
	return { core, waiting };
}

function fakeDevice() {
	let sink: ((n: Notification) => void) | undefined;
	let ended: (() => void) | undefined;
	const device = {
		name: 'dev',
		id: 'dev-A',
		disconnect: nothing,
		setSink: (s: (n: Notification) => void) => (sink = s),
		onDisconnected: nothing,
		onLinkEnded: (l: () => void) => (ended = l),
		onReconnectAttempt: nothing,
		onReconnected: nothing,
		setReconnectTimeline: nothing,
		setConnectRole: nothing,
		onStateChanged: nothing,
		onAdvertisement: nothing,
		onNotificationOverflow: nothing
	};
	const send = (characteristic: string, ...data: number[]) =>
		sink!({ characteristic, data: new Uint8Array(data), atMs: 1 } as Notification);
	return { device, send, endLink: () => ended!() };
}

describe('an input the core has not handled', () => {
	it('is a state report, until it is handled or refused', async () => {
		const { core, waiting } = slowCore();
		const manager = new De1Manager(core, {
			onCoreOutput: nothing,
			onStatus: nothing,
			onState: nothing,
			onDiagnostics: nothing
		});
		const { device, send } = fakeDevice();
		// No runtime: attach installs the sink, then drops the device.
		await (manager as unknown as { attach(d: De1Transport): Promise<void> }).attach(
			device as unknown as De1Transport
		);
		send(De1Uuids.SHOT_SAMPLE, 0);
		expect(manager.stateBehind, 'a sample is not one').toBe(false);
		send(De1Uuids.STATE_INFO, 2, 0);
		send(De1Uuids.STATE_INFO, 5, 0);
		waiting[1].ok();
		await settle();
		expect(manager.stateBehind, 'one still waits').toBe(true);
		waiting[2].fail();
		await settle();
		expect(manager.stateBehind).toBe(false);
		// The DE1's settings may say that the water's limit is another's.
		send(De1Uuids.SHOT_SETTINGS, 0, 0, 0, 0, 0, 0, 0, 0, 0);
		expect(manager.stateBehind, 'settings').toBe(true);
		// The core is done with it, its output not dispatched yet.
		waiting[3].handled?.();
		expect(manager.stateBehind).toBe(false);
		waiting[3].ok();
		await settle();
		expect(manager.stateBehind, 'counted once').toBe(false);
		send(De1Uuids.STATE_INFO, 2, 0);
		expect(manager.stateBehind).toBe(true);
	});

	it('is a reading of the scale', async () => {
		const { core, waiting } = slowCore();
		let connected!: () => void;
		const runtime = { runPromiseExit: () => new Promise((resolve) => (connected = () => resolve(Exit.void))) } as unknown as AppRuntime;
		const manager = new ScaleManager(
			core,
			{
				onCoreOutput: nothing,
				onStatus: nothing,
				onState: nothing,
				onScaleIdentified: nothing,
				onReconnected: nothing
			},
			runtime
		);
		const { device, send, endLink } = fakeDevice();
		void (manager as unknown as { attach(d: BleDevice): Promise<void> }).attach(
			device as unknown as BleDevice
		);
		await Promise.resolve();
		programs[0].onUuidsResolved({ service: 'svc', weight_notify: 'weight', command_write: 'cmd' } as never);
		expect(manager.inputBehind).toBe(false);
		send('weight', 1);
		expect(manager.inputBehind).toBe(true);
		waiting[0].ok();
		await settle();
		expect(manager.inputBehind).toBe(false);
		// Its link's loss too, which ends that water in the core.
		connected();
		await settle();
		endLink();
		expect(manager.inputBehind, 'the link is lost').toBe(true);
		waiting[1].ok();
		await settle();
		expect(manager.inputBehind).toBe(false);
		// Of a scale since disconnected, the core hears otherwise.
		await manager.disconnect();
		endLink();
		expect(waiting).toHaveLength(2);
		expect(manager.inputBehind).toBe(false);
	});
});
