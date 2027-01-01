/**
 * `#lib/ble/transport.vitest` — the auto-reconnect loop's kick contract, on
 * fake timers: a kick (the tab back in view, "Retry now") cuts the backoff /
 * 60 s lurk wait short and resets the ladder to the fast burst; a connected
 * device ignores it; kicks are debounced and never stack a second attempt; a
 * deliberate disconnect stays disconnected. Plus the reconnect timeline the
 * loop records.
 */

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
	BleDevice,
	GATT_TIMEOUTS,
	GattTimeoutError,
	KICK_DEBOUNCE_MS,
	LinkEndedError,
	RECONNECT_LADDER,
	abortableSleep,
	advertisingStatus,
	droppedNotificationsStatus,
	isChooserCancelled,
	reconnectDelayMs
} from './transport.ts';
import { holdAccessories, releaseAccessories } from './connect-gate.ts';
import { STUCK_LINK_MISSES, stuckLinkHint } from './stuck-link.ts';
import { ReconnectTimelineRecorder } from './reconnect-timeline.ts';

/** `gatt.connect()` is retried 3× with 400 ms between inside one attempt. */
const FAILED_ATTEMPT_MS = 800;

/** A scripted Web Bluetooth device: `ok` decides whether `gatt.connect()` succeeds. */
function fakeDevice() {
	const listeners = new Map<string, () => void>();
	const script = { ok: false, hang: null as Promise<void> | null };
	const gatt = {
		connected: false,
		connect: vi.fn(async () => {
			if (script.hang) await script.hang;
			if (!script.ok) throw new Error('Connection attempt failed');
			gatt.connected = true;
			return gatt;
		}),
		disconnect: vi.fn(() => {
			gatt.connected = false;
		})
	};
	const device = {
		name: 'DE1',
		id: 'dev-1',
		gatt,
		addEventListener: (type: string, fn: () => void) => listeners.set(type, fn)
	};
	return {
		device: device as unknown as BluetoothDevice,
		gatt,
		script,
		/** The link drops under us (not a user disconnect). */
		drop: () => {
			gatt.connected = false;
			listeners.get('gattserverdisconnected')?.();
		}
	};
}

function setup() {
	const fake = fakeDevice();
	const recorder = new ReconnectTimelineRecorder(
		() => Date.now(),
		() => 0
	);
	const ble = new BleDevice(fake.device, recorder, () => Date.now());
	ble.setReconnectTimeline('DE1');
	/** Connect attempts across every episode. */
	const attempts = () => recorder.timelines.reduce((n, t) => n + t.attempts, 0);
	return { ...fake, recorder, ble, attempts };
}

/** The whole fast burst plus its failed attempts — ends inside the lurk wait. */
const BURST_MS =
	Array.from({ length: RECONNECT_LADDER.maxAttempts }, (_, i) => reconnectDelayMs(i + 1)).reduce(
		(a, b) => a + b,
		0
	) +
	RECONNECT_LADDER.maxAttempts * FAILED_ATTEMPT_MS +
	1_000;

beforeEach(() => {
	vi.useFakeTimers();
});
afterEach(() => {
	vi.useRealTimers();
});

describe('BleDevice reconnect kick', () => {
	it('a kick cuts the lurk wait short and resets the ladder to the fast burst', async () => {
		const t = setup();
		t.drop();
		await vi.advanceTimersByTimeAsync(BURST_MS);
		expect(t.attempts()).toBe(RECONNECT_LADDER.maxAttempts);

		// 10 s into the 60 s lurk: kick → an attempt right now.
		await vi.advanceTimersByTimeAsync(10_000);
		expect(t.attempts()).toBe(RECONNECT_LADDER.maxAttempts);
		expect(t.ble.kick('foreground')).toBe('kicked');
		await vi.advanceTimersByTimeAsync(0);
		expect(t.attempts()).toBe(RECONNECT_LADDER.maxAttempts + 1);

		// It fails; the next try is 500 ms later, not 60 s.
		await vi.advanceTimersByTimeAsync(FAILED_ATTEMPT_MS + reconnectDelayMs(1) - 1);
		expect(t.attempts()).toBe(RECONNECT_LADDER.maxAttempts + 1);
		await vi.advanceTimersByTimeAsync(2);
		expect(t.attempts()).toBe(RECONNECT_LADDER.maxAttempts + 2);
		t.ble.disconnect();
	});

	it('a kicked attempt that succeeds recovers the link and records a foreground episode', async () => {
		const t = setup();
		const reconnected = vi.fn();
		t.ble.onReconnected(reconnected);
		t.drop();
		await vi.advanceTimersByTimeAsync(BURST_MS);
		t.script.ok = true;
		expect(t.ble.kick('foreground')).toBe('kicked');
		await vi.advanceTimersByTimeAsync(0);
		expect(t.ble.connectionState).toBe('connected');
		expect(reconnected).toHaveBeenCalledOnce();

		const [fg, drop] = t.recorder.timelines;
		expect(fg.trigger).toBe('foreground');
		expect(fg.outcome).toBe('READY');
		expect(fg.attempts).toBe(1);
		expect(drop.trigger).toBe('drop');
		expect(drop.outcome).toBe('superseded');
		expect(drop.failures).toBe(RECONNECT_LADDER.maxAttempts);
	});

	it('a kick while connected is a no-op', async () => {
		const t = setup();
		t.script.ok = true;
		await t.ble.connectGatt();
		expect(t.ble.kick('foreground')).toBe('ignored-connected');
		expect(t.gatt.connect).toHaveBeenCalledOnce();
	});

	it('rapid kicks are debounced', async () => {
		const t = setup();
		t.drop();
		await vi.advanceTimersByTimeAsync(BURST_MS);
		expect(t.ble.kick('foreground')).toBe('kicked');
		await vi.advanceTimersByTimeAsync(200);
		expect(t.ble.kick('foreground')).toBe('debounced');
		expect(t.ble.kick('user-retry')).toBe('debounced');
		await vi.advanceTimersByTimeAsync(KICK_DEBOUNCE_MS);
		expect(t.ble.kick('user-retry')).not.toBe('debounced');
		t.ble.disconnect();
	});

	it('a kick mid-attempt never starts a second attempt, but resets the burst', async () => {
		const t = setup();
		t.drop();
		await vi.advanceTimersByTimeAsync(BURST_MS);
		// Let the next lurk attempt start and hang inside gatt.connect().
		let release!: () => void;
		t.script.hang = new Promise<void>((r) => (release = r));
		await vi.advanceTimersByTimeAsync(RECONNECT_LADDER.lurkDelayMs);
		const calls = t.gatt.connect.mock.calls.length;
		const attempts = t.attempts();
		expect(t.ble.kick('foreground')).toBe('reset-pending');
		await vi.advanceTimersByTimeAsync(0);
		expect(t.gatt.connect.mock.calls.length).toBe(calls);

		// The attempt fails; the reset makes the next try 500 ms out, not 60 s.
		t.script.hang = null;
		release();
		await vi.advanceTimersByTimeAsync(FAILED_ATTEMPT_MS + reconnectDelayMs(1) + 1);
		expect(t.attempts()).toBe(attempts + 1);
		t.ble.disconnect();
	});

	it('a deliberate disconnect stays disconnected', async () => {
		const t = setup();
		t.drop();
		await vi.advanceTimersByTimeAsync(BURST_MS);
		t.ble.disconnect();
		const calls = t.gatt.connect.mock.calls.length;
		expect(t.ble.kick('foreground')).toBe('ignored-idle');
		await vi.advanceTimersByTimeAsync(10 * RECONNECT_LADDER.lurkDelayMs);
		expect(t.gatt.connect.mock.calls.length).toBe(calls);
		expect(t.recorder.timelines[0].outcome).toBe('cancelled');
	});

	it('a disconnect between connect retries starts no further connect (audit r10 L-1)', async () => {
		const t = setup();
		t.drop();
		// Into the first attempt: its gatt.connect() fails, then a 400 ms retry wait.
		await vi.advanceTimersByTimeAsync(reconnectDelayMs(1) + 100);
		expect(t.gatt.connect).toHaveBeenCalledTimes(1);
		t.ble.disconnect();
		expect(t.gatt.disconnect).toHaveBeenCalledTimes(1);
		// A replacement device on the same DE1 connects the shared GATT.
		t.script.ok = true;
		t.gatt.connected = true;
		await vi.advanceTimersByTimeAsync(10_000);
		expect(t.gatt.connect).toHaveBeenCalledTimes(1);
		expect(t.gatt.disconnect).toHaveBeenCalledTimes(1); // the shared link stays up
		expect(t.gatt.connected).toBe(true);
	});

	it('a disconnected device feeds nothing and never takes a shared GATT as its own (audit r11)', async () => {
		const t = setup();
		const sink = vi.fn();
		t.ble.setSink(sink);
		const notify = (t.ble as unknown as { onValueChanged(e: Event): void }).onValueChanged;
		const event = {
			target: { uuid: 'A00D', value: new DataView(new Uint8Array([1, 2]).buffer) }
		} as unknown as Event;
		notify(event);
		expect(sink).toHaveBeenCalledTimes(1);
		t.ble.disconnect();
		notify(event); // a link that connected anyway, or a shared characteristic
		expect(sink).toHaveBeenCalledTimes(1);
		// A replacement on the same DE1 connected the shared GATT.
		t.gatt.connected = true;
		await expect(t.ble.connectGatt()).rejects.toThrow('Device was disconnected');
		// Every public GATT operation refuses, and the sink can't be re-armed (audit r12).
		await expect(t.ble.readCharacteristic('a000', 'a00d')).rejects.toThrow('Device was disconnected');
		await expect(t.ble.write('a000', 'a002', new Uint8Array([1]))).rejects.toThrow('Device was disconnected');
		await expect(t.ble.startNotifications('a000', 'a00d')).rejects.toThrow('Device was disconnected');
		const late = vi.fn();
		t.ble.setSink(late);
		notify(event);
		expect(late).not.toHaveBeenCalled();
	});

	it('the first outage is announced even when a kick beats the first backoff', async () => {
		const t = setup();
		const announced = vi.fn();
		t.ble.onReconnectAttempt(announced);
		t.drop();
		expect(t.ble.kick('foreground')).toBe('kicked');
		await vi.advanceTimersByTimeAsync(0);
		expect(announced).toHaveBeenCalledWith(1);
		t.ble.disconnect();
	});
});

