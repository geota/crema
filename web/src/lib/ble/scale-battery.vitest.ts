/**
 * The battery of a scale that serves it apart from its weight
 * (`ScaleUuids.battery_read`): read once the weight streams, best effort. A
 * scale without the service, a refusal or no answer changes nothing else.
 */

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { Exit } from 'effect';
import type { AppRuntime } from '#lib/effect/runtime.js';
import type { CremaCore } from '#lib/core/index.js';
import type { ScaleConnectDeps } from '#lib/services/scale-orchestrator.js';
import { ScaleManager, type ScaleRole } from './scale';
import { GattTimeoutError, type BleDevice } from './transport';

const programDeps: ScaleConnectDeps[] = [];
vi.mock('#lib/wasm/de1_wasm.js', async (importOriginal) => ({
	...(await importOriginal<typeof import('#lib/wasm/de1_wasm.js')>()),
	scaleScanUuids: () => JSON.stringify({ name_prefixes: ['Skale'], service_uuids: [] })
}));
vi.mock('#lib/services/scale-orchestrator.js', () => ({
	scaleConnectProgram: (deps: ScaleConnectDeps) => {
		programDeps.push(deps);
		return {};
	}
}));

const BATTERY = '0000180f-0000-1000-8000-00805f9b34fb';
const LEVEL = '00002a19-0000-1000-8000-00805f9b34fb';
const HALF_HOUR = 1_800_000;
const UUIDS = {
	service: '0000ff08-0000-1000-8000-00805f9b34fb',
	weight_notify: '0000ef81-0000-1000-8000-00805f9b34fb',
	command_write: '0000ef80-0000-1000-8000-00805f9b34fb',
	command_notifies: false,
	command_write_no_response: true
};
const READ = { service: BATTERY, characteristic: LEVEL, refresh_ms: HALF_HOUR };

type Sink = (n: { characteristic: string; data: Uint8Array; atMs: number }) => void;

async function connect(role: ScaleRole, battery_read: typeof READ | undefined, services: string[] = [BATTERY]) {
	programDeps.length = 0;
	const box: { sink?: Sink; reconnected?: () => void; attempt?: (n: number) => void } = {};
	const device = {
		name: 'Skale',
		id: 'scale-A',
		device: { id: 'scale-A', name: 'Skale' },
		connectionState: 'connected',
		disconnect: vi.fn(),
		write: vi.fn(async () => undefined),
		readCharacteristic: vi.fn(async (_s: string, _c: string, _optional?: boolean) => new Uint8Array([83])),
		discoveredServiceUuids: async () => services,
		setSink: (s: Sink) => (box.sink = s),
		setReconnectTimeline: vi.fn(),
		setConnectRole: vi.fn(),
		onDisconnected: () => undefined,
		onStateChanged: () => undefined,
		onLinkEnded: () => undefined,
		onReconnectAttempt: (f: (n: number) => void) => (box.attempt = f),
		onReconnected: (f: () => void) => (box.reconnected = f),
		onAdvertisement: () => undefined,
		onNotificationOverflow: () => undefined
	};
	const empty = { events: [], commands: [] };
	const core = {
		disconnectScale: vi.fn(async () => undefined),
		disconnectDoseScale: vi.fn(async () => empty),
		scaleLinkReady: vi.fn(async () => undefined),
		doseScaleLinkReady: vi.fn(async () => undefined),
		onNotification: vi.fn(async (_source: string, _data: Uint8Array, _at: number, handled?: () => void) => {
			handled?.();
			return empty;
		})
	};
	const states: string[] = [];
	let finish!: (exit: Exit.Exit<void, unknown>) => void;
	const manager = new ScaleManager(
		core as unknown as CremaCore,
		{
			onCoreOutput: () => undefined,
			onStatus: () => undefined,
			onState: (s) => states.push(s),
			onScaleIdentified: () => undefined,
			onReconnected: () => undefined
		},
		{ runPromiseExit: () => new Promise((resolve) => (finish = resolve)) } as unknown as AppRuntime,
		{ role }
	);
	const pending = (manager as unknown as { attach(d: BleDevice): Promise<void> }).attach(device as unknown as BleDevice);
	await Promise.resolve();
	programDeps.at(-1)!.onUuidsResolved({ ...UUIDS, battery_read } as never);
	const weight = async () => {
		box.sink!({ characteristic: UUIDS.weight_notify, data: new Uint8Array([1]), atMs: 5 });
		await vi.advanceTimersByTimeAsync(0);
	};
	const ready = async () => {
		finish(Exit.void);
		await pending;
	};
	const reconnect = async () => {
		box.attempt!(1);
		box.reconnected!();
		await weight();
	};
	const fed = () => core.onNotification.mock.calls.map(([source, data]) => [source, ...data]);
	return { manager, device, core, states, weight, ready, reconnect, fed };
}

