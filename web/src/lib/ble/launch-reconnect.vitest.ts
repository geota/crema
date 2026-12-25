import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { initTestWasm } from '#lib/testing/test-init.js';
import { accessoryShotHoldMaxMs } from '#lib/wasm/de1_wasm.js';
import { releaseAccessories, shotHoldOver } from './connect-gate';
import {
	ADVERTISEMENT_TIMEOUT_MS,
	LAST_DEVICES_KEY,
	LaunchReconnect,
	SCALE_LAUNCH_RETRY_MS,
	forgetDevice,
	readLastDevices,
	rememberDevice,
	type DeviceKind
} from './launch-reconnect';

/** A permitted `BluetoothDevice` stand-in; `watch` adds `watchAdvertisements`. */
function fakeDevice(id: string, name: string | null, watch = false) {
	const target = new EventTarget() as EventTarget & {
		id: string;
		name: string | null;
		watchAdvertisements?: (opts?: { signal?: AbortSignal }) => Promise<void>;
		watchSignal?: AbortSignal;
	};
	target.id = id;
	target.name = name;
	if (watch) {
		target.watchAdvertisements = vi.fn(async (opts?: { signal?: AbortSignal }) => {
			target.watchSignal = opts?.signal;
		});
	}
	return target;
}

type FakeDevice = ReturnType<typeof fakeDevice>;

function fakeBluetooth(devices: FakeDevice[]): Bluetooth {
	return { getDevices: vi.fn(async () => devices) } as unknown as Bluetooth;
}

function advertise(device: FakeDevice): void {
	device.dispatchEvent(new Event('advertisementreceived'));
}

function runner(launch: LaunchReconnect, bluetooth: Bluetooth | undefined, timeoutMs?: number) {
	const connect = vi.fn(async (_kind: DeviceKind, _device: BluetoothDevice) => {});
	const done = launch.run({ bluetooth, isIdle: () => true, connect, timeoutMs });
	return { connect, done };
}

beforeEach(() => {
	localStorage.clear();
});

afterEach(() => {
	vi.useRealTimers();
});

describe('device memory', () => {
	it('remembers each connect under one versioned key', () => {
		rememberDevice('de1', { id: 'de1-id', name: 'DE1' });
		rememberDevice('scale', { id: 'sc-id', name: 'BOOKOO_SC' });
		rememberDevice('dose-scale', { id: 'dose-id', name: 'Skale' });
		expect(JSON.parse(localStorage.getItem(LAST_DEVICES_KEY)!)).toEqual({
			de1: { id: 'de1-id', name: 'DE1' },
			scale: { id: 'sc-id', name: 'BOOKOO_SC' },
			'dose-scale': { id: 'dose-id', name: 'Skale' },
			grinder: null,
			thermometer: null
		});
	});

	it('an entry saved before X11 with auto off still reads as remembered', () => {
		localStorage.setItem(
			LAST_DEVICES_KEY,
			JSON.stringify({ de1: { id: 'de1-id', name: 'DE1', auto: false }, scale: null, grinder: null })
		);
		expect(readLastDevices().de1).toEqual({ id: 'de1-id', name: 'DE1' });
	});

	it('reads a malformed entry as nothing remembered', () => {
		localStorage.setItem(LAST_DEVICES_KEY, JSON.stringify({ de1: { id: 3 }, scale: 'x' }));
		expect(readLastDevices()).toEqual({ de1: null, scale: null, 'dose-scale': null, grinder: null, thermometer: null });
	});
});

