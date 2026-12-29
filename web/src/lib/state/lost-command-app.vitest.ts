/**
 * The app says when a command the person gave was lost with its device's
 * connection, once, and whether it may have arrived. Android's
 * `LostCommandTest`, with the same words.
 */

import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import type { CremaApp } from '#lib/state/app.svelte.js';
import { GattTimeoutError, LinkEndedError } from '#lib/ble/transport.js';
import { dismissToast, getToasts } from '#lib/components/shared/toast.svelte.js';
import { type Command, type CoreOutput, type Event, MachineState, WriteTarget } from '#lib/core/crema-core.js';
import { initTestWasm } from '#lib/testing/test-init.js';
import { getCremaUiState, INITIAL_SNAPSHOT } from '#lib/state/ui-state.svelte.js';

const BY_HAND = 'If it is still running, stop it on the machine.';
const told = () => getToasts().map((t) => t.message);
const settled = () => new Promise((resolve) => setTimeout(resolve));

const output = (commands: Command[], events: Event[] = []): CoreOutput => ({ events, commands }) as unknown as CoreOutput;
const de1 = (target: WriteTarget, byte: number): Command => ({ type: 'WriteCharacteristic', content: { target, data: [byte] } }) as Command;
/** A state request with a setting ahead of it, as the core sends a start. */
const state = (byte: number) => output([de1(WriteTarget.De1ShotSettings, 99), de1(WriteTarget.De1RequestedState, byte)]);
const scale = (...bytes: number[]) => output(bytes.map((b) => ({ type: 'WriteScale', content: { data: [b] } }) as Command));
const STOP = { type: 'Stop' } as Command;
const CANCEL_STOP = { type: 'CancelStop' } as Command;

const ok = async (): Promise<void> => undefined;
/** Never sent, or taken by the browser before the link ended. */
const lost = (mayHaveArrived = false) => async (): Promise<void> => {
	throw new LinkEndedError(mayHaveArrived);
};
const rejected = async (): Promise<void> => {
	throw new Error('rejected');
};

async function makeApp(answers: Partial<Record<string, CoreOutput>> = {}) {
	const { CremaApp } = await import('#lib/state/app.svelte.js');
	const core = new Proxy({}, { get: (_t, key) => async () => answers[key as string] ?? output([]) });
	const app = new CremaApp(core as never, null);
	const radio = { de1: ok as (byte: number) => Promise<void>, scale: ok as (byte: number) => Promise<void> };
	const device = (write: (byte: number) => Promise<void>) => ({
		connectionState: 'connected',
		write: (_s: string, _c: string, data: Uint8Array) => write(data[0]),
		writeIf: async (_s: string, _c: string, data: Uint8Array, guard: () => boolean) => guard() && (await write(data[0]), true),
		writeUrgent: async (_s: string, _c: string, data: Uint8Array, guard: () => boolean) => guard() && (await write(data[0]), true)
	});
	const internals = app as unknown as {
		applyCoreOutput(o: CoreOutput): void;
		de1: { device: unknown; linkLost(): void };
		scale: { device: unknown; uuids: unknown; ready: boolean };
	};
	internals.de1.device = device((b) => radio.de1(b));
	Object.assign(internals.scale, { device: device((b) => radio.scale(b)), uuids: { service: 's', command_write: 'c' }, ready: true });
	return { app, internals, radio };
}

beforeAll(async () => {
	await initTestWasm();
});
beforeEach(() => {
	localStorage.clear();
	getCremaUiState().current = INITIAL_SNAPSHOT;
	getToasts().forEach((t) => dismissToast(t.id));
});
afterEach(() => vi.restoreAllMocks());