/**
 * A device that can watch advertisements (`watchAdvertisements` stops when its
 * signal aborts) and has one DE1 service, for the lurk-tier and replay tests.
 */
function watchingSetup() {
	const target = new EventTarget();
	const script = { ok: false };
	const characteristic = Object.assign(new EventTarget(), {
		uuid: 'a00d',
		startNotifications: vi.fn(async () => characteristic),
		writeValueWithResponse: vi.fn(async (_value: ArrayBuffer) => undefined)
	});
	const service = { getCharacteristic: vi.fn(async () => characteristic) };
	const gatt = {
		connected: false,
		connect: vi.fn(async () => {
			if (!script.ok) throw new Error('Connection attempt failed');
			gatt.connected = true;
			return gatt;
		}),
		// Like the browser: disconnecting a live link fires gattserverdisconnected.
		disconnect: vi.fn(() => {
			const wasConnected = gatt.connected;
			gatt.connected = false;
			if (wasConnected) target.dispatchEvent(new Event('gattserverdisconnected'));
		}),
		getPrimaryService: vi.fn(async () => service),
		getPrimaryServices: vi.fn(async () => [{ uuid: 'A000' }]),
		connectAndDiscover: undefined as ((services: string[]) => Promise<unknown>) | undefined
	};
	const device = Object.assign(target, {
		name: 'DE1',
		id: 'dev-1',
		gatt,
		watchingAdvertisements: false,
		watchAdvertisements: vi.fn(async (opts?: { signal?: AbortSignal }) => {
			device.watchingAdvertisements = true;
			opts?.signal?.addEventListener('abort', () => (device.watchingAdvertisements = false));
		})
	});
	const recorder = new ReconnectTimelineRecorder(
		() => Date.now(),
		() => 0
	);
	const ble = new BleDevice(device as unknown as BluetoothDevice, recorder, () => Date.now());
	return {
		device,
		gatt,
		script,
		ble,
		recorder,
		characteristic,
		service,
		drop: () => {
			gatt.connected = false;
			target.dispatchEvent(new Event('gattserverdisconnected'));
		},
		advertise: (rssi: number) =>
			target.dispatchEvent(Object.assign(new Event('advertisementreceived'), { rssi }))
	};
}

/** Connect calls one failed attempt makes (3 tries). */
const TRIES_PER_ATTEMPT = 3;
const FIRST_MISS_MS = reconnectDelayMs(1) + FAILED_ATTEMPT_MS;
const SECOND_ATTEMPT_MS = FIRST_MISS_MS + reconnectDelayMs(2);

describe('BleDevice advertisement watch', () => {
	it('a burst retry waits for an advertisement and reports its RSSI', async () => {
		const t = watchingSetup();
		const rssi = vi.fn();
		t.ble.onAdvertisement(rssi);
		t.drop();
		await vi.advanceTimersByTimeAsync(FIRST_MISS_MS);
		expect(t.device.watchAdvertisements).not.toHaveBeenCalled();
		expect(t.gatt.connect).toHaveBeenCalledTimes(TRIES_PER_ATTEMPT);
		await vi.advanceTimersByTimeAsync(reconnectDelayMs(2));
		expect(t.device.watchingAdvertisements).toBe(true);
		expect(t.gatt.connect).toHaveBeenCalledTimes(TRIES_PER_ATTEMPT);
		t.script.ok = true;
		t.advertise(-61);
		await vi.advanceTimersByTimeAsync(0);
		expect(rssi).toHaveBeenCalledWith(-61);
		expect(t.ble.connectionState).toBe('connected');
		expect(t.device.watchingAdvertisements).toBe(false);
		t.ble.disconnect();
	});

	it.each(['user-retry', 'foreground'] as const)('%s cuts the watch short and connects directly', async (trigger) => {
		const t = watchingSetup();
		t.drop();
		await vi.advanceTimersByTimeAsync(SECOND_ATTEMPT_MS);
		expect(t.device.watchingAdvertisements).toBe(true);
		t.script.ok = true;
		expect(t.ble.kick(trigger)).toBe('kicked');
		await vi.advanceTimersByTimeAsync(0);
		expect(t.ble.connectionState).toBe('connected');
		expect(t.gatt.connect).toHaveBeenCalledTimes(TRIES_PER_ATTEMPT + 1);
		expect(t.device.watchingAdvertisements).toBe(false);
		t.ble.disconnect();
	});

	it('skips GATT except on every fifth watched miss through the burst and the lurk tier', async () => {
		const t = watchingSetup();
		t.ble.setReconnectTimeline('DE1');
		const attempts = vi.fn();
		t.ble.onReconnectAttempt(attempts);
		t.drop();
		await vi.advanceTimersByTimeAsync(FIRST_MISS_MS);
		let connectCalls = TRIES_PER_ATTEMPT;
		for (let n = 2; n <= RECONNECT_LADDER.maxAttempts + RECONNECT_LADDER.blindEvery; n++) {
			await vi.advanceTimersByTimeAsync(reconnectDelayMs(n) + RECONNECT_LADDER.advertisementTimeoutMs);
			if ((n - 1) % RECONNECT_LADDER.blindEvery === 0) {
				await vi.advanceTimersByTimeAsync(FAILED_ATTEMPT_MS);
				connectCalls += TRIES_PER_ATTEMPT;
			}
			expect(t.gatt.connect).toHaveBeenCalledTimes(connectCalls);
			expect(attempts).toHaveBeenLastCalledWith(Math.min(n, RECONNECT_LADDER.maxAttempts));
			expect(t.recorder.timelines[0].failures).toBe(n);
			expect(t.device.watchingAdvertisements).toBe(false);
		}
		await vi.advanceTimersByTimeAsync(RECONNECT_LADDER.lurkDelayMs);
		t.script.ok = true;
		t.advertise(-61);
		await vi.advanceTimersByTimeAsync(0);
		expect(t.ble.connectionState).toBe('connected');
		t.ble.disconnect();
	});

	it('connects blind when watch startup fails', async () => {
		const t = watchingSetup();
		t.device.watchAdvertisements.mockRejectedValueOnce(new Error('Watch permission denied'));
		t.drop();
		await vi.advanceTimersByTimeAsync(FIRST_MISS_MS);
		t.script.ok = true;
		await vi.advanceTimersByTimeAsync(reconnectDelayMs(2));
		expect(t.gatt.connect).toHaveBeenCalledTimes(TRIES_PER_ATTEMPT + 1);
		expect(t.ble.connectionState).toBe('connected');
		t.ble.disconnect();
	});

	it('connects blind when the browser stops watching before the timeout', async () => {
		const t = watchingSetup();
		t.drop();
		await vi.advanceTimersByTimeAsync(SECOND_ATTEMPT_MS);
		expect(t.device.watchingAdvertisements).toBe(true);
		t.device.watchingAdvertisements = false;
		t.script.ok = true;
		await vi.advanceTimersByTimeAsync(RECONNECT_LADDER.advertisementTimeoutMs);
		expect(t.gatt.connect).toHaveBeenCalledTimes(TRIES_PER_ATTEMPT + 1);
		expect(t.ble.connectionState).toBe('connected');
		t.ble.disconnect();
	});

	it('a heard advertisement resets the miss count even if the connect fails', async () => {
		const t = watchingSetup();
		t.drop();
		await vi.advanceTimersByTimeAsync(FIRST_MISS_MS);
		for (let n = 2; n <= RECONNECT_LADDER.blindEvery; n++) {
			await vi.advanceTimersByTimeAsync(reconnectDelayMs(n) + RECONNECT_LADDER.advertisementTimeoutMs);
		}
		expect(t.gatt.connect).toHaveBeenCalledTimes(TRIES_PER_ATTEMPT);
		const nextAttempt = RECONNECT_LADDER.blindEvery + 1;
		await vi.advanceTimersByTimeAsync(reconnectDelayMs(nextAttempt));
		t.advertise(-61);
		await vi.advanceTimersByTimeAsync(FAILED_ATTEMPT_MS);
		expect(t.gatt.connect).toHaveBeenCalledTimes(2 * TRIES_PER_ATTEMPT);
		await vi.advanceTimersByTimeAsync(reconnectDelayMs(nextAttempt + 1) + RECONNECT_LADDER.advertisementTimeoutMs);
		expect(t.gatt.connect).toHaveBeenCalledTimes(2 * TRIES_PER_ATTEMPT);
		t.ble.disconnect();
	});

	it('a successful connect resets the miss count even if subscription replay fails', async () => {
		const t = watchingSetup();
		t.script.ok = true;
		await t.ble.connectGatt();
		await t.ble.startNotifications('a000', 'a00d');
		t.script.ok = false;
		t.drop();
		await vi.advanceTimersByTimeAsync(FIRST_MISS_MS);
		for (let n = 2; n <= RECONNECT_LADDER.blindEvery; n++) {
			await vi.advanceTimersByTimeAsync(reconnectDelayMs(n) + RECONNECT_LADDER.advertisementTimeoutMs);
		}
		t.device.watchAdvertisements.mockRejectedValueOnce(new Error('Watch permission denied'));
		t.characteristic.startNotifications.mockImplementationOnce(async () => {
			t.drop();
			throw new Error('Link dropped during replay');
		});
		t.script.ok = true;
		const nextAttempt = RECONNECT_LADDER.blindEvery + 1;
		await vi.advanceTimersByTimeAsync(reconnectDelayMs(nextAttempt));
		expect(t.gatt.connect).toHaveBeenCalledTimes(TRIES_PER_ATTEMPT + 2);
		expect(t.ble.connectionState).toBe('reconnecting');
		await vi.advanceTimersByTimeAsync(reconnectDelayMs(nextAttempt + 1) + RECONNECT_LADDER.advertisementTimeoutMs);
		expect(t.gatt.connect).toHaveBeenCalledTimes(TRIES_PER_ATTEMPT + 2);
		t.ble.disconnect();
	});

	it('disconnect cancels the watch and a later advertisement starts no connect', async () => {
		const t = watchingSetup();
		t.drop();
		await vi.advanceTimersByTimeAsync(SECOND_ATTEMPT_MS);
		const signal = t.device.watchAdvertisements.mock.calls[0][0]?.signal;
		expect(signal?.aborted).toBe(false);
		t.ble.disconnect();
		expect(signal?.aborted).toBe(true);
		t.script.ok = true;
		t.advertise(-61);
		await vi.advanceTimersByTimeAsync(RECONNECT_LADDER.advertisementTimeoutMs);
		expect(t.gatt.connect).toHaveBeenCalledTimes(TRIES_PER_ATTEMPT);
		expect(t.ble.connectionState).toBe('disconnected');
	});

	it('a watch that never settles times out and connects blind', async () => {
		const t = watchingSetup();
		t.device.watchAdvertisements.mockImplementation(() => new Promise(() => undefined));
		t.drop();
		await vi.advanceTimersByTimeAsync(SECOND_ATTEMPT_MS);
		t.script.ok = true;
		await vi.advanceTimersByTimeAsync(RECONNECT_LADDER.advertisementTimeoutMs);
		expect(t.device.watchAdvertisements.mock.calls[0][0]?.signal?.aborted).toBe(true);
		expect(t.gatt.connect).toHaveBeenCalledTimes(TRIES_PER_ATTEMPT + 1);
		expect(t.ble.connectionState).toBe('connected');
		t.ble.disconnect();
	});
});