beforeEach(() => void vi.useFakeTimers());
afterEach(() => void vi.useRealTimers());

describe('ScaleManager, the battery read', () => {
	it.each([
		['cup', 'ScaleWeight', 'ScaleBattery'],
		['dose', 'DoseScaleWeight', 'DoseScaleBattery']
	] as const)('%s: reads after the first weight once ready, and again when the core says', async (role, weight, battery) => {
		const t = await connect(role, READ);
		await t.weight();
		expect(t.device.readCharacteristic, 'the connect still runs').not.toHaveBeenCalled();
		await t.ready();
		expect(t.device.readCharacteristic, 'no weight yet').not.toHaveBeenCalled();
		await t.weight();
		await t.weight();
		expect(t.device.readCharacteristic).toHaveBeenCalledExactlyOnceWith(BATTERY, LEVEL, true);
		expect(t.fed()).toEqual([[weight, 1], [weight, 1], [battery, 83], [weight, 1]]);
		await vi.advanceTimersByTimeAsync(HALF_HOUR);
		expect(t.device.readCharacteristic).toHaveBeenCalledTimes(2);
		await t.manager.disconnect();
		await vi.advanceTimersByTimeAsync(HALF_HOUR);
		expect(t.device.readCharacteristic).toHaveBeenCalledTimes(2);
	});

	it('reads nothing from another model, or a scale without the service', async () => {
		for (const t of [await connect('cup', undefined), await connect('cup', READ, [UUIDS.service])]) {
			await t.ready();
			await t.weight();
			expect(t.device.readCharacteristic).not.toHaveBeenCalled();
		}
	});

	it('a refusal leaves the scale ready, and the next link asks again', async () => {
		const t = await connect('cup', READ);
		t.device.readCharacteristic.mockRejectedValueOnce(new Error('GATT operation not permitted'));
		await t.ready();
		await t.weight();
		expect(t.states.at(-1)).toBe('ready');
		await t.weight();
		expect(t.fed()).toEqual([['ScaleWeight', 1], ['ScaleWeight', 1]]);
		await t.reconnect();
		expect(t.device.readCharacteristic).toHaveBeenCalledTimes(2);
	});

	it('a read never answered, or that the link ends in, is not tried again', async () => {
		const silent = await connect('cup', READ);
		silent.device.readCharacteristic.mockRejectedValueOnce(new GattTimeoutError('read'));
		const dropped = await connect('cup', READ);
		dropped.device.readCharacteristic.mockImplementationOnce(async () => {
			dropped.device.connectionState = 'reconnecting';
			throw new Error('GATT Server is disconnected');
		});
		for (const t of [silent, dropped]) {
			await t.ready();
			await t.weight();
			t.device.connectionState = 'connected';
			await t.reconnect();
			expect(t.states.at(-1)).toBe('ready');
			expect(t.device.readCharacteristic).toHaveBeenCalledTimes(1);
		}
	});
});