describe('a command lost with its connection', () => {
	it('of several writes is told once, by what surely went out', async () => {
		const { app, radio } = await makeApp({ tareScale: scale(1, 2, 3) });
		radio.scale = lost();
		await app.tareScale();
		await settled();
		expect(told()).toEqual(['The scale lost its connection, so the tare wasn’t sent.']);

		radio.scale = (b) => (b === 1 ? ok() : lost()());
		await app.tareScale();
		await settled();
		expect(told().slice(1)).toEqual(['The scale lost its connection. The tare may not have arrived.']);
	});

	it('given with no link to the device at all wasn’t sent', async () => {
		const { app, internals } = await makeApp({ startTimer: scale(1), requestMachineState: state(5) });
		internals.scale.ready = false; // reconnecting
		internals.de1.device = null;
		await app.startTimer();
		await app.requestMachineState(MachineState.Steam);
		await settled();
		expect(told()).toEqual([
			'The scale lost its connection, so the timer start wasn’t sent.',
			'The DE1 lost its connection, so Steam wasn’t sent.'
		]);
	});

	it.each<[string, (app: CremaApp) => Promise<unknown>]>([
		['The dose scale', (app) => app.tareDoseScale()],
		['The timer stop', (app) => app.stopTimer()],
		['The timer reset', (app) => app.resetTimer()],
		['The scale’s volume', (app) => app.setScaleVolume(1)],
		['The scale’s standby time', (app) => app.setScaleStandby(1)],
		['The scale’s flow smoothing', (app) => app.setScaleFlowSmoothing(true)],
		['The scale’s anti-mistouch setting', (app) => app.setScaleAntiMistouch(true)],
		['The scale’s mode', (app) => app.setScaleMode(1)],
		['The scale’s auto-stop setting', (app) => app.setScaleAutoStop(1)],
		['The scale’s auto-stop setting', (app) => app.setScaleAutoStopFor(1, 1)],
		['The scale’s power-on setting', (app) => app.setScalePowerOn(1)],
		['The scale’s modes', (app) => app.setScaleModeOffered(3, true)],
		['The heater voltage', (app) => app.setHeaterVoltage(230)],
		['The cup warmer’s temperature', (app) => app.setCupWarmerTemp(50)],
		['The reset', (app) => app.resetMachineDefaults()],
		['The calibration', (app) => app.writeCalibration('Pressure' as never, 9, 9)],
		['The calibration', (app) => app.resetCalibrationToFactory('Pressure' as never)],
		['The descale', (app) => app.requestMachineState(MachineState.Descale)],
		['Sleep', (app) => app.requestMachineState(MachineState.Sleep)]
	])('%s is told of', async (what, ask) => {
		const mmr = output([de1(WriteTarget.De1MmrWrite, 1)]);
		const { app, radio } = await makeApp({
			tareDoseScale: output([{ type: 'WriteDoseScale', content: { data: [1] } } as Command]),
			stopTimer: scale(1), resetTimer: scale(1), setScaleVolume: scale(1), setScaleStandby: scale(1),
			setScaleFlowSmoothing: scale(1), setScaleAntiMistouch: scale(1), setScaleMode: scale(1, 2, 3),
			setScaleAutoStop: scale(1), setScaleAutoStopFor: scale(1), setScalePowerOn: scale(1), setScaleModeOffered: scale(1, 2), setHeaterVoltage: mmr, setCupWarmerTemp: mmr,
			resetMachineDefaults: mmr, writeCalibration: mmr, resetCalibrationToFactory: mmr, requestMachineState: state(what === 'Sleep' ? 0 : 10)
		});
		radio.de1 = radio.scale = lost(true);
		await ask(app);
		await settled();
		expect(told()).toHaveLength(1);
		// The dose scale isn't connected here: its tare wasn't sent.
		expect(told()[0]).toMatch(what === 'The dose scale' ? /^The dose scale lost its connection, so the tare wasn’t sent\.$/ : new RegExp(`connection\\. ${what} may not have arrived\\.$`));
	});

	it('is told of on a link that holds too, if the device refused it', async () => {
		const { app, radio } = await makeApp({ setScaleVolume: scale(1) });
		radio.scale = rejected;
		await app.setScaleVolume(1);
		await settled();
		expect(told()).toEqual(['The scale didn’t confirm the scale’s volume. It may not have arrived.']);
	});

	it('is not told of when it went out, was held back, was the app’s own, or lost only its settings', async () => {
		const { app, internals, radio } = await makeApp({ tareScale: scale(1), requestMachineState: state(5) });
		await app.tareScale();
		await app.requestMachineState(MachineState.Steam);
		await settled();
		radio.de1 = (b) => (b === 5 ? ok() : lost()());
		await app.requestMachineState(MachineState.Steam);
		radio.de1 = radio.scale = lost();
		internals.applyCoreOutput(scale(9)); // a heartbeat
		internals.applyCoreOutput(state(0)); // the idle timer's sleep
		await settled();
		expect(told()).toEqual([]);
	});

	it('a start the core sends on its own is named by itself', async () => {
		const { internals, radio } = await makeApp();
		radio.de1 = lost(true);
		internals.applyCoreOutput(state(4));
		await settled();
		expect(told()).toEqual(['The DE1 lost its connection. The shot may not have arrived.']);
	});

	it('a start that a Stop replaced isn’t told of', async () => {
		const { app, internals, radio } = await makeApp({ requestMachineState: state(5) });
		let fail!: () => void;
		radio.de1 = (b) => (b === 5 ? new Promise((_, reject) => (fail = () => reject(new Error('dropped')))) : ok());
		await app.requestMachineState(MachineState.Steam);
		internals.applyCoreOutput(output([STOP]));
		fail();
		await settled();
		expect(told()).toEqual([]);
	});

	it('a start that ended with the link before Espresso was asked for says so', async () => {
		const { internals } = await makeApp();
		const message = 'The DE1 lost its connection, so the shot wasn’t started.';
		const ended = (m?: string) => output([], [{ type: 'ShotStartEnded', content: { end: { kind: 'Cancelled' }, message: m } } as Event]);
		internals.applyCoreOutput(ended());
		expect(told()).toEqual([]);
		internals.applyCoreOutput(ended(message));
		expect(told()).toEqual([message]);
	});
});