describe('LaunchReconnect', () => {
	it('unsupported (no navigator.bluetooth, or no getDevices) is a silent no-op', async () => {
		rememberDevice('de1', { id: 'de1-id', name: 'DE1' });
		const a = runner(new LaunchReconnect(), undefined);
		expect(await a.done).toEqual({
			de1: 'unsupported',
			scale: 'unsupported',
			'dose-scale': 'unsupported',
			grinder: 'unsupported',
			thermometer: 'unsupported'
		});
		const b = runner(new LaunchReconnect(), {} as Bluetooth);
		expect(await b.done).toEqual({
			de1: 'unsupported',
			scale: 'unsupported',
			'dose-scale': 'unsupported',
			grinder: 'unsupported',
			thermometer: 'unsupported'
		});
		expect(a.connect).not.toHaveBeenCalled();
		expect(b.connect).not.toHaveBeenCalled();
	});

	it('without watchAdvertisements: connects the remembered device directly', async () => {
		const de1 = fakeDevice('de1-id', 'DE1');
		const scale = fakeDevice('sc-id', 'BOOKOO_SC');
		rememberDevice('de1', { id: 'de1-id', name: 'DE1' });
		rememberDevice('scale', { id: 'sc-id', name: 'BOOKOO_SC' });
		const r = runner(new LaunchReconnect(), fakeBluetooth([scale, de1]));
		expect(await r.done).toEqual({
			de1: 'connecting',
			scale: 'connecting',
			'dose-scale': 'not-remembered',
			grinder: 'not-remembered',
			thermometer: 'not-remembered'
		});
		expect(r.connect).toHaveBeenCalledWith('de1', de1);
		expect(r.connect).toHaveBeenCalledWith('scale', scale);
	});

	it('falls back to the name when the id changed', async () => {
		const de1 = fakeDevice('new-id', 'DE1');
		rememberDevice('de1', { id: 'old-id', name: 'DE1' });
		const r = runner(new LaunchReconnect(), fakeBluetooth([de1]));
		expect((await r.done).de1).toBe('connecting');
		expect(r.connect).toHaveBeenCalledWith('de1', de1);
	});

	it.each(['scale', 'dose-scale'] as const)('never reconnects %s by the same name when the remembered ID is missing', async (role) => {
		rememberDevice(role, { id: 'old-id', name: 'BOOKOO_SC' });
		const r = runner(new LaunchReconnect(), fakeBluetooth([fakeDevice('new-id', 'BOOKOO_SC')]));
		expect((await r.done)[role]).toBe('not-found');
		expect(r.connect).not.toHaveBeenCalled();
	});

	it.each(['scale', 'dose-scale'] as const)('rechecks %s assignment after waiting for an advertisement', async (role) => {
		const old = fakeDevice('old-id', 'BOOKOO_SC', true);
		rememberDevice(role, { id: old.id, name: old.name });
		const r = runner(new LaunchReconnect(), fakeBluetooth([old]));
		await vi.waitFor(() => expect(old.watchAdvertisements).toHaveBeenCalled());
		rememberDevice(role, { id: 'replacement', name: old.name });
		advertise(old);
		expect((await r.done)[role]).toBe('aborted');
		expect(r.connect).not.toHaveBeenCalled();
	});

	it('rejects a stale remembered ID now owned by the other role', async () => {
		const old = fakeDevice('old-id', 'BOOKOO_SC', true);
		rememberDevice('scale', { id: old.id, name: old.name });
		const r = runner(new LaunchReconnect(), fakeBluetooth([old]));
		await vi.waitFor(() => expect(old.watchAdvertisements).toHaveBeenCalled());
		rememberDevice('dose-scale', { id: old.id, name: old.name });
		advertise(old);
		expect((await r.done).scale).toBe('aborted');
		expect(r.connect).not.toHaveBeenCalled();
	});

	it('nothing found (not permitted, nothing remembered) does nothing', async () => {
		rememberDevice('de1', { id: 'de1-id', name: 'DE1' });
		const r = runner(new LaunchReconnect(), fakeBluetooth([fakeDevice('other', 'Other')]));
		expect(await r.done).toEqual({
			de1: 'not-found',
			scale: 'not-remembered',
			'dose-scale': 'not-remembered',
			grinder: 'not-remembered',
			thermometer: 'not-remembered'
		});
		expect(r.connect).not.toHaveBeenCalled();
	});

	it('with watchAdvertisements: waits for the first advertisement, then connects', async () => {
		const de1 = fakeDevice('de1-id', 'DE1', true);
		rememberDevice('de1', { id: 'de1-id', name: 'DE1' });
		const launch = new LaunchReconnect();
		const r = runner(launch, fakeBluetooth([de1]));
		await vi.waitFor(() => expect(de1.watchAdvertisements).toHaveBeenCalled());
		expect(launch.isPending('de1')).toBe(true);
		expect(r.connect).not.toHaveBeenCalled();
		advertise(de1);
		expect((await r.done).de1).toBe('connecting');
		expect(r.connect).toHaveBeenCalledWith('de1', de1);
		// The watch is stopped once seen.
		expect(de1.watchSignal?.aborted).toBe(true);
		expect(launch.isPending('de1')).toBe(false);
	});

	it('with watchAdvertisements: gives up quietly after the timeout', async () => {
		vi.useFakeTimers();
		const de1 = fakeDevice('de1-id', 'DE1', true);
		rememberDevice('de1', { id: 'de1-id', name: 'DE1' });
		const r = runner(new LaunchReconnect(), fakeBluetooth([de1]), 30_000);
		await vi.waitFor(() => expect(de1.watchAdvertisements).toHaveBeenCalled());
		await vi.advanceTimersByTimeAsync(30_000);
		expect((await r.done).de1).toBe('not-found');
		advertise(de1);
		expect(r.connect).not.toHaveBeenCalled();
		expect(de1.watchSignal?.aborted).toBe(true);
	});

	it('a user action cancels the pending wait', async () => {
		const de1 = fakeDevice('de1-id', 'DE1', true);
		rememberDevice('de1', { id: 'de1-id', name: 'DE1' });
		const launch = new LaunchReconnect();
		const r = runner(launch, fakeBluetooth([de1]));
		await vi.waitFor(() => expect(launch.isPending('de1')).toBe(true));
		await vi.waitFor(() => expect(de1.watchAdvertisements).toHaveBeenCalled());
		launch.cancel('de1');
		expect((await r.done).de1).toBe('aborted');
		advertise(de1);
		expect(r.connect).not.toHaveBeenCalled();
	});

	it('an old entry with auto off reconnects at launch (X11)', async () => {
		const de1 = fakeDevice('de1-id', 'DE1');
		localStorage.setItem(
			LAST_DEVICES_KEY,
			JSON.stringify({ de1: { id: 'de1-id', name: 'DE1', auto: false }, scale: null, grinder: null })
		);
		const r = runner(new LaunchReconnect(), fakeBluetooth([de1]));
		expect((await r.done).de1).toBe('connecting');
		expect(r.connect).toHaveBeenCalledWith('de1', de1);
	});

	it('reconnects dose-scale after scale', async () => {
		const de1 = fakeDevice('de1-id', 'DE1');
		const scale = fakeDevice('sc-id', 'BOOKOO_SC', true);
		const dose = fakeDevice('dose-id', 'Skale');
		rememberDevice('de1', { id: 'de1-id', name: 'DE1' });
		rememberDevice('scale', { id: 'sc-id', name: 'BOOKOO_SC' });
		rememberDevice('dose-scale', { id: 'dose-id', name: 'Skale' });
		const order: DeviceKind[] = [];
		const done = new LaunchReconnect().run({
			bluetooth: fakeBluetooth([dose, scale, de1]),
			isIdle: () => true,
			connect: async (kind) => {
				order.push(kind);
			}
		});
		// The dose scale is found first, but waits for the cup scale's connect.
		await vi.waitFor(() => expect(scale.watchAdvertisements).toHaveBeenCalled());
		await new Promise((r) => setTimeout(r, 0));
		expect(order).toEqual(['de1']);
		advertise(scale);
		const outcome = await done;
		expect(order).toEqual(['de1', 'scale', 'dose-scale']);
		expect(outcome['dose-scale']).toBe('connecting');
	});

	it('the dose scale still reconnects when no cup scale is remembered', async () => {
		const dose = fakeDevice('dose-id', 'Skale');
		rememberDevice('dose-scale', { id: 'dose-id', name: 'Skale' });
		const r = runner(new LaunchReconnect(), fakeBluetooth([dose]));
		expect((await r.done)['dose-scale']).toBe('connecting');
		expect(r.connect).toHaveBeenCalledWith('dose-scale', dose);
	});

	it("the dose scale's advertisement wait gives up after 10 s", async () => {
		vi.useFakeTimers();
		const dose = fakeDevice('dose-id', 'Skale', true);
		rememberDevice('dose-scale', { id: 'dose-id', name: 'Skale' });
		const connect = vi.fn(async () => {});
		const done = new LaunchReconnect().run({
			bluetooth: fakeBluetooth([dose]),
			isIdle: () => true,
			connect
		});
		await vi.advanceTimersByTimeAsync(9_999);
		await vi.advanceTimersByTimeAsync(1);
		expect((await done)['dose-scale']).toBe('not-found');
		expect(connect).not.toHaveBeenCalled();
	});

	it('skips a device that is already connecting or connected', async () => {
		const de1 = fakeDevice('de1-id', 'DE1');
		rememberDevice('de1', { id: 'de1-id', name: 'DE1' });
		const connect = vi.fn(async () => {});
		await new LaunchReconnect().run({
			bluetooth: fakeBluetooth([de1]),
			isIdle: () => false,
			connect
		});
		expect(connect).not.toHaveBeenCalled();
	});
});