describe('BleDevice reconnect discovery', () => {
	it("reconnects through Beacio's connectAndDiscover with the subscribed services", async () => {
		const t = watchingSetup();
		t.script.ok = true;
		await t.ble.connectGatt();
		await t.ble.startNotifications('a000', 'a00d');
		const fast = vi.fn(async () => {
			t.gatt.connected = true;
		});
		t.gatt.connectAndDiscover = fast;
		t.drop();
		await vi.advanceTimersByTimeAsync(reconnectDelayMs(1));
		expect(fast).toHaveBeenCalledWith(['a000']);
		expect(t.ble.connectionState).toBe('connected');
		expect(t.characteristic.startNotifications).toHaveBeenCalledTimes(2);
		t.ble.disconnect();
	});
});

describe('BleDevice shared connect gate', () => {
	it('gives DE1 priority and holds the gate through primary service discovery', async () => {
		const scale = watchingSetup();
		const de1 = watchingSetup();
		de1.ble.setConnectRole('de1');
		scale.script.ok = true;
		de1.script.ok = true;
		let finishConnect!: () => void;
		de1.gatt.connect.mockImplementationOnce(async () => {
			await new Promise<void>((resolve) => (finishConnect = resolve));
			de1.gatt.connected = true;
			return de1.gatt;
		});
		let finishDiscovery!: (services: { uuid: string }[]) => void;
		de1.gatt.getPrimaryServices.mockImplementationOnce(() => new Promise((resolve) => (finishDiscovery = resolve)));
		const scaleConnecting = scale.ble.connectGatt();
		const de1Connecting = de1.ble.connectGatt();
		await vi.advanceTimersByTimeAsync(0);
		expect(de1.gatt.connect).toHaveBeenCalledOnce();
		expect(scale.gatt.connect).not.toHaveBeenCalled();
		finishConnect();
		await vi.advanceTimersByTimeAsync(0);
		expect(de1.gatt.getPrimaryServices).toHaveBeenCalledOnce();
		expect(scale.gatt.connect).not.toHaveBeenCalled();
		finishDiscovery([{ uuid: 'A000' }]);
		await Promise.all([scaleConnecting, de1Connecting]);
		expect(await de1.ble.discoveredServiceUuids()).toEqual(['a000']);
		expect(scale.gatt.connect).toHaveBeenCalledOnce();
		de1.ble.disconnect();
		scale.ble.disconnect();
	});

	it('a device cancelled while queued never starts its GATT connect', async () => {
		const active = watchingSetup();
		active.script.ok = true;
		let finishDiscovery!: (services: { uuid: string }[]) => void;
		active.gatt.getPrimaryServices.mockImplementationOnce(() => new Promise((resolve) => (finishDiscovery = resolve)));
		const connecting = active.ble.connectGatt();
		await vi.advanceTimersByTimeAsync(0);
		const queued = watchingSetup();
		const cancelled = expect(queued.ble.connectGatt()).rejects.toThrow('Device was disconnected');
		await vi.advanceTimersByTimeAsync(0);
		queued.ble.disconnect();
		finishDiscovery([]);
		await Promise.all([connecting, cancelled]);
		expect(queued.gatt.connect).not.toHaveBeenCalled();
		active.ble.disconnect();
	});
});

