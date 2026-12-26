/**
 * The milk thermometer over Web Bluetooth and the Bengle's wired probe (#854;
 * milk-probes spec §3): a scripted fake thermometer drives the real
 * `CremaApp` → `ThermometerManager` → connect program → the real wasm core.
 *
 * The rule under test above all: until the person says yes (#857) a probe is
 * read and recorded, and never stops a steam or sets the Bengle's own target.
 */
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { Effect } from 'effect';
import { initTestWasm } from '#lib/testing/test-init.js';
import { GHC_INFO, mmrReply } from '#lib/testing/mmr-replies.js';
import { useCoreFakeTimers, useRealCoreTimers } from '#lib/testing/core-clock.js';
import { ThermometerLinkDeadReason, type CoreOutput, type CremaCore } from '#lib/core/index.js';
import type { CremaApp } from '#lib/state/app.svelte.js';
import type { UiSnapshot } from '#lib/state/ui-state.svelte.js';
import { getMilkProbeStore } from '#lib/steam/probe.svelte.js';
import { MILK_LEAD_KEY } from '#lib/state/milk-lead-store.js';
import * as cues from '#lib/brew/cues.js';
import type { BleDevice } from './transport';
import { readLastDevices, rememberDevice } from './launch-reconnect';
import { De1Manager } from './de1';
import { ThermometerManager } from './thermometer';

const DECENT = {
	name: 'Decent Temp',
	service: '0001c155-5f7c-ce0b-3342-a58cf0def2d9',
	notify: '0002c155-5f7c-ce0b-3342-a58cf0def2d9'
};
const MEATER = {
	name: 'MEATER',
	service: 'a75cc7fc-c956-488f-ac2a-2dbc08b63a04',
	battery: '2adb4877-68d8-4884-bd3c-d83853bf27b8'
};
const A013 = '0000a013-0000-1000-8000-00805f9b34fb';
const MACHINE_MODEL = 0x80000c;
const BENGLE = 128;
const CLASSIC = 1;
const TARGET_MILK_TEMP = 0x8038a8;

/** A Decent Temp reading: °C in hundredths, low byte first. */
function reading(c: number): Uint8Array {
	const data = new Uint8Array(2);
	new DataView(data.buffer).setInt16(0, Math.round(c * 100), true);
	return data;
}

/** A Bengle sample whose milk probe reads `c` (bytes 25–26, hundredths, high byte first). */
function bengleSample(c: number): Uint8Array {
	const data = new Uint8Array(28);
	new DataView(data.buffer).setUint16(25, Math.round(c * 100), false);
	return data;
}

/** A `BleDevice` stand-in plus the readings it sends. */
function fakeThermometer(kind: { name: string; service: string } = DECENT, id = 'thermometer-a') {
	const cbs: {
ended?: () => void;
		state?: (s: string) => void;
		attempt?: (n: number) => void;
		reconnected?: () => void;
	} = {};
	let sink: ((n: { characteristic: string; data: Uint8Array; atMs: number }) => void) | null = null;
	const device = {
		name: kind.name,
		id,
		device: { name: kind.name, id },
		disconnect: vi.fn(),
		setSink: (s: typeof sink) => (sink = s),
		setReconnectTimeline: () => undefined,
		setConnectRole: vi.fn(),
		onDisconnected: () => undefined,
		onStateChanged: (l: (s: string) => void) => (cbs.state = l),
		onLinkEnded: (l: () => void) => (cbs.ended = l),
		onReconnectAttempt: (l: (n: number) => void) => (cbs.attempt = l),
		onReconnected: (l: () => void) => (cbs.reconnected = l),
		connectGatt: async () => undefined,
		discoveredServiceUuids: async () => [kind.service],
		startNotifications: vi.fn(async (_service: string, _characteristic: string) => undefined),
		readCharacteristic: vi.fn(async (_service: string, _characteristic: string) => new Uint8Array([0x08, 0x00])),
		write: vi.fn(async () => undefined),
		kick: () => 'ignored-idle',
		recycle: vi.fn(() => {
			cbs.ended?.();
			cbs.state?.('reconnecting');
		})
	};
	return {
		device,
		send: (data: Uint8Array, atMs: number, characteristic = DECENT.notify) =>
			sink?.({ characteristic, data, atMs }),
		drop() {
			cbs.ended?.();
			cbs.state?.('reconnecting');
			cbs.attempt?.(1);
		},
		recover: () => cbs.reconnected?.()
	};
}