describe('CremaApp wiring', () => {
	// Imported lazily so the module-level tests above stay light.
	async function makeApp() {
		const { CremaApp } = await import('#lib/state/app.svelte.js');
		const { De1Manager, ScaleManager } = await import('#lib/ble/index.js');
		const spies = {
			de1Known: vi.spyOn(De1Manager.prototype, 'connectKnown').mockResolvedValue(),
			de1Connect: vi.spyOn(De1Manager.prototype, 'connect').mockResolvedValue(),
			de1Disconnect: vi.spyOn(De1Manager.prototype, 'disconnect').mockResolvedValue(),
			de1Identity: vi
				.spyOn(De1Manager.prototype, 'identity')
				.mockReturnValue({ id: 'de1-id', name: 'DE1' }),
			scaleKnown: vi.spyOn(ScaleManager.prototype, 'connectKnown').mockResolvedValue(),
			scaleDisconnect: vi.spyOn(ScaleManager.prototype, 'disconnect').mockResolvedValue()
		};
		// Every core call resolves to an empty output — none is exercised here.
		const core = new Proxy({}, { get: () => async () => ({}) });
		const app = new CremaApp(core as never, null);
		return { app, spies };
	}

	afterEach(() => {
		vi.restoreAllMocks();
	});

	it('remembers the DE1 when it reaches ready, and reconnects it next launch', async () => {
		const { app, spies } = await makeApp();
		const callbacks = (app as unknown as { de1: { callbacks: { onState(s: string): void } } }).de1
			.callbacks;
		callbacks.onState('ready');
		expect(readLastDevices().de1).toEqual({ id: 'de1-id', name: 'DE1' });
		// An unexpected drop leaves it remembered.
		callbacks.onState('reconnecting');
		callbacks.onState('disconnected');
		expect(readLastDevices().de1).toEqual({ id: 'de1-id', name: 'DE1' });
		const de1 = fakeDevice('de1-id', 'DE1');
		await app.reconnectLastOnLaunch(fakeBluetooth([de1]));
		expect(spies.de1Known).toHaveBeenCalledWith(de1);
	});

	it('after a Disconnect, nothing reconnects on its own this session (tab return, Bluetooth on)', async () => {
		rememberDevice('de1', { id: 'de1-id', name: 'DE1' });
		rememberDevice('scale', { id: 'sc-id', name: 'BOOKOO_SC' });
		const { app, spies } = await makeApp();
		await app.disconnectDe1();
		await app.disconnectScale();
		// Still remembered: Disconnect isn't Forget.
		expect(readLastDevices().de1).toEqual({ id: 'de1-id', name: 'DE1' });
		expect(readLastDevices().scale).toEqual({ id: 'sc-id', name: 'BOOKOO_SC' });
		// The in-session kicks run the same pass: they leave both alone.
		await app.reconnectLastOnLaunch(
			fakeBluetooth([fakeDevice('de1-id', 'DE1'), fakeDevice('sc-id', 'BOOKOO_SC')])
		);
		expect(spies.de1Known).not.toHaveBeenCalled();
		expect(spies.scaleKnown).not.toHaveBeenCalled();
	});

	it('dose-scale disconnect clears only its auto', async () => {
		rememberDevice('scale', { id: 'sc-id', name: 'BOOKOO_SC' });
		rememberDevice('dose-scale', { id: 'dose-id', name: 'Skale' });
		const { app, spies } = await makeApp();
		await app.disconnectDoseScale();
		// Still remembered: Disconnect isn't Forget.
		expect(readLastDevices()['dose-scale']).toEqual({ id: 'dose-id', name: 'Skale' });
		const scale = fakeDevice('sc-id', 'BOOKOO_SC');
		const dose = fakeDevice('dose-id', 'Skale');
		await app.reconnectLastOnLaunch(fakeBluetooth([scale, dose]));
		// The cup scale reconnects; the dose scale stays down this session.
		expect(spies.scaleKnown.mock.calls).toEqual([[scale]]);
	});

	it('a remembered dose scale reconnects into the dose role at launch', async () => {
		rememberDevice('scale', { id: 'sc-id', name: 'BOOKOO_SC' });
		rememberDevice('dose-scale', { id: 'dose-id', name: 'Skale' });
		const { app, spies } = await makeApp();
		const scale = fakeDevice('sc-id', 'BOOKOO_SC');
		const dose = fakeDevice('dose-id', 'Skale');
		await app.reconnectLastOnLaunch(fakeBluetooth([scale, dose]));
		const roles = spies.scaleKnown.mock.contexts.map((m) => (m as { role: string }).role);
		expect(spies.scaleKnown.mock.calls).toEqual([[scale], [dose]]);
		expect(roles).toEqual(['cup', 'dose']);
	});

	it('Disconnect, then a relaunch: the remembered devices reconnect (X11)', async () => {
		rememberDevice('de1', { id: 'de1-id', name: 'DE1' });
		rememberDevice('scale', { id: 'sc-id', name: 'BOOKOO_SC' });
		const first = await makeApp();
		await first.app.disconnectDe1();
		await first.app.disconnectScale();
		vi.restoreAllMocks();
		// A new app: the next launch.
		const { app, spies } = await makeApp();
		const de1 = fakeDevice('de1-id', 'DE1');
		const scale = fakeDevice('sc-id', 'BOOKOO_SC');
		await app.reconnectLastOnLaunch(fakeBluetooth([de1, scale]));
		expect(spies.de1Known).toHaveBeenCalledWith(de1);
		expect(spies.scaleKnown).toHaveBeenCalledWith(scale);
	});

	it('a remembered scale that was out of reach at launch is tried again a minute later', async () => {
		vi.useFakeTimers();
		rememberDevice('scale', { id: 'sc-id', name: 'BOOKOO_SC' });
		const { app, spies } = await makeApp();
		const scale = fakeDevice('sc-id', 'BOOKOO_SC', true);
		try {
			const first = app.reconnectLastOnLaunch(fakeBluetooth([scale]));
			await vi.advanceTimersByTimeAsync(ADVERTISEMENT_TIMEOUT_MS);
			await first;
			expect(spies.scaleKnown).not.toHaveBeenCalled();
			expect(scale.watchAdvertisements).toHaveBeenCalledOnce();
			// It used to get that one try; now the next pass starts after SCALE_LAUNCH_RETRY_MS.
			await vi.advanceTimersByTimeAsync(SCALE_LAUNCH_RETRY_MS);
			expect(scale.watchAdvertisements).toHaveBeenCalledTimes(2);
			advertise(scale);
			await vi.waitFor(() => expect(spies.scaleKnown).toHaveBeenCalledWith(scale));
		} finally {
			app.dispose();
		}
	});

	it('during a shot the cup scale keeps its retries, and the dose scale, grinder and thermometer wait', async () => {
		vi.useFakeTimers();
		rememberDevice('scale', { id: 'sc-id', name: 'BOOKOO_SC' });
		rememberDevice('dose-scale', { id: 'dose-id', name: 'Skale' });
		rememberDevice('grinder', { id: 'gr-id', name: 'Grinder' });
		rememberDevice('thermometer', { id: 'th-id', name: 'Thermometer' });
		await initTestWasm();
		expect(accessoryShotHoldMaxMs()).toBe(180_000);
		const { app } = await makeApp();
		const scale = fakeDevice('sc-id', 'BOOKOO_SC', true);
		const held = [fakeDevice('dose-id', 'Skale', true), fakeDevice('gr-id', 'Grinder', true), fakeDevice('th-id', 'Thermometer', true)];
		const inner = app as unknown as {
			applyCoreOutput(o: unknown): void;
			de1: { callbacks: { onState(s: string): void } };
		};
		const shot = (type: 'ShotStarted' | 'ShotCompleted') => inner.applyCoreOutput({ events: [{ type, content: {} }], commands: [] });
		let over = false;
		const waitForHold = () => void shotHoldOver(new AbortController().signal).then(() => (over = true));
		try {
			shot('ShotStarted');
			void app.reconnectLastOnLaunch(fakeBluetooth([scale, ...held]));
			await vi.advanceTimersByTimeAsync(ADVERTISEMENT_TIMEOUT_MS);
			expect(scale.watchAdvertisements).toHaveBeenCalledOnce();
			await vi.advanceTimersByTimeAsync(SCALE_LAUNCH_RETRY_MS);
			expect(scale.watchAdvertisements).toHaveBeenCalledTimes(2);
			for (const d of held) expect(d.watchAdvertisements).not.toHaveBeenCalled();
			shot('ShotCompleted');
			await vi.advanceTimersByTimeAsync(0);
			for (const d of held) expect(d.watchAdvertisements).toHaveBeenCalledOnce();
			// The DE1's link going ends the wait too, as on Android.
			shot('ShotStarted');
			waitForHold();
			await vi.advanceTimersByTimeAsync(0);
			expect(over).toBe(false);
			inner.de1.callbacks.onState('disconnected');
			await vi.advanceTimersByTimeAsync(0);
			expect(over).toBe(true);
		} finally {
			releaseAccessories();
			app.dispose();
		}
	});

	it('a Disconnect after the missed launch pass stops the retries', async () => {
		vi.useFakeTimers();
		rememberDevice('scale', { id: 'sc-id', name: 'BOOKOO_SC' });
		const { app, spies } = await makeApp();
		const scale = fakeDevice('sc-id', 'BOOKOO_SC', true);
		try {
			const first = app.reconnectLastOnLaunch(fakeBluetooth([scale]));
			await vi.advanceTimersByTimeAsync(ADVERTISEMENT_TIMEOUT_MS);
			await first;
			await app.disconnectScale();
			await vi.advanceTimersByTimeAsync(SCALE_LAUNCH_RETRY_MS);
			advertise(scale);
			await vi.advanceTimersByTimeAsync(ADVERTISEMENT_TIMEOUT_MS);
			expect(spies.scaleKnown).not.toHaveBeenCalled();
		} finally {
			app.dispose();
		}
	});

	it('dispose clears a pending scale retry', async () => {
		vi.useFakeTimers();
		rememberDevice('scale', { id: 'sc-id', name: 'BOOKOO_SC' });
		const { app } = await makeApp();
		const scale = fakeDevice('sc-id', 'BOOKOO_SC', true);
		const first = app.reconnectLastOnLaunch(fakeBluetooth([scale]));
		await vi.advanceTimersByTimeAsync(ADVERTISEMENT_TIMEOUT_MS);
		await first;
		app.dispose();
		await vi.advanceTimersByTimeAsync(SCALE_LAUNCH_RETRY_MS);
		expect(scale.watchAdvertisements).toHaveBeenCalledOnce();
	});

	it('a retry held back by the other role\'s chooser is not lost', async () => {
		vi.useFakeTimers();
		rememberDevice('scale', { id: 'sc-id', name: 'BOOKOO_SC' });
		const { app, spies } = await makeApp();
		const scale = fakeDevice('sc-id', 'BOOKOO_SC', true);
		try {
			const first = app.reconnectLastOnLaunch(fakeBluetooth([scale]));
			await vi.advanceTimersByTimeAsync(ADVERTISEMENT_TIMEOUT_MS);
			await first;
			// The dose scale's chooser is open when the retry comes due.
			app.scalePairing = { role: 'dose-scale', stage: 'choosing' };
			await vi.advanceTimersByTimeAsync(SCALE_LAUNCH_RETRY_MS);
			expect(scale.watchAdvertisements).toHaveBeenCalledOnce();
			app.scalePairing = null;
			await vi.advanceTimersByTimeAsync(SCALE_LAUNCH_RETRY_MS);
			expect(scale.watchAdvertisements).toHaveBeenCalledTimes(2);
			advertise(scale);
			await vi.waitFor(() => expect(spies.scaleKnown).toHaveBeenCalledWith(scale));
		} finally {
			app.dispose();
		}
	});

	it('dispose during a pass ends it and arms no retry', async () => {
		vi.useFakeTimers();
		rememberDevice('scale', { id: 'sc-id', name: 'BOOKOO_SC' });
		const { app, spies } = await makeApp();
		const scale = fakeDevice('sc-id', 'BOOKOO_SC', true);
		const pass = app.reconnectLastOnLaunch(fakeBluetooth([scale]));
		await vi.waitFor(() => expect(scale.watchAdvertisements).toHaveBeenCalledOnce());
		app.dispose();
		await vi.advanceTimersByTimeAsync(ADVERTISEMENT_TIMEOUT_MS);
		await pass;
		await vi.advanceTimersByTimeAsync(3 * SCALE_LAUNCH_RETRY_MS);
		advertise(scale);
		expect(scale.watchAdvertisements).toHaveBeenCalledOnce();
		expect(spies.scaleKnown).not.toHaveBeenCalled();
	});

	it('Cancel during the remembered-scale lookup ends the connect; a late answer starts nothing', async () => {
		rememberDevice('scale', { id: 'sc-id', name: 'BOOKOO_SC' });
		const { app, spies } = await makeApp();
		const scale = fakeDevice('sc-id', 'BOOKOO_SC');
		let answer: (devices: FakeDevice[]) => void = () => undefined;
		const bluetooth = {
			getDevices: vi.fn(() => new Promise<FakeDevice[]>((resolve) => (answer = resolve)))
		} as unknown as Bluetooth;
		Object.defineProperty(navigator, 'bluetooth', { value: bluetooth, configurable: true });
		try {
			const pending = app.connectScale();
			await vi.waitFor(() => expect(bluetooth.getDevices).toHaveBeenCalled());
			expect(app.scalePairing).toEqual({ role: 'scale', stage: 'connecting' });
			await app.disconnectScale();
			expect(app.scalePairing).toBeNull();
			answer([scale]);
			await pending;
			expect(spies.scaleKnown).not.toHaveBeenCalled();
			expect(app.scalePairing).toBeNull();
		} finally {
			Reflect.deleteProperty(navigator, 'bluetooth');
			app.dispose();
		}
	});

	it('a user Connect during the wait cancels it', async () => {
		rememberDevice('de1', { id: 'de1-id', name: 'DE1' });
		const { app, spies } = await makeApp();
		const de1 = fakeDevice('de1-id', 'DE1', true);
		const bluetooth = fakeBluetooth([de1]);
		// Connect checks the browser has Web Bluetooth before opening the chooser.
		Object.defineProperty(navigator, 'bluetooth', { value: bluetooth, configurable: true });
		try {
			const pending = app.reconnectLastOnLaunch(bluetooth);
			await vi.waitFor(() => expect(de1.watchAdvertisements).toHaveBeenCalled());
			await app.connectDe1();
			await pending;
			advertise(de1);
			expect(spies.de1Connect).toHaveBeenCalledOnce();
			expect(spies.de1Known).not.toHaveBeenCalled();
		} finally {
			Reflect.deleteProperty(navigator, 'bluetooth');
		}
	});

	it('a Connect the user abandoned is not undone by a tab-return kick (cohort review 06 #9)', async () => {
		rememberDevice('de1', { id: 'de1-id', name: 'DE1' });
		const { app, spies } = await makeApp();
		const de1 = fakeDevice('de1-id', 'DE1');
		const bluetooth = fakeBluetooth([de1]);
		Object.defineProperty(navigator, 'bluetooth', { value: bluetooth, configurable: true });
		try {
			const callbacks = (app as unknown as { de1: { callbacks: { onState(s: string): void } } })
				.de1.callbacks;
			// Connect tapped, chooser dismissed: the DE1 manager reports idle.
			await app.connectDe1();
			callbacks.onState('idle');
			app.kickReconnect('foreground');
			await new Promise((r) => setTimeout(r, 0));
			expect(spies.de1Known).not.toHaveBeenCalled();
			// A connect that reaches ready ends the take-over: kicks retry again.
			callbacks.onState('ready');
			callbacks.onState('disconnected');
			await app.reconnectLastOnLaunch(bluetooth);
			expect(spies.de1Known).toHaveBeenCalledWith(de1);
		} finally {
			Reflect.deleteProperty(navigator, 'bluetooth');
		}
	});

	it('Connect without Web Bluetooth is refused before the chooser', async () => {
		const { app, spies } = await makeApp();
		await app.connectDe1();
		await app.connectScale();
		expect(spies.de1Connect).not.toHaveBeenCalled();
	});

	it('a re-run replaces a pending wait (the page came back into view)', async () => {
		rememberDevice('de1', { id: 'de1-id', name: 'DE1' });
		const { app, spies } = await makeApp();
		const de1 = fakeDevice('de1-id', 'DE1', true);
		const first = app.reconnectLastOnLaunch(fakeBluetooth([de1]));
		await vi.waitFor(() => expect(de1.watchAdvertisements).toHaveBeenCalledOnce());
		const second = app.reconnectLastOnLaunch(fakeBluetooth([de1]));
		await first;
		await vi.waitFor(() => expect(de1.watchAdvertisements).toHaveBeenCalledTimes(2));
		advertise(de1);
		await second;
		expect(spies.de1Known).toHaveBeenCalledOnce();
	});

	it('is a no-op without getDevices', async () => {
		rememberDevice('de1', { id: 'de1-id', name: 'DE1' });
		const { app, spies } = await makeApp();
		await app.reconnectLastOnLaunch(undefined);
		await app.reconnectLastOnLaunch({} as Bluetooth);
		expect(spies.de1Known).not.toHaveBeenCalled();
	});

	it('a shot left open lets the machine go on Disconnect, or after the link is down 2 minutes', async () => {
		const tab = await import('#lib/restore/tab-safety.js');
		// A short grace stands in for the 2 minutes: fake timers would strand the app's own.
		tab.resetTabSafetyForTest(null, 30);
		const { app } = await makeApp();
		tab.shotStarted();
		await app.disconnectDe1();
		expect(tab.shotIsOpen()).toBe(false);

		const callbacks = (app as unknown as { de1: { callbacks: { onState(s: string): void } } }).de1
			.callbacks;
		tab.shotStarted();
		callbacks.onState('reconnecting');
		expect(tab.shotIsOpen()).toBe(true);
		await vi.waitFor(() => expect(tab.shotIsOpen()).toBe(false));
		tab.resetTabSafetyForTest();
	});
});