/** #884, the rule of Android's LinkScheduler. */
describe('BleDevice connects while a shot runs', () => {
	afterEach(releaseAccessories);

	const accessory = () => {
		const t = watchingSetup();
		t.ble.setConnectRole('accessory');
		t.script.ok = true;
		return t;
	};

	it('an accessory waits for the shot to end, and never holds up the DE1 or the cup scale', async () => {
		holdAccessories(180_000);
		const grinder = accessory();
		const waiting = grinder.ble.connectGatt();
		await vi.advanceTimersByTimeAsync(60_000);
		expect(grinder.gatt.connect).not.toHaveBeenCalled();
		// Both connect at once, though the accessory asked first.
		const cup = watchingSetup();
		const de1 = watchingSetup();
		de1.ble.setConnectRole('de1');
		cup.script.ok = de1.script.ok = true;
		const both = Promise.all([cup.ble.connectGatt(), de1.ble.connectGatt()]);
		await vi.advanceTimersByTimeAsync(0);
		await both;
		expect(cup.ble.connectionState).toBe('connected');
		expect(de1.ble.connectionState).toBe('connected');
		expect(grinder.gatt.connect).not.toHaveBeenCalled();
		releaseAccessories();
		await waiting;
		expect(grinder.ble.connectionState).toBe('connected');
		for (const t of [grinder, cup, de1]) t.ble.disconnect();
	});

	it('the wait ends at its cap, even if the shot never does', async () => {
		holdAccessories(180_000);
		const grinder = accessory();
		const waiting = grinder.ble.connectGatt();
		await vi.advanceTimersByTimeAsync(179_999);
		expect(grinder.gatt.connect).not.toHaveBeenCalled();
		await vi.advanceTimersByTimeAsync(1);
		await waiting;
		expect(grinder.gatt.connect).toHaveBeenCalledOnce();
		grinder.ble.disconnect();
	});

	it('an accessory disconnected while it waits stops waiting at once', async () => {
		holdAccessories(180_000);
		const grinder = accessory();
		const cancelled = expect(grinder.ble.connectGatt()).rejects.toThrow('Device was disconnected');
		await vi.advanceTimersByTimeAsync(0);
		grinder.ble.disconnect();
		await cancelled;
		releaseAccessories();
		await vi.advanceTimersByTimeAsync(0);
		expect(grinder.gatt.connect).not.toHaveBeenCalled();
	});

	/** A connected device that drops during a shot, or just before it, and is back in reach by the second attempt. */
	async function dropMidShot(role: 'de1' | 'cup-scale' | 'accessory', before = false) {
		const t = watchingSetup();
		t.ble.setConnectRole(role);
		t.script.ok = true;
		await t.ble.connectGatt();
		t.gatt.connect.mockClear();
		if (!before) holdAccessories(180_000);
		// Out of reach for the first attempt, so the next one looks for it first.
		t.script.ok = false;
		t.drop();
		await vi.advanceTimersByTimeAsync(FIRST_MISS_MS);
		t.gatt.connect.mockClear();
		holdAccessories(180_000);
		t.script.ok = true;
		await vi.advanceTimersByTimeAsync(reconnectDelayMs(2));
		const watched = t.device.watchAdvertisements.mock.calls.length;
		t.advertise(-50);
		await vi.advanceTimersByTimeAsync(0);
		return { t, watched };
	}

	it.each(['de1', 'cup-scale'] as const)('the %s still looks and reconnects during a shot', async (role) => {
		const { t, watched } = await dropMidShot(role);
		expect(watched).toBe(1);
		expect(t.ble.connectionState).toBe('connected');
		t.ble.disconnect();
	});

	it.each([
		['during', false],
		['just before', true]
	])('an accessory that drops %s a shot neither looks nor connects until it ends, even when kicked', async (_when, before) => {
		const { t, watched } = await dropMidShot('accessory', before);
		expect(watched).toBe(0);
		await vi.advanceTimersByTimeAsync(30_000);
		t.ble.kick('user-retry');
		await vi.advanceTimersByTimeAsync(30_000);
		expect(t.gatt.connect).not.toHaveBeenCalled();
		expect(t.device.watchAdvertisements).not.toHaveBeenCalled();
		releaseAccessories();
		await vi.advanceTimersByTimeAsync(0);
		expect(t.ble.connectionState).toBe('connected');
		t.ble.disconnect();
	});

	it('an accessory waiting out a shot looks for its device once it ends', async () => {
		const { t } = await dropMidShot('accessory', true);
		await vi.advanceTimersByTimeAsync(60_000);
		releaseAccessories();
		await vi.advanceTimersByTimeAsync(0);
		expect(t.device.watchAdvertisements).toHaveBeenCalledOnce();
		t.advertise(-50);
		await vi.advanceTimersByTimeAsync(0);
		expect(t.ble.connectionState).toBe('connected');
		t.ble.disconnect();
	});
});

describe('BleDevice GATT time limits', () => {
	it('a hung connect is abandoned after the limit and not retried', async () => {
		const t = watchingSetup();
		t.gatt.connect.mockImplementation(() => new Promise(() => undefined));
		const result = t.ble.connectGatt().catch((e: unknown) => e);
		await vi.advanceTimersByTimeAsync(GATT_TIMEOUTS.connectMs);
		expect(await result).toBeInstanceOf(GattTimeoutError);
		expect(t.gatt.connect).toHaveBeenCalledOnce();
		expect(t.gatt.disconnect).toHaveBeenCalledOnce();
		expect(t.ble.connectionState).toBe('failed');
		t.ble.disconnect();
	});

	it('a hung service discovery drops its link and lets the next device connect', async () => {
		const t = watchingSetup();
		t.script.ok = true;
		t.ble.holdReconnect();
		t.gatt.getPrimaryServices.mockImplementationOnce(() => new Promise(() => undefined));
		const hung = expect(t.ble.connectGatt()).rejects.toBeInstanceOf(GattTimeoutError);
		await vi.advanceTimersByTimeAsync(0);
		expect(t.gatt.getPrimaryServices).toHaveBeenCalledOnce();
		const next = watchingSetup();
		next.script.ok = true;
		const connecting = next.ble.connectGatt();
		await vi.advanceTimersByTimeAsync(GATT_TIMEOUTS.operationMs);
		await Promise.all([hung, connecting]);
		expect(t.gatt.disconnect).toHaveBeenCalledOnce();
		expect(next.ble.connectionState).toBe('connected');
		t.ble.disconnect();
		next.ble.disconnect();
	});

	it("a cancelled attempt's late connect failure leaves the replacement link alone", async () => {
		const t = watchingSetup();
		let failConnect!: (error: Error) => void;
		t.gatt.connect.mockImplementationOnce(() => new Promise((_resolve, reject) => (failConnect = reject)));
		const hung = t.ble.connectGatt().catch((e: unknown) => e);
		await vi.advanceTimersByTimeAsync(0);
		// Cancel, then Reconnect at once: a new BleDevice on the same browser device.
		t.ble.disconnect();
		t.script.ok = true;
		const recorder = new ReconnectTimelineRecorder(
			() => Date.now(),
			() => 0
		);
		const next = new BleDevice(t.device as unknown as BluetoothDevice, recorder, () => Date.now());
		await next.connectGatt();
		const disconnects = t.gatt.disconnect.mock.calls.length;
		failConnect(new GattTimeoutError('late connect timeout'));
		await vi.advanceTimersByTimeAsync(GATT_TIMEOUTS.connectMs);
		expect(await hung).toMatchObject({ message: 'Device was disconnected' });
		expect(t.gatt.disconnect.mock.calls.length).toBe(disconnects);
		expect(t.gatt.connected).toBe(true);
		expect(next.connectionState).toBe('connected');
		next.disconnect();
	});

	it("a cancelled attempt's late discovery failure leaves the replacement link alone", async () => {
		const t = watchingSetup();
		t.script.ok = true;
		let failDiscovery!: (error: Error) => void;
		t.gatt.getPrimaryServices.mockImplementationOnce(() => new Promise((_resolve, reject) => (failDiscovery = reject)));
		const hung = t.ble.connectGatt().catch((e: unknown) => e);
		await vi.advanceTimersByTimeAsync(0);
		expect(t.gatt.getPrimaryServices).toHaveBeenCalledOnce();
		// Cancel, then Reconnect at once: a new BleDevice on the same browser device.
		t.ble.disconnect();
		const recorder = new ReconnectTimelineRecorder(
			() => Date.now(),
			() => 0
		);
		const next = new BleDevice(t.device as unknown as BluetoothDevice, recorder, () => Date.now());
		await next.connectGatt();
		const disconnects = t.gatt.disconnect.mock.calls.length;
		failDiscovery(new GattTimeoutError('late service discovery timeout'));
		await vi.advanceTimersByTimeAsync(GATT_TIMEOUTS.operationMs);
		expect(await hung).toMatchObject({ message: 'Device was disconnected' });
		expect(t.gatt.disconnect.mock.calls.length).toBe(disconnects);
		expect(t.gatt.connected).toBe(true);
		expect(next.connectionState).toBe('connected');
		next.disconnect();
	});

	it('a hung write frees the queue and drops the link into the reconnect loop', async () => {
		const t = watchingSetup();
		t.script.ok = true;
		await t.ble.connectGatt();
		t.characteristic.writeValueWithResponse.mockImplementationOnce(
			() => new Promise(() => undefined)
		);
		const hung = t.ble.write('a000', 'a00d', new Uint8Array([1])).catch((e: unknown) => e);
		const next = t.ble.write('a000', 'a00d', new Uint8Array([2])).catch((e: unknown) => e);
		await vi.advanceTimersByTimeAsync(GATT_TIMEOUTS.operationMs);
		expect(await hung).toBeInstanceOf(GattTimeoutError);
		expect(t.gatt.disconnect).toHaveBeenCalledOnce();
		expect(t.ble.connectionState).toBe('reconnecting');
		// The queued write ended with its link instead of waiting forever
		// behind the hung one.
		expect(await next).toBeInstanceOf(LinkEndedError);
		expect(t.characteristic.writeValueWithResponse).toHaveBeenCalledOnce();
		t.ble.disconnect();
	});

	it('an operation is timed from when it starts, not when it was queued', async () => {
		const t = watchingSetup();
		t.script.ok = true;
		await t.ble.connectGatt();
		let finishFirst!: () => void;
		t.characteristic.writeValueWithResponse.mockImplementationOnce(
			() => new Promise<undefined>((r) => (finishFirst = () => r(undefined)))
		);
		const first = t.ble.write('a000', 'a00d', new Uint8Array([1]));
		const second = t.ble.write('a000', 'a00d', new Uint8Array([2]));
		await vi.advanceTimersByTimeAsync(GATT_TIMEOUTS.operationMs - 1_000);
		finishFirst();
		await first;
		// The second write started ~9 s after it was queued; it still gets its full limit.
		await vi.advanceTimersByTimeAsync(0);
		await expect(second).resolves.toBeUndefined();
		expect(t.gatt.disconnect).not.toHaveBeenCalled();
		t.ble.disconnect();
	});
});