let writes: { target: string; data: Uint8Array }[];
/** The core's Stops that reached the DE1. */
let stops = 0;

beforeAll(initTestWasm);

beforeEach(() => {
	useCoreFakeTimers();
	localStorage.clear();
	writes = [];
	stops = 0;
	vi.spyOn(De1Manager.prototype, 'writeStop').mockImplementation(async (guard) => {
		if (!guard()) return false;
		stops += 1;
		return true;
	});
	vi.spyOn(De1Manager.prototype, 'writeCharacteristic').mockImplementation(
		async (target, data, guard, settled) => {
			if (guard && !guard()) return false;
			writes.push({ target, data: data.slice() });
			settled?.(true);
			return true;
		}
	);
});

afterEach(() => {
	vi.restoreAllMocks();
	useRealCoreTimers();
});

async function settle() {
	await vi.advanceTimersByTimeAsync(0);
}

const runtime = {
	runPromiseExit: (effect: Effect.Effect<unknown, unknown>) => Effect.runPromiseExit(effect),
	runPromise: async () => undefined,
	runFork: () => undefined
};

/** One core per module: leave it as a page load finds it. */
async function freshCore(core: CremaCore) {
	await core.disconnectThermometer();
	await core.reset();
}

async function harness() {
	const { loadCore } = await import('#lib/core/index.js');
	const { CremaApp } = await import('#lib/state/app.svelte.js');
	const core: CremaCore = await loadCore();
	await freshCore(core);
	// The bridge's panic-reset count, read by the app from its construction.
	let resets = 0;
	vi.spyOn(core, 'panicRecoveries').mockImplementation(() => resets);
	return drive(new CremaApp(core, runtime as never), core, () => (resets += 1));
}

/** Drive `app` on `core`; `panic` counts one more reset of the bridge's core. */
function drive(app: CremaApp, core: CremaCore, panic: () => void) {
	const internals = app as unknown as {
		thermometer: Pick<ThermometerManager, 'connect' | 'presumeDead' | 'heldForFirmwareFlash'> & {
			attach(d: BleDevice): Promise<void>;
		};
		de1: Pick<De1Manager, 'setFirmwareExclusive'> & {
			device: unknown;
			callbacks: { onState(s: string): void };
		};
		state: { current: UiSnapshot };
		applyCoreOutput(out: CoreOutput): void;
	};
	const apply = async (out: Promise<CoreOutput>) => {
		internals.applyCoreOutput(await out);
		await settle();
	};
	return {
		app,
		core,
		internals,
		apply,
		ui: () => internals.state.current,
		log: () => internals.state.current.eventLog.map((l) => l.text).join('\n'),
		tick: (nowMs: number) => apply(core.onTick(nowMs)),
		/** The bridge reset its core after a panic. */
		async coreReset() {
			panic();
			internals.applyCoreOutput({ events: [], commands: [] });
			await settle();
		},
		async attach(t = fakeThermometer()) {
			await internals.thermometer.attach(t.device as unknown as BleDevice);
			await settle();
			return t;
		},
		/** An idle DE1 with no GHC, linked: the app may stop its steam. */
		async machine(model: number) {
			internals.de1.callbacks.onState('ready');
			await apply(core.onNotification('De1State', new Uint8Array([2, 0]), performance.now()));
			await apply(core.onNotification('De1MmrRead', mmrReply(MACHINE_MODEL, model), performance.now()));
			// A Bengle answers the read-back of its cleared target.
			if (model === BENGLE) {
				await apply(core.onNotification('De1MmrRead', mmrReply(TARGET_MILK_TEMP, 0), performance.now()));
			}
			await apply(core.onNotification('De1MmrRead', mmrReply(GHC_INFO, 0), performance.now()));
			await vi.advanceTimersByTimeAsync(5_000);
		},
		/** A steam under way: milk heats from 5 °C to 75 °C in 35 s. */
		async steam(feed: (c: number, atMs: number) => Promise<void>) {
			await apply(core.onNotification('De1State', new Uint8Array([5, 7]), performance.now()));
			for (let c = 5; c <= 75; c += 1) {
				await feed(c, performance.now());
				await vi.advanceTimersByTimeAsync(500);
			}
		}
	};
}
type Harness = Awaited<ReturnType<typeof harness>>;

