/**
 * `#lib/ble/thermometer.js` — Web Bluetooth manager for a BLE milk
 * thermometer (alpha; milk-probes spec §3.1, #854).
 *
 * The grinder manager's sibling, with the same patterns: a name-prefix
 * chooser from a click, the shared `BleDevice` transport and its reconnect
 * ladder, a connect program on the app runtime, a firmware-flash hold, and
 * "only while current" callbacks so a replaced device's late events never
 * touch the new link. Simpler: nothing is ever written to a thermometer.
 *
 *  - The core gets a new driver on every connect and reconnect, and any drop
 *    tells it first (`disconnectThermometer`): a running probe stop disarms
 *    and the DE1's timer stops the steam.
 *  - Ready is the core's `ThermometerReady` (the first valid reading).
 *  - `ThermometerLinkDead` drops the link into the reconnect ladder; one that
 *    never answered, or {@link NO_DATA_GIVE_UP} silent reconnects in a row,
 *    ends it instead.
 *
 * No screen connects one yet: that is #857.
 */

import { parseConnectExit } from './connect-exit.ts';
import type { CoreOutput, CremaCore, NotificationSource, ThermometerUuids } from '#lib/core/index.js';
import { ThermometerLinkDeadReason } from '#lib/core/index.js';
import { describeError } from '#lib/utils/error.js';
import { isCoreStopped } from '#lib/core/stopped-guard.js';
import type { AppRuntime } from '#lib/effect/runtime.js';
import { thermometerConnectProgram, thermometerResumeProgram } from '#lib/services/thermometer-orchestrator.js';
import type { BleConnectionState } from './connection-state';
import { NO_DATA_GIVE_UP } from './grinder';
import { BleDevice, isChooserCancelled, requestDevice, type KickResult } from './transport';
import type { ReconnectTrigger } from './reconnect-timeline';
import { deviceScanFilters } from '#lib/wasm/de1_wasm.js';

/** Why the thermometer link ended with no retry. */
export type ThermometerProblem =
	/** The chooser was closed: nothing picked (or nothing to pick). */
	| { kind: 'not-found' }
	/** Connected, but it never sent a reading. */
	| { kind: 'no-answer' }
	/** It answered before, but {@link NO_DATA_GIVE_UP} reconnects in a row brought no reading. */
	| { kind: 'no-data' }
	/** The connect failed at a step. */
	| { kind: 'failed'; step: string; message: string };

/** Callbacks the thermometer manager reports up to the app. */
export interface ThermometerManagerCallbacks {
	onCoreOutput: (output: CoreOutput) => void;
	/** A line for the event log. */
	onStatus: (line: string) => void;
	onState: (state: BleConnectionState) => void;
	/** The link ended with no retry, or a problem cleared (`null`). */
	onProblem: (problem: ThermometerProblem | null) => void;
	/** The core identified it: its model id. */
	onIdentified: (model: string) => void;
}

export class ThermometerManager {
	private device: BleDevice | null = null;
	/** The GATT services from the first connect, for identifying it again. */
	private services: readonly string[] = [];
	/** The core holds a driver for this link (cleared on any drop). */
	private driverLive = false;
	/** It answered on this device at least once (a reconnect may retry). */
	private everReady = false;
	/** `NoFirstReading`s in a row since the last reading. */
	private silentReconnects = 0;
	private state: BleConnectionState = 'idle';
	/** Bumped by every connect and disconnect: a chooser still open then is void. */
	private request = 0;

	/**
	 * A DE1 firmware flash runs: connects are refused and kicks ignored. Set
	 * and cleared by the app, which drops the link first and reconnects after.
	 */
	heldForFirmwareFlash = false;

	constructor(
		private readonly core: CremaCore,
		private readonly callbacks: ThermometerManagerCallbacks,
		private readonly runtime: AppRuntime | null = null,
		private readonly now: () => number = () => performance.now()
	) {}