describe('BleDevice: an operation ends with the link it was asked for on', () => {
	const bytes = (t: ReturnType<typeof watchingSetup>) =>
		t.characteristic.writeValueWithResponse.mock.calls.map(([v]) => [...new Uint8Array(v)][0]);
	const outcome = (p: Promise<unknown>) => p.catch((e: unknown) => e);

	/** A device whose link came up and whose first write waits for `finish`. */
	async function busy() {
		const t = watchingSetup();
		t.script.ok = true;
		await t.ble.connectGatt();
		let finish!: () => void;
		t.characteristic.writeValueWithResponse.mockImplementationOnce(
			() => new Promise<undefined>((_, reject) => (finish = () => reject(new Error('GATT server disconnected'))))
		);
		const first = outcome(t.ble.write('a000', 'a00d', new Uint8Array([1])));
		await vi.advanceTimersByTimeAsync(0);
		return { ...t, first, finish: () => finish() };
	}

	async function reconnect(t: ReturnType<typeof watchingSetup>) {
		expect(t.ble.kick('foreground')).toBe('kicked');
		await vi.advanceTimersByTimeAsync(0);
		expect(t.ble.connectionState).toBe('connected');
	}

	it('what waits in the queue as the link drops never goes out on the next one', async () => {
		const t = await busy();
		const events: string[] = [];
		const waiting = [
			t.ble.write('a000', 'a00d', new Uint8Array([2])),
			t.ble.writeUrgent('a000', 'a00d', new Uint8Array([3]), () => true),
			t.ble.writeIf(
				'a000',
				'a00d',
				new Uint8Array([4]),
				() => (events.push('guard'), true),
				(ok) => events.push(`settled ${ok}`)
			),
			t.ble.readCharacteristic('a000', 'a00d'),
			t.ble.startNotifications('a000', 'a00d'),
			t.ble.getCharacteristic('a000', 'a00d')
		].map(outcome);
		t.drop();
		t.finish();
		await reconnect(t);
		for (const result of await Promise.all(waiting)) {
			expect(result).toBeInstanceOf(LinkEndedError);
			expect(result).toMatchObject({ mayHaveArrived: false });
		}
		expect(events).toEqual(['settled false']);
		expect(bytes(t)).toEqual([1]);

		await t.ble.write('a000', 'a00d', new Uint8Array([5]));
		expect(bytes(t)).toEqual([1, 5]);
		t.ble.disconnect();
	});

	it('one asked for with no link fails at once, before any reconnect', async () => {
		const t = watchingSetup();
		expect(await outcome(t.ble.write('a000', 'a00d', new Uint8Array([1])))).toBeInstanceOf(LinkEndedError);
		t.script.ok = true;
		await t.ble.connectGatt();
		t.drop();
		const settled = vi.fn();
		const asked = [
			t.ble.writeUrgent('a000', 'a00d', new Uint8Array([2]), () => true),
			t.ble.writeIf('a000', 'a00d', new Uint8Array([3]), () => true, settled)
		].map(outcome);
		for (const result of await Promise.all(asked)) expect(result).toBeInstanceOf(LinkEndedError);
		expect(settled.mock.calls).toEqual([[false]]);
		expect(t.gatt.connect).toHaveBeenCalledOnce();
		await reconnect(t);
		expect(bytes(t)).toEqual([]);
		t.ble.disconnect();
	});

	it("with no link it doesn't wait behind an operation that hangs either", async () => {
		const t = await busy();
		t.drop();
		const refused = vi.fn();
		t.ble.write('a000', 'a00d', new Uint8Array([2])).catch(refused);
		await vi.advanceTimersByTimeAsync(0);
		expect(refused).toHaveBeenCalledOnce();
		t.ble.disconnect();
	});

	it('a drop during the characteristic lookup ends the write, though the lookup answers', async () => {
		const t = watchingSetup();
		t.script.ok = true;
		await t.ble.connectGatt();
		let found!: () => void;
		t.service.getCharacteristic.mockImplementationOnce(
			() => new Promise((resolve) => (found = () => resolve(t.characteristic)))
		);
		const guard = vi.fn(() => true);
		const write = outcome(t.ble.writeIf('a000', 'a00d', new Uint8Array([1]), guard));
		await vi.advanceTimersByTimeAsync(0);
		t.drop();
		t.gatt.connected = true; // the browser shares one server: the next link is up
		found();
		expect(await write).toMatchObject({ name: 'LinkEndedError', mayHaveArrived: false });
		expect(guard).not.toHaveBeenCalled();
		expect(bytes(t)).toEqual([]);
		t.ble.disconnect();
	});

	/** A characteristic of its own, whose native calls wait to be answered. */
	function held() {
		const answers: (() => void)[] = [];
		const wait = () => new Promise<void>((resolve) => answers.push(resolve));
		const c = Object.assign(new EventTarget(), {
			uuid: 'a00d',
			writeValueWithResponse: vi.fn(wait),
			writeValueWithoutResponse: vi.fn(wait),
			startNotifications: vi.fn(() => wait().then(() => c))
		});
		return { c, answer: () => answers.splice(0).forEach((a) => a()) };
	}

	it.each<[string, (ble: BleDevice, settled: (ok: boolean) => void) => Promise<unknown>]>([
		['a write', (ble) => ble.write('a000', 'a00d', new Uint8Array([1]))],
		['one with no response', (ble) => ble.write('a000', 'a00d', new Uint8Array([1]), false)],
		['an urgent write', (ble) => ble.writeUrgent('a000', 'a00d', new Uint8Array([1]), () => true)],
		['a guarded write', (ble, settled) => ble.writeIf('a000', 'a00d', new Uint8Array([1]), () => true, settled)],
		['a subscription', (ble) => ble.startNotifications('a000', 'a00d')],
		['an optional one', (ble) => ble.startOptionalNotifications('a000', 'a00d', () => true)]
	])('%s under way ends as its link does, holds nothing up, and a late success is no result', async (what, ask) => {
		const t = watchingSetup();
		t.script.ok = true;
		await t.ble.connectGatt();
		const old = held();
		t.service.getCharacteristic.mockResolvedValueOnce(old.c as unknown as typeof t.characteristic);
		const settled = vi.fn();
		const heard = vi.fn();
		const asked = outcome(ask(t.ble, settled)).then(heard);
		await vi.advanceTimersByTimeAsync(0);
		t.drop();
		await vi.advanceTimersByTimeAsync(0);
		expect(heard.mock.calls).toEqual([[expect.any(LinkEndedError)]]);
		expect(heard.mock.calls[0][0].mayHaveArrived, 'the browser had it').toBe(!what.startsWith('a subs') && !what.startsWith('an opt'));
		await reconnect(t); // though the old link's operation still hangs
		// A subscription that didn't come up on its link isn't replayed.
		expect(t.characteristic.startNotifications).not.toHaveBeenCalled();

		const next = t.ble.write('a000', 'a00d', new Uint8Array([2]));
		old.answer();
		await next;
		await asked;
		expect(bytes(t)).toEqual([2]);
		expect(heard).toHaveBeenCalledOnce();
		expect(settled.mock.calls).toEqual(what === 'a guarded write' ? [[false]] : []);
		t.ble.disconnect();
	});

	it("a write that succeeds with GATT already down counts as none, though the browser hasn't told of the drop", async () => {
		const t = watchingSetup();
		t.script.ok = true;
		await t.ble.connectGatt();
		t.characteristic.writeValueWithResponse.mockImplementationOnce(async () => {
			t.gatt.connected = false;
			return undefined;
		});
		const settled = vi.fn();
		const write = outcome(t.ble.writeIf('a000', 'a00d', new Uint8Array([1]), () => true, settled));
		await vi.advanceTimersByTimeAsync(0);
		expect(await write).toBeInstanceOf(LinkEndedError);
		expect(settled.mock.calls).toEqual([[false]]);
		t.ble.disconnect();
	});

	it("a write the browser refuses for a drop it hasn't told of ends with the link, one it refuses on a live link doesn't", async () => {
		const t = watchingSetup();
		t.script.ok = true;
		await t.ble.connectGatt();
		const refuse = (connected: boolean) =>
			t.characteristic.writeValueWithResponse.mockImplementationOnce(async () => {
				t.gatt.connected = connected;
				throw new Error('refused');
			});
		refuse(true);
		expect(await outcome(t.ble.write('a000', 'a00d', new Uint8Array([1])))).not.toBeInstanceOf(LinkEndedError);
		refuse(false);
		expect(await outcome(t.ble.write('a000', 'a00d', new Uint8Array([1])))).toMatchObject({
			name: 'LinkEndedError',
			message: 'refused',
			mayHaveArrived: true
		});
		t.ble.disconnect();
	});

	it('a drop during the service lookup looks no characteristic up', async () => {
		const t = watchingSetup();
		t.script.ok = true;
		await t.ble.connectGatt();
		let found!: () => void;
		t.gatt.getPrimaryService.mockImplementationOnce(() => new Promise((r) => (found = () => r(t.service))));
		const write = outcome(t.ble.write('a000', 'a00d', new Uint8Array([1])));
		await vi.advanceTimersByTimeAsync(0);
		t.drop();
		await reconnect(t);
		found();
		await vi.advanceTimersByTimeAsync(0);
		expect(await write).toBeInstanceOf(LinkEndedError);
		expect(t.service.getCharacteristic).not.toHaveBeenCalled();
		t.ble.disconnect();
	});

	it("a reconnect's link begins as it connects: refused before, on it from then, a stop ahead of the replay", async () => {
		const t = watchingSetup();
		t.script.ok = true;
		await t.ble.connectGatt();
		await t.ble.startNotifications('a000', 'a00d');
		t.drop();
		let connect!: () => void;
		t.gatt.connect.mockImplementationOnce(
			() => new Promise((r) => (connect = () => ((t.gatt.connected = true), r(t.gatt))))
		);
		let discover!: () => void;
		t.gatt.getPrimaryServices.mockImplementationOnce(
			() => new Promise((r) => (discover = () => r([{ uuid: 'A000' }])))
		);
		expect(t.ble.kick('foreground')).toBe('kicked');
		await vi.advanceTimersByTimeAsync(0);
		expect(await outcome(t.ble.write('a000', 'a00d', new Uint8Array([1])))).toBeInstanceOf(LinkEndedError);
		connect();
		await vi.advanceTimersByTimeAsync(0);
		const order: string[] = [];
		t.characteristic.startNotifications.mockImplementationOnce(async () => (order.push('replay'), t.characteristic));
		const stop = t.ble.writeUrgent('a000', 'a00d', new Uint8Array([2]), () => (order.push('stop'), true));
		discover();
		await stop;
		await vi.advanceTimersByTimeAsync(0);
		expect(order).toEqual(['stop', 'replay']);
		expect(bytes(t)).toEqual([2]);
		expect(t.ble.connectionState).toBe('connected');
		t.ble.disconnect();
	});

	it("a link that drops as its last subscription is replayed isn't reported as connected", async () => {
		const t = watchingSetup();
		t.script.ok = true;
		await t.ble.connectGatt();
		await t.ble.startNotifications('a000', 'a00d');
		const reconnected = vi.fn();
		t.ble.onReconnected(reconnected);
		t.drop();
		t.characteristic.startNotifications.mockImplementationOnce(async () => {
			t.drop();
			return t.characteristic;
		});
		expect(t.ble.kick('foreground')).toBe('kicked');
		await vi.advanceTimersByTimeAsync(0);
		expect(t.ble.connectionState).toBe('reconnecting');
		expect(reconnected).not.toHaveBeenCalled();
		await vi.advanceTimersByTimeAsync(reconnectDelayMs(1));
		t.advertise(-50);
		await vi.advanceTimersByTimeAsync(0);
		expect(t.ble.connectionState).toBe('connected');
		expect(reconnected).toHaveBeenCalledOnce();
		t.ble.disconnect();
	});

	it('its end is told once, at once, whatever ended it, and not when only its setup is tried again', async () => {
		const t = watchingSetup();
		const ended = vi.fn();
		t.ble.onLinkEnded(ended);
		t.script.ok = true;
		await t.ble.connectGatt();
		await t.ble.startNotifications('a000', 'a00d');
		t.drop();
		expect(ended).toHaveBeenCalledTimes(1);
		// The replay fails with the link still up: the next attempt uses it.
		t.characteristic.startNotifications.mockRejectedValueOnce(new Error('GATT operation failed'));
		t.ble.kick('foreground');
		await vi.advanceTimersByTimeAsync(reconnectDelayMs(1));
		t.advertise(-50);
		await vi.advanceTimersByTimeAsync(0);
		expect(t.ble.connectionState).toBe('connected');
		expect(t.gatt.connect).toHaveBeenCalledTimes(2);
		expect(ended).toHaveBeenCalledTimes(1);
		// Before the browser tells of the drop, if it does so later.
		t.gatt.disconnect.mockImplementationOnce(() => undefined);
		t.ble.recycle();
		expect(ended).toHaveBeenCalledTimes(2);
		t.drop();
		expect(ended).toHaveBeenCalledTimes(2);
		await vi.advanceTimersByTimeAsync(KICK_DEBOUNCE_MS);
		expect(t.ble.connectionState).toBe('connected');
		t.ble.disconnect();
		t.ble.disconnect();
		expect(ended).toHaveBeenCalledTimes(3);
	});

	it.each(['the same object', 'an object of its own'])(
		'an ended link feeds nothing, and the next is heard once, with %s for the characteristic',
		async (which) => {
			const t = watchingSetup();
			const clock = vi.fn(() => 7);
			const ble = new BleDevice(t.device as unknown as BluetoothDevice, t.recorder, clock);
			const heard: number[][] = [];
			ble.setSink(({ data }) => heard.push([...data]));
			t.script.ok = true;
			await ble.connectGatt();
			await ble.startNotifications('a000', 'a00d');
			await ble.startNotifications('a000', 'a00d');
			const old = t.characteristic;
			const next = which === 'the same object' ? old : (held().c as unknown as typeof old);
			if (next !== old) next.startNotifications = vi.fn(async () => next);
			const send = (from: typeof old, ...payload: number[]) => {
				Object.assign(from, { value: new DataView(new Uint8Array(payload).buffer) });
				from.dispatchEvent(new Event('characteristicvaluechanged'));
			};
			send(old, 1, 2);
			const removed = vi.spyOn(old, 'removeEventListener');
			t.drop();
			expect(removed.mock.calls.map(([type]) => type)).toEqual(['characteristicvaluechanged', 'beacio:overflow']);
			clock.mockClear();
			send(old, 3);
			expect(clock).not.toHaveBeenCalled();
			t.service.getCharacteristic.mockResolvedValue(next);
			await vi.advanceTimersByTimeAsync(reconnectDelayMs(1));
			expect(ble.connectionState).toBe('connected');
			if (next !== old) send(old, 4);
			send(next, 5, 6);
			expect(heard).toEqual([
				[1, 2],
				[5, 6]
			]);
			ble.disconnect();
			t.ble.disconnect();
		}
	);

	it('an optional read that is never answered is given up, and the link stays', async () => {
		const t = watchingSetup();
		t.script.ok = true;
		await t.ble.connectGatt();
		Object.assign(t.characteristic, { readValue: vi.fn(() => new Promise<DataView>(() => undefined)) });
		const read = outcome(t.ble.readCharacteristic('a000', 'a00d', true));
		await vi.advanceTimersByTimeAsync(2_000);
		expect(await read).toBeInstanceOf(GattTimeoutError);
		expect(t.ble.connectionState).toBe('connected');
		await t.ble.write('a000', 'a00d', new Uint8Array([1]));
		t.ble.disconnect();
	});

	it("a read that answers after its link ended isn't reported", async () => {
		const t = watchingSetup();
		t.script.ok = true;
		await t.ble.connectGatt();
		let answer!: () => void;
		const readValue = vi.fn(() => new Promise<DataView>((r) => (answer = () => r(new DataView(new ArrayBuffer(1))))));
		Object.assign(t.characteristic, { readValue });
		const read = outcome(t.ble.readCharacteristic('a000', 'a00d'));
		await vi.advanceTimersByTimeAsync(0);
		t.drop();
		answer();
		expect(await read).toBeInstanceOf(LinkEndedError);
		t.ble.disconnect();
	});

	it('the next link looks its characteristics up afresh, and gets the same writes in the same order', async () => {
		const t = watchingSetup();
		t.script.ok = true;
		await t.ble.connectGatt();
		await t.ble.startNotifications('a000', 'a00d');
		const use = async () => {
			t.characteristic.writeValueWithResponse.mockClear();
			await Promise.all([
				t.ble.write('a000', 'a00d', new Uint8Array([1])),
				t.ble.write('a000', 'a00d', new Uint8Array([2])),
				t.ble.writeUrgent('a000', 'a00d', new Uint8Array([3]), () => true)
			]);
			return bytes(t);
		};
		expect(await use()).toEqual([3, 1, 2]);
		const lookups = t.service.getCharacteristic.mock.calls.length;
		t.drop();
		await reconnect(t);
		expect(t.service.getCharacteristic.mock.calls.length).toBe(lookups + 1);
		expect(await use()).toEqual([3, 1, 2]);
		t.ble.disconnect();
	});
});