/** The `TargetMilkTemp` values written, in order. */
const milkTargets = () =>
	writes
		.filter((w) => w.target === 'De1MmrWrite')
		.filter((w) => ((w.data[1] << 16) | (w.data[2] << 8) | w.data[3]) === TARGET_MILK_TEMP)
		.map((w) => new DataView(w.data.buffer).getUint32(4, true));

const overBle = async (t: Harness) => {
	const probe = await t.attach();
	return async (c: number, atMs: number) => {
		probe.send(reading(c), atMs);
		await settle();
	};
};
const overTheWire = async (t: Harness) => {
	const feed = (c: number, atMs: number) =>
		t.apply(t.core.onNotification('De1BengleSample', bengleSample(c), atMs));
	// Plugged in while idle: the Bengle is told its target only then.
	await feed(5, performance.now());
	await vi.advanceTimersByTimeAsync(500);
	return feed;
};

describe('a milk probe never stops a steam before a yes (#857)', () => {
	for (const [name, model, probe, onConnect] of [
		['a BLE thermometer', CLASSIC, overBle, []],
		// An old target in the Bengle is cleared as it connects (#852).
		["the Bengle's wired probe", BENGLE, overTheWire, [0]]
	] as const) {
		const readsAndStopsNothing = async (t: Harness) => {
			await t.machine(model);
			await t.steam(await probe(t));
			expect(t.ui().milkProbe?.milkC).toBeGreaterThan(70);
			expect(stops).toBe(0);
			expect(writes.filter((w) => w.target === 'De1RequestedState')).toEqual([]);
			expect(milkTargets()).toEqual(onConnect);
		};

		it(`${name}: milk past 60 °C is read and sends no stop, from the production boot`, async () => {
			await freshCore(await (await import('#lib/core/index.js')).loadCore());
			const { createCremaApp } = await import('#lib/state/app.svelte.js');
			const { loadCore } = await import('#lib/core/index.js');
			const app = await createCremaApp(runtime as never);
			try {
				await readsAndStopsNothing(drive(app, await loadCore(), () => undefined));
			} finally {
				app.dispose();
			}
		});

		it(`${name}: none after a disconnect either, whatever the target was`, async () => {
			const t = await harness();
			await t.core.setMilkStopTarget(60);
			await t.core.reset();
			await readsAndStopsNothing(t);
		});

		it(`${name}: the same steam does stop once a target is set (the control)`, async () => {
			const t = await harness();
			await t.machine(model);
			await t.apply(t.core.setMilkStopTarget(60));
			await t.steam(await probe(t));
			expect(stops).toBeGreaterThan(0);
			expect(milkTargets()).toEqual(model === BENGLE ? [0, 600] : []);
		});
	}

	it('the steam is recorded with what the milk read', async () => {
		const t = await harness();
		await t.machine(CLASSIC);
		await t.steam(await overBle(t));
		await t.apply(t.core.onNotification('De1State', new Uint8Array([2, 0]), performance.now()));
		for (let i = 0; i < 40; i++) {
			await vi.advanceTimersByTimeAsync(500);
			await t.tick(performance.now());
		}
		expect(t.log()).toMatch(/Steam ended \(.+\): milk 7\d\.\d °C at the stop/);
	});
});

