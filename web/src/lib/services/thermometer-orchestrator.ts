/**
 * `#lib/services/thermometer-orchestrator.js` — the milk thermometer's connect
 * sequence as an Effect program (#854), the sibling of `grinder-orchestrator`.
 *
 * connect GATT → discover the services → the core identifies the thermometer
 * by them (a fresh driver) → its GATT UUIDs → the manager installs its sink →
 * subscribe to its readings → the battery, best-effort (MEATER) → the core's
 * first-reading deadline starts.
 *
 * A reconnect runs {@link thermometerResumeProgram} alone: the transport has
 * replayed the subscriptions, and the core needs a new driver. Nothing is
 * ever written to a thermometer.
 */

import { Effect } from 'effect';
import type { CremaCore, ThermometerUuids } from '#lib/core/index.js';
import type { BleDevice } from '#lib/ble/transport.js';
import { describeError } from '#lib/utils/error.js';
import { ThermometerConnectStepFailed } from '../effect/errors.ts';

type CoreSlice = Pick<CremaCore, 'connectThermometer' | 'thermometerUuids' | 'thermometerSubscribed'>;

/** The transport calls the program makes (`BleDevice`; a fake in tests). */
export type ThermometerTransport = Pick<
	BleDevice,
	'id' | 'name' | 'connectGatt' | 'discoveredServiceUuids' | 'startNotifications' | 'readCharacteristic'
>;

export interface ThermometerResumeDeps {
	readonly device: ThermometerTransport;
	readonly core: CoreSlice;
	/** The GATT services discovered on the first connect. */
	readonly services: readonly string[];
	/** The notification clock (`performance.now()`), for the first-reading deadline. */
	readonly now: () => number;
}

export interface ThermometerConnectDeps extends Omit<ThermometerResumeDeps, 'services'> {
	readonly onStatus: (line: string) => void;
	/** The core identified the thermometer: its model id. */
	readonly onIdentified: (model: string, services: readonly string[]) => void;
	/** Its GATT UUIDs: the manager installs its sink here, before the subscribe. */
	readonly onUuidsResolved: (uuids: ThermometerUuids) => void;
	/** The battery characteristic's bytes, read once. */
	readonly onBattery: (data: Uint8Array) => void;
}

const step =
	(name: string) =>
	<A>(thunk: () => Promise<A>) =>
		Effect.tryPromise({ try: thunk, catch: (cause) => new ThermometerConnectStepFailed({ step: name, cause }) });

/** A fresh core driver for `services`; its model. */
const identify = (
	d: Pick<ThermometerResumeDeps, 'core' | 'device'>,
	services: readonly string[]
): Effect.Effect<string, ThermometerConnectStepFailed> =>
	Effect.gen(function* () {
		const model = yield* step('thermometer identification')(() =>
			d.core.connectThermometer(d.device.id, services)
		);
		if (model === undefined) {
			return yield* new ThermometerConnectStepFailed({
				step: 'thermometer identification',
				cause: `Not a thermometer Crema knows: '${d.device.name}'`
			});
		}
		return model;
	});

export const thermometerResumeProgram = (
	d: ThermometerResumeDeps
): Effect.Effect<void, ThermometerConnectStepFailed> =>
	Effect.gen(function* () {
		yield* identify(d, d.services);
		yield* step('subscription')(() => d.core.thermometerSubscribed(d.now()));
	});

export const thermometerConnectProgram = (
	d: ThermometerConnectDeps
): Effect.Effect<void, ThermometerConnectStepFailed> =>
	Effect.gen(function* () {
		d.onStatus(`Connecting to ${d.device.name}…`);
		yield* step('GATT connect')(() => d.device.connectGatt());
		const services = yield* Effect.promise(() => d.device.discoveredServiceUuids());
		const model = yield* identify(d, services);
		d.onIdentified(model, services);
		const uuids = yield* step('thermometer UUIDs')(() => d.core.thermometerUuids());
		if (uuids === undefined) {
			return yield* new ThermometerConnectStepFailed({
				step: 'thermometer UUIDs',
				cause: 'The core reported no thermometer UUIDs'
			});
		}
		d.onUuidsResolved(uuids);
		yield* step('subscription')(() => d.device.startNotifications(uuids.service, uuids.notify));
		yield* step('subscription')(() => d.core.thermometerSubscribed(d.now()));
		const battery = uuids.battery;
		if (battery == null) return;
		// The battery is a detail: without it the thermometer works the same.
		yield* step('battery')(async () => {
			d.onBattery(await d.device.readCharacteristic(uuids.service, battery));
			await d.device.startNotifications(uuids.service, battery);
		}).pipe(
			Effect.catch((e) => Effect.sync(() => d.onStatus(`Thermometer battery not read: ${describeError(e.cause)}`)))
		);
	});