describe('BleDevice optional subscriptions (#854)', () => {
	async function connected() {
		const t = watchingSetup();
		t.script.ok = true;
		await t.ble.connectGatt();
		return t;
	}

	it('one that never answers is given up: the link stays and the next write goes', async () => {
		const t = await connected();
		t.characteristic.startNotifications.mockImplementationOnce(() => new Promise(() => undefined));
		const hung = t.ble.startOptionalNotifications('a000', 'a013', () => true).catch((e: unknown) => e);
		const write = t.ble.write('a000', 'a00d', new Uint8Array([1]));
		await vi.advanceTimersByTimeAsync(GATT_TIMEOUTS.optionalMs);
		expect(await hung).toBeInstanceOf(GattTimeoutError);
		await write;
		expect(t.gatt.disconnect).not.toHaveBeenCalled();
		expect(t.ble.connectionState).toBe('connected');
		t.ble.disconnect();
	});

	it('one that worked is not replayed by a reconnect, which needs only the recorded ones', async () => {
		const t = await connected();
		await t.ble.startNotifications('a000', 'a00d');
		expect(await t.ble.startOptionalNotifications('a000', 'a013', () => true)).toBe(true);
		expect(t.characteristic.startNotifications).toHaveBeenCalledTimes(2);
		t.drop();
		await vi.advanceTimersByTimeAsync(reconnectDelayMs(1));
		expect(t.ble.connectionState).toBe('connected');
		expect(t.characteristic.startNotifications).toHaveBeenCalledTimes(3);
		t.ble.disconnect();
	});

	it('its guard is asked at its turn in the queue', async () => {
		const t = await connected();
		let idle = true;
		let finish!: () => void;
		t.characteristic.writeValueWithResponse.mockImplementationOnce(
			() => new Promise<undefined>((r) => (finish = () => r(undefined)))
		);
		const write = t.ble.write('a000', 'a00d', new Uint8Array([1]));
		const asked = t.ble.startOptionalNotifications('a000', 'a013', () => idle);
		await vi.advanceTimersByTimeAsync(0);
		idle = false;
		finish();
		await write;
		expect(await asked).toBe(false);
		expect(t.characteristic.startNotifications).not.toHaveBeenCalled();
		t.ble.disconnect();
	});
});