describe('forgetDevice', () => {
	it('drops the memory and revokes the live device', async () => {
		rememberDevice('de1', { id: 'de1-id', name: 'DE1' });
		const live = Object.assign(fakeDevice('de1-id', 'DE1'), { forget: vi.fn(async () => {}) });
		expect(await forgetDevice('de1', live as unknown as BluetoothDevice, undefined)).toBe(true);
		expect(live.forget).toHaveBeenCalledOnce();
		expect(readLastDevices().de1).toBeNull();
	});

	it('finds a disconnected device by its remembered id', async () => {
		rememberDevice('scale', { id: 'sc-id', name: 'BOOKOO_SC' });
		const other = Object.assign(fakeDevice('x', 'BOOKOO_SC'), { forget: vi.fn(async () => {}) });
		const mine = Object.assign(fakeDevice('sc-id', 'BOOKOO_SC'), { forget: vi.fn(async () => {}) });
		const bluetooth = {
			getDevices: vi.fn(async () => [other, mine])
		} as unknown as Bluetooth;
		expect(await forgetDevice('scale', null, bluetooth)).toBe(true);
		expect(mine.forget).toHaveBeenCalledOnce();
		expect(other.forget).not.toHaveBeenCalled();
	});

	it('still forgets the memory where the browser has no forget()', async () => {
		rememberDevice('de1', { id: 'de1-id', name: 'DE1' });
		expect(
			await forgetDevice('de1', fakeDevice('de1-id', 'DE1') as unknown as BluetoothDevice, undefined)
		).toBe(false);
		expect(readLastDevices().de1).toBeNull();
	});
});