describe('a lost stop', () => {
	it('points to the machine, once, though the core cancels it for the loss', async () => {
		const { internals, radio } = await makeApp();
		radio.de1 = lost();
		internals.applyCoreOutput(output([STOP]));
		await settled();
		expect(told()).toEqual([`The DE1 lost its connection, so Stop wasn’t sent. ${BY_HAND}`]);

		let drop!: () => void;
		radio.de1 = () => new Promise((_, reject) => (drop = () => reject(new LinkEndedError(true))));
		internals.applyCoreOutput(output([STOP]));
		await settled();
		internals.de1.linkLost();
		internals.applyCoreOutput(output([CANCEL_STOP]));
		drop();
		await settled();
		expect(told().slice(1)).toEqual([`The DE1 lost its connection. Stop may not have arrived. ${BY_HAND}`]);
	});

	it('on a link that holds is the core’s to repeat or cancel', async () => {
		const { internals, radio } = await makeApp();
		radio.de1 = rejected;
		internals.applyCoreOutput(output([STOP]));
		await settled();
		// Cancelled as the machine stopped, and the link lost only then.
		let drop!: () => void;
		radio.de1 = () => new Promise((_, reject) => (drop = () => reject(new LinkEndedError(true))));
		internals.applyCoreOutput(output([STOP]));
		await settled();
		internals.applyCoreOutput(output([CANCEL_STOP]));
		drop();
		await settled();
		expect(told()).toEqual([]);
	});

	it('that timed out took its link down, so it is told of too', async () => {
		const { internals, radio } = await makeApp();
		radio.de1 = async () => {
			throw new GattTimeoutError('write timed out');
		};
		internals.applyCoreOutput(output([STOP]));
		await settled();
		expect(told()).toEqual([`The DE1 lost its connection. Stop may not have arrived. ${BY_HAND}`]);
	});

	it('of the last link never holds up one for the next', async () => {
		const { internals, radio } = await makeApp();
		const stops: number[] = [];
		radio.de1 = (b) => (stops.push(b), new Promise(() => undefined));
		internals.applyCoreOutput(output([STOP]));
		await settled();
		internals.de1.linkLost();
		internals.applyCoreOutput(output([STOP]));
		await settled();
		expect(stops).toHaveLength(2);
	});
});