describe('BleDevice reconnect hold (hollow links, #167 follow-up)', () => {
	it('a drop while the owner holds the link starts no loop until release, then exactly one', async () => {
		const t = watchingSetup();
		t.script.ok = true;
		await t.ble.connectGatt();
		t.ble.holdReconnect();
		t.drop();
		expect(t.ble.connectionState).toBe('reconnecting');
		await vi.advanceTimersByTimeAsync(5_000);
		expect(t.gatt.connect).toHaveBeenCalledTimes(1); // only the first connect
		expect(t.ble.releaseReconnect(true)).toBe(false); // the link is gone
		await vi.advanceTimersByTimeAsync(reconnectDelayMs(1));
		expect(t.gatt.connect).toHaveBeenCalledTimes(2);
		expect(t.ble.connectionState).toBe('connected');
		t.ble.disconnect();
	});

	it("a read that times out mid-program drops the link but doesn't race the program with a loop", async () => {
		const t = watchingSetup();
		t.script.ok = true;
		await t.ble.connectGatt();
		t.ble.holdReconnect();
		t.characteristic.writeValueWithResponse.mockImplementationOnce(
			() => new Promise(() => undefined)
		);
		const hung = t.ble.write('a000', 'a00d', new Uint8Array([1])).catch((e: unknown) => e);
		await vi.advanceTimersByTimeAsync(GATT_TIMEOUTS.operationMs);
		expect(await hung).toBeInstanceOf(GattTimeoutError);
		expect(t.gatt.disconnect).toHaveBeenCalledOnce();
		await vi.advanceTimersByTimeAsync(5_000);
		expect(t.gatt.connect).toHaveBeenCalledTimes(1);
		t.ble.releaseReconnect(false);
		await vi.advanceTimersByTimeAsync(reconnectDelayMs(1));
		expect(t.gatt.connect).toHaveBeenCalledTimes(2);
		t.ble.disconnect();
	});

	it('a healthy release reports the link up and starts nothing', async () => {
		const t = watchingSetup();
		t.script.ok = true;
		await t.ble.connectGatt();
		t.ble.holdReconnect();
		expect(t.ble.releaseReconnect(true)).toBe(true);
		await vi.advanceTimersByTimeAsync(5_000);
		expect(t.gatt.connect).toHaveBeenCalledTimes(1);
		expect(t.ble.connectionState).toBe('connected');
		t.ble.disconnect();
	});

	it('a hollow first connect is handed to the loop from attempt 1', async () => {
		const t = watchingSetup();
		const attempts: number[] = [];
		t.ble.onReconnectAttempt((n) => attempts.push(n));
		t.script.ok = true;
		await t.ble.connectGatt();
		t.ble.holdReconnect();
		expect(t.ble.releaseReconnect(false)).toBe(false);
		expect(t.gatt.disconnect).toHaveBeenCalledOnce();
		await vi.advanceTimersByTimeAsync(reconnectDelayMs(1));
		expect(attempts).toEqual([1]);
		expect(t.gatt.connect).toHaveBeenCalledTimes(2);
		t.ble.disconnect();
	});

	it('a link that keeps coming up hollow keeps its place on the ladder and reaches the stuck-link hint', async () => {
		const t = setup();
		const attempts: number[] = [];
		t.ble.onReconnectAttempt((n) => attempts.push(n));
		// Every recovered link fails its re-seed: hold, then judge it hollow.
		t.ble.onReconnected(() => {
			t.ble.holdReconnect();
			void Promise.resolve().then(() => t.ble.releaseReconnect(false));
		});
		t.script.ok = true;
		await t.ble.connectGatt();
		t.drop();
		// attempt 1 after 500 ms, 2 after 1 s more, 3 after 2 s more …
		await vi.advanceTimersByTimeAsync(reconnectDelayMs(1));
		expect(attempts).toEqual([1]);
		await vi.advanceTimersByTimeAsync(reconnectDelayMs(2) - 1);
		expect(attempts).toEqual([1]); // backed off, not retried at once
		await vi.advanceTimersByTimeAsync(1);
		expect(attempts).toEqual([1, 2]);
		await vi.advanceTimersByTimeAsync(reconnectDelayMs(3));
		expect(attempts).toEqual([1, 2, 3]);
		// The manager's hint rule: attempt N means N-1 misses.
		expect(stuckLinkHint(true, attempts[attempts.length - 1] - 1)).not.toBeNull();
		expect(STUCK_LINK_MISSES).toBe(2);
		// … and the lurk tier after the burst, rather than attempt 1 forever.
		for (let n = 4; n <= RECONNECT_LADDER.maxAttempts; n++) {
			await vi.advanceTimersByTimeAsync(reconnectDelayMs(n));
		}
		expect(attempts[attempts.length - 1]).toBe(RECONNECT_LADDER.maxAttempts);
		t.ble.disconnect();
	});

	it('a kick still resets a hollow streak to the fast burst', async () => {
		const t = setup();
		const attempts: number[] = [];
		t.ble.onReconnectAttempt((n) => attempts.push(n));
		let hollow = true;
		t.ble.onReconnected(() => {
			t.ble.holdReconnect();
			void Promise.resolve().then(() => t.ble.releaseReconnect(!hollow));
		});
		t.script.ok = true;
		await t.ble.connectGatt();
		t.drop();
		await vi.advanceTimersByTimeAsync(reconnectDelayMs(1) + reconnectDelayMs(2));
		expect(attempts).toEqual([1, 2]);
		hollow = false;
		t.script.ok = false; // next attempt fails, so the loop sits in its backoff
		await vi.advanceTimersByTimeAsync(reconnectDelayMs(3) + FAILED_ATTEMPT_MS);
		expect(t.ble.kick('user-retry')).toBe('kicked');
		t.script.ok = true;
		await vi.advanceTimersByTimeAsync(0);
		expect(t.ble.connectionState).toBe('connected');
		t.ble.disconnect();
	});
});