describe('the answer, on the Steam card (#857)', () => {
	const answer = getMilkProbeStore();
	afterEach(() => answer.allow(false));
	const answered = async (yes: boolean) => {
		const t = await harness();
		answer.allow(yes);
		t.app.startMilkProbe();
		await t.machine(CLASSIC);
		return t;
	};

	it('a yes stops the steam at Stop at; a no leaves it to the timer', async () => {
		const yes = await answered(true);
		await yes.steam(await overBle(yes));
		expect(stops).toBeGreaterThan(0);
		stops = 0;
		const no = await answered(false);
		await no.steam(await overBle(no));
		expect(stops).toBe(0);
	});
	it('a yes outlives a DE1 reconnect that reset the core, and a panic', async () => {
		const t = await answered(true);
		await t.core.reset();
		t.internals.de1.callbacks.onState('disconnected');
		await t.machine(CLASSIC);
		await t.steam(await overBle(t));
		expect(stops).toBeGreaterThan(0);
		const set = vi.spyOn(t.core, 'setMilkStopTarget');
		await t.coreReset();
		expect(set).toHaveBeenCalledWith(60);
	});
	it('taking it back during a steam leaves that steam to the timer', async () => {
		const t = await answered(true);
		const feed = await overBle(t);
		await t.steam(async (c, at) => {
			if (c === 40) answer.allow(false);
			await feed(c, at);
		});
		expect(stops).toBe(0);
	});
	it('chimes once on "Stop now"', async () => {
		const cue = vi.spyOn(cues, 'playBrewCue').mockImplementation(() => undefined);
		const t = await answered(true);
		await t.apply(t.core.onNotification('De1MmrRead', mmrReply(GHC_INFO, 3), performance.now()));
		await t.steam(await overBle(t));
		expect(t.ui().milkProbe?.status).toBe('StopNow');
		expect(stops).toBe(0);
		expect(cue.mock.calls).toEqual([['boundary']]);
	});
});

describe("the Bengle's own sample (0xA013)", () => {
	/** A ready, idle DE1 whose optional subscribe is `answer`, refused when its guard says so. */
	async function linked(t: Harness, answer: () => Promise<boolean> = async () => true) {
		const asked: string[] = [];
		t.internals.de1.device = {
			startNotifications: vi.fn(async () => expect.unreachable('never as a required subscription')),
			startOptionalNotifications: async (_service: string, characteristic: string, guard: () => boolean) => {
				if (!guard()) return false;
				asked.push(characteristic);
				return answer();
			}
		};
		t.internals.de1.callbacks.onState('ready');
		await machineState(t, 2);
		return asked;
	}
	const machineState = (t: Harness, state: number) =>
		t.apply(t.core.onNotification('De1State', new Uint8Array([state, 0]), performance.now()));
	const model = (t: Harness, value: number) =>
		t.apply(t.core.onNotification('De1MmrRead', mmrReply(MACHINE_MODEL, value), performance.now()));

	it('is subscribed once on a link, when a Bengle says so', async () => {
		const t = await harness();
		const asked = await linked(t);
		await model(t, BENGLE);
		await model(t, BENGLE);
		await machineState(t, 0);
		await machineState(t, 2);
		expect(asked).toEqual([A013]);
	});

	it('is never asked of a classic DE1', async () => {
		const t = await harness();
		const asked = await linked(t);
		await model(t, CLASSIC);
		expect(asked).toEqual([]);
	});

	it('waits for the machine to be idle', async () => {
		const t = await harness();
		const asked = await linked(t);
		await machineState(t, 5);
		await model(t, BENGLE);
		expect(asked).toEqual([]);
		await machineState(t, 2);
		expect(asked).toEqual([A013]);
	});

	it('waits out a firmware flash', async () => {
		const t = await harness();
		const asked = await linked(t);
		t.internals.de1.setFirmwareExclusive(true);
		await model(t, BENGLE);
		expect(asked).toEqual([]);
	});

	it('a failed subscribe is logged and leaves the link ready; it is not tried again on that link', async () => {
		const t = await harness();
		let tries = 0;
		await linked(t, async () => {
			tries += 1;
			throw new Error('not supported');
		});
		await model(t, BENGLE);
		expect(t.log()).toContain('A013 subscribe failed');
		expect(t.ui().de1State).toBe('ready');
		await model(t, BENGLE);
		expect(tries).toBe(1);
	});
});