	/** Pick a thermometer in the chooser and connect it. Call from a click. */
	async connect(): Promise<void> {
		if (!this.#start('Requesting a milk thermometer…')) return;
		const request = this.request;
		let device: BleDevice;
		try {
			// From the core's registry. A free wasm fn: synchronous, so the
			// chooser opens inside the click's user activation.
			const scan = JSON.parse(deviceScanFilters('Thermometer')) as {
				name_prefixes: string[];
				service_uuids: string[];
			};
			device = await requestDevice({
				filters: scan.name_prefixes.map((namePrefix) => ({ namePrefix })),
				optionalServices: scan.service_uuids
			});
		} catch (error) {
			if (request !== this.request) return;
			if (isChooserCancelled(error)) {
				this.setState('idle');
				this.callbacks.onProblem({ kind: 'not-found' });
				this.callbacks.onStatus('Thermometer chooser closed — not connected');
			} else {
				this.#fail('chooser', error);
			}
			return;
		}
		// Disconnected, forgotten or replaced while the chooser was open.
		if (request !== this.request) return;
		if (this.#refuseForFlash()) {
			this.setState('idle');
			return;
		}
		await this.attach(device);
	}

	/** Connect a thermometer this site may already use (the launch reconnect, no chooser). */
	async connectKnown(known: BluetoothDevice): Promise<void> {
		if (!this.#start('Reconnecting to the last milk thermometer…')) return;
		await this.attach(new BleDevice(known));
	}

	/** A new connect: drop what there was. False while a flash holds connects. */
	#start(status: string): boolean {
		if (this.#refuseForFlash()) return false;
		this.request += 1;
		this.silentReconnects = 0;
		this.setState('connecting');
		this.callbacks.onProblem(null);
		this.dropDevice();
		this.callbacks.onStatus(status);
		return true;
	}

	#refuseForFlash(): boolean {
		if (this.heldForFirmwareFlash) this.callbacks.onStatus('Thermometer waits for the firmware update');
		return this.heldForFirmwareFlash;
	}

	#fail(step: string, cause: unknown): void {
		const message = describeError(cause);
		this.#end({ kind: 'failed', step, message }, `Thermometer connection failed at "${step}": ${message}`);
	}