describe('shared status lines', () => {
	it('format advertisements and dropped notifications the same for every device', () => {
		expect(advertisingStatus('DE1', -61)).toBe('DE1 is advertising (-61 dBm) — reconnecting');
		expect(advertisingStatus('Scale', null)).toBe('Scale is advertising — reconnecting');
		expect(
			droppedNotificationsStatus('DE1', '0000a00d-0000-1000-8000-00805f9b34fb', 1)
		).toBe('DE1: the browser dropped 1 notification (A00D)');
		expect(droppedNotificationsStatus('Scale', 'custom-uuid', 3)).toBe(
			'Scale: the browser dropped 3 notifications (custom-uuid)'
		);
	});
});

describe('isChooserCancelled', () => {
	it('is true only for a dismissed chooser', () => {
		const err = (name: string, message: string) => Object.assign(new Error(message), { name });
		expect(isChooserCancelled(err('NotFoundError', 'User cancelled the requestDevice() chooser.'))).toBe(true);
		expect(isChooserCancelled(err('NotFoundError', 'Bluetooth adapter not available.'))).toBe(false);
		expect(isChooserCancelled(err('NetworkError', 'cancelled'))).toBe(false);
		expect(isChooserCancelled(null)).toBe(false);
	});
});

describe('BleDevice notification overflow', () => {
	it('reports the first drop at once, then one summed report per window', async () => {
		const t = watchingSetup();
		const dropped = vi.fn();
		t.ble.onNotificationOverflow(dropped);
		const overflow = (t.ble as unknown as { onOverflow(e: Event): void }).onOverflow;
		const event = (evictedCount: number) =>
			({ target: { uuid: 'A00D' }, detail: { evictedCount } }) as unknown as Event;
		overflow(event(3));
		expect(dropped).toHaveBeenLastCalledWith('a00d', 3);
		overflow(event(2));
		overflow(event(4));
		expect(dropped).toHaveBeenCalledTimes(1);
		await vi.advanceTimersByTimeAsync(10_000);
		expect(dropped).toHaveBeenLastCalledWith('a00d', 6);
		expect(dropped).toHaveBeenCalledTimes(2);
	});
});

describe('abortableSleep', () => {
	it('resolves after the delay, or at once when aborted', async () => {
		const done = vi.fn();
		void abortableSleep(60_000, new AbortController().signal).then(done);
		await vi.advanceTimersByTimeAsync(59_999);
		expect(done).not.toHaveBeenCalled();
		await vi.advanceTimersByTimeAsync(1);
		expect(done).toHaveBeenCalledOnce();

		const abort = new AbortController();
		const early = vi.fn();
		void abortableSleep(60_000, abort.signal).then(early);
		abort.abort();
		await vi.advanceTimersByTimeAsync(0);
		expect(early).toHaveBeenCalledOnce();
	});
});

describe('BleDevice write and writeIf share one body (V3 #10)', () => {
	const bytes = (v: unknown) => Array.from(new Uint8Array(v as ArrayBuffer));

	it('writeIf resolves an uncached characteristic once and writes like write()', async () => {
		const t = watchingSetup();
		t.script.ok = true;
		await t.ble.connectGatt();
		const settled = vi.fn();
		await expect(t.ble.writeIf('a000', 'a00d', new Uint8Array([7, 8]), () => true, settled)).resolves.toBe(true);
		await t.ble.write('a000', 'a00d', new Uint8Array([9]));
		expect(settled).toHaveBeenCalledWith(true);
		const writes = t.characteristic.writeValueWithResponse.mock.calls.map((c) => bytes(c[0]));
		expect(writes).toEqual([[7, 8], [9]]);
		// Looked up by the first write, reused by the second.
		expect(t.gatt.getPrimaryService).toHaveBeenCalledOnce();
		t.ble.disconnect();
	});

	it('a refused guard sends nothing', async () => {
		const t = watchingSetup();
		t.script.ok = true;
		await t.ble.connectGatt();
		await expect(t.ble.writeIf('a000', 'a00d', new Uint8Array([1]), () => false)).resolves.toBe(false);
		expect(t.characteristic.writeValueWithResponse).not.toHaveBeenCalled();
		t.ble.disconnect();
	});

	it('the guard is the last thing before the write: a change during the lookup refuses it (#1295 review)', async () => {
		for (const urgent of [false, true]) {
			const t = watchingSetup();
			t.script.ok = true;
			await t.ble.connectGatt();
			// The first write of a link looks the characteristic up; the
			// DE1 reports a new state while it does.
			let stillAsleep = true;
			t.service.getCharacteristic.mockImplementationOnce(async () => {
				stillAsleep = false;
				return t.characteristic;
			});
			const settled = vi.fn();
			const written = urgent
				? t.ble.writeUrgent('a000', 'a00d', new Uint8Array([2]), () => stillAsleep)
				: t.ble.writeIf('a000', 'a00d', new Uint8Array([2]), () => stillAsleep, settled);
			await expect(written).resolves.toBe(false);
			expect(t.characteristic.writeValueWithResponse).not.toHaveBeenCalled();
			expect(settled).not.toHaveBeenCalled();
			t.ble.disconnect();
		}
	});

	it('writeUrgent says when the DE1 took the write, and only then (#864)', async () => {
		const t = watchingSetup();
		t.script.ok = true;
		await t.ble.connectGatt();
		const acknowledged = vi.fn();
		const stop = (guard = () => true) =>
			t.ble.writeUrgent('a000', 'a002', new Uint8Array([2]), guard, acknowledged).catch(() => 'failed');
		expect(await stop(() => false)).toBe(false);
		t.characteristic.writeValueWithResponse.mockImplementationOnce(() => Promise.reject(new Error('busy')));
		expect(await stop()).toBe('failed');
		expect(acknowledged).not.toHaveBeenCalled();
		let answer!: () => void;
		t.characteristic.writeValueWithResponse.mockImplementationOnce(() => new Promise<undefined>((r) => (answer = () => r(undefined))));
		const written = stop();
		await vi.advanceTimersByTimeAsync(80);
		expect(acknowledged).not.toHaveBeenCalled();
		const at = performance.now();
		answer();
		expect(await written).toBe(true);
		expect(acknowledged).toHaveBeenCalledExactlyOnceWith(at);
		t.ble.disconnect();
	});

	it("a stop's write that finishes after a drop and a reconnect isn't acknowledged on the new link", async () => {
		const t = watchingSetup();
		t.script.ok = true;
		await t.ble.connectGatt();
		const acknowledged = vi.fn();
		const stop = () =>
			t.ble
				.writeUrgent('a000', 'a002', new Uint8Array([2]), () => true, acknowledged)
				.catch((error: unknown) => error);
		let answer!: () => void;
		t.characteristic.writeValueWithResponse.mockImplementationOnce(() => new Promise<undefined>((r) => (answer = () => r(undefined))));
		const old = stop();
		await vi.advanceTimersByTimeAsync(0);
		t.drop();
		await vi.advanceTimersByTimeAsync(5_000);
		expect(t.ble.connectionState).toBe('connected');
		answer();
		await vi.advanceTimersByTimeAsync(0);
		expect(await old).toBeInstanceOf(LinkEndedError);
		expect(acknowledged).not.toHaveBeenCalled();
		expect(await stop()).toBe(true);
		expect(acknowledged).toHaveBeenCalledOnce();
		t.ble.disconnect();
	});

	it('writeIf is bounded like write(): a hung write times out, settles false and drops the link', async () => {
		const t = watchingSetup();
		t.script.ok = true;
		await t.ble.connectGatt();
		t.characteristic.writeValueWithResponse.mockImplementationOnce(() => new Promise(() => undefined));
		const settled = vi.fn();
		const hung = t.ble.writeIf('a000', 'a00d', new Uint8Array([1]), () => true, settled).catch((e: unknown) => e);
		await vi.advanceTimersByTimeAsync(GATT_TIMEOUTS.operationMs);
		expect(await hung).toBeInstanceOf(GattTimeoutError);
		expect(settled).toHaveBeenCalledWith(false);
		expect(t.ble.connectionState).toBe('reconnecting');
		t.ble.disconnect();
	});

	it('writeIf refuses a disconnected device like write()', async () => {
		const t = setup();
		t.ble.disconnect();
		const settled = vi.fn();
		await expect(t.ble.writeIf('a000', 'a002', new Uint8Array([1]), () => true, settled)).rejects.toThrow(
			'Device was disconnected'
		);
		expect(settled).toHaveBeenCalledWith(false);
	});
});