describe('the milk thermometer over Web Bluetooth', () => {
	it('subscribes, is ready on the first reading, is remembered, and is never written to', async () => {
		const t = await harness();
		const probe = await t.attach();
		expect(probe.device.startNotifications.mock.calls).toEqual([[DECENT.service, DECENT.notify]]);
		expect(t.ui().thermometer).toEqual({ state: 'subscribing', model: 'decent-temp', problem: null });
		probe.send(reading(5), performance.now());
		probe.send(reading(5), performance.now() + 500);
		await settle();
		expect(t.ui().thermometer.state).toBe('ready');
		expect(t.ui().milkProbe?.milkC).toBe(5);
		expect(readLastDevices().thermometer).toEqual({ id: 'thermometer-a', name: 'Decent Temp' });
		expect(probe.device.write).not.toHaveBeenCalled();
	});

	it("reads and follows a MEATER's battery; one that fails costs nothing", async () => {
		const t = await harness();
		const fed = vi.spyOn(t.core, 'onNotification');
		const ok = await t.attach(fakeThermometer(MEATER));
		expect(fed).toHaveBeenCalledWith('ThermometerBattery', new Uint8Array([0x08, 0x00]), expect.any(Number));
		expect(ok.device.startNotifications).toHaveBeenLastCalledWith(MEATER.service, MEATER.battery);

		const bad = fakeThermometer(MEATER, 'thermometer-b');
		bad.device.readCharacteristic.mockRejectedValue(new Error('no battery'));
		await t.attach(bad);
		expect(t.ui().thermometer).toMatchObject({ state: 'subscribing', problem: null });
		expect(t.log()).toContain('Thermometer battery not read');
	});

	it('a device Crema knows no thermometer by fails the connect', async () => {
		const t = await harness();
		const probe = await t.attach(fakeThermometer({ name: 'Decent Temp', service: 'feed' }));
		expect(t.ui().thermometer).toMatchObject({ state: 'failed', problem: { kind: 'failed' } });
		expect(probe.device.disconnect).toHaveBeenCalled();
	});

	it('a drop takes the reading away, and the reconnect needs a reading to be ready', async () => {
		const t = await harness();
		const probe = await t.attach();
		probe.send(reading(40), performance.now());
		probe.send(reading(40), performance.now() + 500);
		await settle();
		expect(t.ui().milkProbe?.milkC).toBe(40);
		probe.drop();
		await settle();
		expect(t.ui().thermometer.state).toBe('reconnecting');
		expect(t.ui().milkProbe?.milkC ?? null).toBeNull();
		probe.recover();
		await settle();
		expect(t.ui().thermometer.state).toBe('subscribing');
		// The transport replays the subscription: the program doesn't repeat it.
		expect(probe.device.startNotifications).toHaveBeenCalledOnce();
		probe.send(reading(41), performance.now());
		probe.send(reading(41), performance.now() + 500);
		await settle();
		expect(t.ui().thermometer.state).toBe('ready');
		expect(t.ui().milkProbe?.milkC).toBe(41);
	});

	it("one that never sends gives up: it didn't answer", async () => {
		const t = await harness();
		const probe = await t.attach();
		await t.tick(performance.now() + 6_000);
		expect(t.ui().thermometer).toMatchObject({ state: 'failed', problem: { kind: 'no-answer' } });
		expect(probe.device.disconnect).toHaveBeenCalled();
	});

	it('a silent link is recycled; after 3 reconnects with no reading it stops, for this session', async () => {
		const t = await harness();
		const probe = await t.attach();
		probe.send(reading(20), performance.now());
		await settle();
		await t.tick(performance.now() + 6_000);
		expect(probe.device.recycle).toHaveBeenCalledOnce();
		expect(t.ui().thermometer.state).toBe('reconnecting');
		for (let i = 0; i < 3; i++) {
			probe.recover();
			await settle();
			t.internals.thermometer.presumeDead(probe.device.id, ThermometerLinkDeadReason.NoFirstReading);
		}
		expect(t.ui().thermometer).toMatchObject({ state: 'failed', problem: { kind: 'no-data' } });
		expect(await wouldReconnect(t)).toBe(false);
	});

	it("a replaced thermometer's dead link drops nothing (#1095)", async () => {
		const t = await harness();
		const first = await t.attach();
		first.send(reading(20), performance.now());
		await settle();
		const dead = await t.core.onTick(performance.now() + 6_000);
		expect(dead.events.map((e) => e.type)).toContain('ThermometerLinkDead');
		const second = await t.attach(fakeThermometer(DECENT, 'thermo-2'));
		await t.apply(Promise.resolve(dead));
		expect(second.device.recycle).not.toHaveBeenCalled();
		expect(second.device.disconnect).not.toHaveBeenCalled();
	});

	it('a Disconnect holds for the session; a launch brings a paired one back', async () => {
		const t = await harness();
		const probe = await t.attach();
		probe.send(reading(20), performance.now());
		await settle();
		t.app.disconnectThermometer();
		await settle();
		expect(t.ui().thermometer).toEqual({ state: 'disconnected', model: null, problem: null });
		expect(t.ui().milkProbe?.milkC ?? null).toBeNull();
		expect(await wouldReconnect(t)).toBe(false);

		expect(readLastDevices().thermometer?.id).toBe('thermometer-a');
		expect(await wouldReconnect(await harness())).toBe(true);
	});

	it('Forget drops it from launch memory', async () => {
		rememberDevice('thermometer', { id: 'thermometer-a', name: 'Decent Temp' });
		const t = await harness();
		await t.app.forgetThermometer();
		expect(readLastDevices().thermometer).toBeNull();
	});

	it('stands down for a DE1 firmware flash and comes back after it', async () => {
		const t = await harness();
		const probe = await t.attach();
		probe.send(reading(20), performance.now());
		await settle();
		const known = vi.spyOn(ThermometerManager.prototype, 'connectKnown').mockResolvedValue();
		const pause = (
			t.app as unknown as { firmware: { deps: { keepAlive: { set(active: boolean): void } } } }
		).firmware.deps.keepAlive;
		pause.set(true);
		expect(probe.device.disconnect).toHaveBeenCalled();
		expect(t.internals.thermometer.heldForFirmwareFlash).toBe(true);
		pause.set(false);
		await settle();
		expect(t.internals.thermometer.heldForFirmwareFlash).toBe(false);
		expect(known).toHaveBeenCalledWith(probe.device.device);
	});

	it('a Disconnect or Forget while the chooser is open cancels that request', async () => {
		for (const leave of ['disconnectThermometer', 'forgetThermometer'] as const) {
			const t = await harness();
			let pick!: (d: BluetoothDevice) => void;
			const gatt = { connect: vi.fn() };
			vi.stubGlobal('navigator', {
				bluetooth: { requestDevice: () => new Promise<BluetoothDevice>((resolve) => (pick = resolve)) }
			});
			try {
				const asked = t.internals.thermometer.connect();
				await t.app[leave]();
				pick(Object.assign(new EventTarget(), { id: 'thermometer-a', name: 'Decent Temp', gatt }) as never);
				await asked;
			} finally {
				vi.unstubAllGlobals();
			}
			expect(gatt.connect).not.toHaveBeenCalled();
			expect(t.ui().thermometer).toEqual({ state: 'disconnected', model: null, problem: null });
		}
	});

	it('a launch never takes another thermometer of the same name', async () => {
		rememberDevice('thermometer', { id: 'thermometer-b', name: 'Decent Temp' });
		expect(await wouldReconnect(await harness())).toBe(false);
	});

	it('gets a new driver after a core reset, and reads on', async () => {
		const t = await harness();
		const probe = await t.attach();
		probe.send(reading(20), performance.now());
		await settle();
		// The fresh core a panic leaves knows no thermometer.
		await t.core.disconnectThermometer();
		const connect = vi.spyOn(t.core, 'connectThermometer');
		await t.coreReset();
		expect(connect).toHaveBeenCalledWith('thermometer-a', [DECENT.service]);
		probe.send(reading(30), performance.now() + 500);
		probe.send(reading(30), performance.now() + 1_000);
		await settle();
		expect(t.ui().thermometer.state).toBe('ready');
		expect(t.ui().milkProbe?.milkC).toBe(30);
		expect(probe.device.disconnect).not.toHaveBeenCalled();
	});

	it('disposing the app disconnects it and stops its clock', async () => {
		const t = await harness();
		const probe = await t.attach();
		const ticks = vi.spyOn(t.core, 'onTick');
		await vi.advanceTimersByTimeAsync(2_000);
		expect(ticks).toHaveBeenCalled();
		t.app.dispose();
		await settle();
		ticks.mockClear();
		await vi.advanceTimersByTimeAsync(5_000);
		expect(probe.device.disconnect).toHaveBeenCalled();
		expect(ticks).not.toHaveBeenCalled();
	});

	it('its learned leads are loaded by the production boot, saved on a change, and loaded again after a core reset', async () => {
		const { loadCore } = await import('#lib/core/index.js');
		const { createCremaApp } = await import('#lib/state/app.svelte.js');
		const core = await loadCore();
		await freshCore(core);
		let resets = 0;
		vi.spyOn(core, 'panicRecoveries').mockImplementation(() => resets);
		const load = vi.spyOn(core, 'loadMilkLeadJson');
		localStorage.setItem(MILK_LEAD_KEY, '{"learned":1}');
		const t = drive(await createCremaApp(runtime as never), core, () => (resets += 1));
		try {
			expect(load).toHaveBeenCalledWith('{"learned":1}');
			vi.spyOn(core, 'milkLeadJson').mockResolvedValue('{"learned":2}');
			t.internals.applyCoreOutput({ events: [{ type: 'MilkLeadChanged' }], commands: [] } as unknown as CoreOutput);
			await settle();
			expect(localStorage.getItem(MILK_LEAD_KEY)).toBe('{"learned":2}');
			await t.coreReset();
			expect(load).toHaveBeenLastCalledWith('{"learned":2}');
		} finally {
			t.app.dispose();
		}
	});
});

/** Whether the app's own reconnect pass would connect the paired thermometer now. */
async function wouldReconnect(t: Harness): Promise<boolean> {
	const known = vi.spyOn(ThermometerManager.prototype, 'connectKnown').mockResolvedValue();
	try {
		const paired = Object.assign(new EventTarget(), { id: 'thermometer-a', name: 'Decent Temp' });
		await t.app.reconnectLastOnLaunch(
			{ getDevices: async () => [paired] } as unknown as Bluetooth,
			'thermometer'
		);
		return known.mock.calls.length > 0;
	} finally {
		known.mockRestore();
	}
}