	/** End the link with no retry. */
	#end(problem: ThermometerProblem, status: string): void {
		this.dropDevice();
		this.setState('failed');
		this.callbacks.onProblem(problem);
		this.callbacks.onStatus(status);
	}

	/** The current thermometer's Web Bluetooth device (for `forget()`), or null. */
	bluetoothDevice(): BluetoothDevice | null {
		return this.device?.device ?? null;
	}

	/** The connected (or connecting) thermometer's browser id and advertised name, or null. */
	identity(): { id: string; name: string | null } | null {
		const d = this.device;
		return d === null ? null : { id: d.id, name: d.device.name ?? null };
	}

	private setState(state: BleConnectionState): void {
		this.state = state;
		this.callbacks.onState(state);
	}

	/** Tell the core the link is gone (once per link): its driver goes, a probe stop disarms. */
	private dropDriver(): void {
		if (!this.driverLive) return;
		this.driverLive = false;
		void this.core
			.disconnectThermometer()
			.then(this.callbacks.onCoreOutput)
			.catch(() => undefined);
	}

	private dropDevice(): void {
		const device = this.device;
		this.device = null;
		this.everReady = false;
		this.dropDriver();
		device?.disconnect();
	}

	private async attach(device: BleDevice): Promise<void> {
		this.device = device;
		this.services = [];
		device.setReconnectTimeline('Thermometer');
		device.setConnectRole('accessory');
		const current = () => this.device === device;
		const reconnecting = () => {
			if (this.state !== 'reconnecting') this.setState('reconnecting');
		};
		// The core's driver goes with its link.
		device.onLinkEnded(() => {
			if (current()) this.dropDriver();
		});
		device.onDisconnected(() => {
			if (!current()) return;
			this.setState('disconnected');
			this.callbacks.onStatus('Thermometer disconnected');
		});
		device.onStateChanged((state) => {
			if (current() && state === 'reconnecting') reconnecting();
		});
		device.onReconnectAttempt((attempt) => {
			if (!current()) return;
			reconnecting();
			this.callbacks.onStatus(`Reconnecting to thermometer… (attempt ${attempt})`);
		});
		device.onReconnected(() => {
			if (current()) void this.resume(device);
		});

		if (this.runtime === null) {
			this.#fail('connect', new Error('app runtime unavailable'));
			return;
		}
		this.setState('subscribing');
		const exit = await this.runtime.runPromiseExit(
			thermometerConnectProgram({
				device,
				core: this.coreFor(device),
				now: this.now,
				onStatus: (line) => {
					if (current()) this.callbacks.onStatus(line);
				},
				onIdentified: (model, services) => {
					if (!current()) return;
					this.services = services;
					this.callbacks.onIdentified(model);
				},
				onUuidsResolved: (uuids) => {
					if (current()) this.installSink(device, uuids);
				},
				onBattery: (data) => this.feed(device, 'ThermometerBattery', data, this.now())
			})
		);
		if (!current()) {
			if (this.device?.id !== device.id) device.disconnect();
			return;
		}
		const outcome = parseConnectExit(exit);
		if (!outcome.ok) this.#fail(outcome.step, outcome.cause);
	}

	/**
	 * The core calls a connect program makes, refused once `device` is no
	 * longer current: a stale program must not build a driver for a
	 * thermometer the user already disconnected or replaced.
	 */
	private coreFor(device: BleDevice) {
		const ifCurrent = <A>(call: () => Promise<A>): Promise<A> =>
			this.device === device ? call() : Promise.reject(new Error('Thermometer was disconnected'));
		return {
			connectThermometer: (id: string, services: readonly string[]) =>
				ifCurrent(() => {
					this.driverLive = true;
					return this.core.connectThermometer(id, services);
				}),
			thermometerUuids: () => ifCurrent(() => this.core.thermometerUuids()),
			thermometerSubscribed: (now: number) => ifCurrent(() => this.core.thermometerSubscribed(now))
		};
	}

	/** Route its readings and its battery to the core; nothing else is its. */
	private installSink(device: BleDevice, uuids: ThermometerUuids): void {
		const notify = uuids.notify.toLowerCase();
		const battery = uuids.battery?.toLowerCase();
		device.setSink(({ characteristic, data, atMs }) => {
			if (characteristic === notify) this.feed(device, 'ThermometerNotify', data, atMs);
			else if (characteristic === battery) this.feed(device, 'ThermometerBattery', data, atMs);
		});
	}

	private feed(device: BleDevice, source: NotificationSource, data: Uint8Array, atMs: number): void {
		if (this.device !== device) return;
		// The output always counts: it can carry a Stop for the DE1.
		void this.core
			.onNotification(source, data, atMs)
			.then(this.callbacks.onCoreOutput)
			.catch((error: unknown) => {
				if (isCoreStopped(error)) return;
				this.callbacks.onStatus(`Thermometer notification processing failed: ${describeError(error)}`);
			});
	}

	/** The link came back with its subscriptions: a new driver in the core. */
	private async resume(device: BleDevice): Promise<void> {
		if (this.runtime === null) return;
		this.setState('subscribing');
		const exit = await this.runtime.runPromiseExit(
			thermometerResumeProgram({ device, core: this.coreFor(device), services: this.services, now: this.now })
		);
		if (this.device !== device) return;
		const outcome = parseConnectExit(exit);
		if (!outcome.ok) this.#fail(outcome.step, outcome.cause);
	}

	/** The core's `ThermometerReady`: its first valid reading. */
	onReady(): void {
		if (this.device === null || this.state === 'ready') return;
		this.everReady = true;
		this.silentReconnects = 0;
		this.callbacks.onProblem(null);
		this.setState('ready');
	}

	/**
	 * The core presumed the link dead (`ThermometerLinkDead`): back to the
	 * reconnect ladder, or the end of it when it isn't sending at all. A link
	 * already reconnecting is left to its loop, and one still queued from a
	 * thermometer since replaced (`deviceId`) drops nothing (#1095).
	 */
	presumeDead(deviceId: string, reason: ThermometerLinkDeadReason): void {
		const device = this.device;
		if (device === null || device.id !== deviceId || (this.state !== 'ready' && this.state !== 'subscribing')) return;
		if (reason === ThermometerLinkDeadReason.NoFirstReading) {
			if (!this.everReady) {
				this.#end({ kind: 'no-answer' }, "Thermometer didn't answer — disconnected");
				return;
			}
			this.silentReconnects += 1;
			if (this.silentReconnects >= NO_DATA_GIVE_UP) {
				this.#end(
					{ kind: 'no-data' },
					`Thermometer not sending data after ${NO_DATA_GIVE_UP} reconnects — stopped reconnecting`
				);
				return;
			}
		}
		this.callbacks.onStatus(`Thermometer unresponsive (${reason}) — reconnecting…`);
		this.dropDriver();
		this.setState('reconnecting');
		device.recycle();
	}

	/**
	 * The bridge reset its core after a panic: the fresh one has no driver, so
	 * it would drop every reading and never call the link dead. Build it
	 * again. A connect or reconnect under way makes its own.
	 */
	onCoreReset(): void {
		const device = this.device;
		if (device === null || this.services.length === 0) return;
		if (this.state === 'ready' || this.state === 'subscribing') void this.resume(device);
	}

	/** Attempt a pending reconnect now (the tab is back in view, "Retry now"). */
	kick(trigger: ReconnectTrigger): KickResult {
		if (this.heldForFirmwareFlash) return 'ignored-idle';
		return this.device?.kick(trigger) ?? 'ignored-idle';
	}

	/** Disconnect the thermometer (the user, a flash). */
	disconnect(): void {
		this.request += 1;
		this.dropDevice();
		this.setState('disconnected');
		this.callbacks.onStatus('Thermometer disconnected');
	}
}
