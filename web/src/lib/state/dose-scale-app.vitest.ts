/**
 * The app's dose scale (#666): the core's `WriteDoseScale` goes to the dose
 * manager (never the cup scale), `DoseScaleLinkDead` recycles the dose link,
 * a ready dose scale is remembered under its own kind, and its state lands
 * in the snapshot for the rail.
 */

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { readLastDevices, rememberDevice } from '#lib/ble/launch-reconnect.js';
import { getCremaUiState, INITIAL_SNAPSHOT } from '#lib/state/ui-state.svelte.js';
import { ScaleLinkDeadReason } from '#lib/core/crema-core.js';

interface Internals {
	applyCoreOutput(output: unknown): void;
	scale: { role: string; callbacks: { onState(s: string): void } };
	doseScale: { role: string; callbacks: { onState(s: string): void } };
}

async function makeApp(overrides: Record<string, unknown> = {}) {
	const { CremaApp } = await import('#lib/state/app.svelte.js');
	const { ScaleManager } = await import('#lib/ble/index.js');
	const writes: { role: string; data: number[] }[] = [];
	const dead: string[] = [];
	vi.spyOn(ScaleManager.prototype, 'writeScale').mockImplementation(async function (
		this: { role: string },
		data: Uint8Array
	) {
		writes.push({ role: this.role, data: [...data] });
	});
	vi.spyOn(ScaleManager.prototype, 'presumeDead').mockImplementation(function (this: {
		role: string;
	}) {
		dead.push(this.role);
	});
	vi.spyOn(ScaleManager.prototype, 'identity').mockImplementation(function (this: {
		role: string;
	}) {
		return this.role === 'dose' ? { id: 'dose-id', name: 'Skale' } : { id: 'cup-id', name: 'BOOKOO' };
	});
	const core = new Proxy(
		{},
		{
			get: (_t, key) =>
				key in overrides ? overrides[key as string] : async () => ({ events: [], commands: [] })
		}
	);
	const app = new CremaApp(core as never, null);
	return { app, internals: app as unknown as Internals, writes, dead };
}

beforeEach(() => { localStorage.clear(); getCremaUiState().current = INITIAL_SNAPSHOT; });
afterEach(() => { vi.restoreAllMocks(); vi.unstubAllGlobals(); });

describe('CremaApp dose scale', () => {
	it('WriteDoseScale goes to the dose scale, WriteScale to the cup scale', async () => {
		const { internals, writes } = await makeApp();
		internals.applyCoreOutput({
			events: [],
			commands: [
				{ type: 'WriteDoseScale', content: { data: [1, 2] } },
				{ type: 'WriteScale', content: { data: [3] } }
			]
		});
		await vi.waitFor(() => expect(writes).toHaveLength(2));
		expect(writes).toEqual([
			{ role: 'dose', data: [1, 2] },
			{ role: 'cup', data: [3] }
		]);
	});

	it('DoseScaleLinkDead recycles the dose link only', async () => {
		const { internals, dead } = await makeApp();
		internals.applyCoreOutput({
			events: [{ type: 'DoseScaleLinkDead', content: { reason: ScaleLinkDeadReason.Silent } }],
			commands: []
		});
		expect(dead).toEqual(['dose']);
	});

	it('a ready dose scale is remembered as the dose scale, and shows in the snapshot', async () => {
		const { app, internals } = await makeApp();
		expect(internals.doseScale.role).toBe('dose');
		internals.doseScale.callbacks.onState('ready');
		expect(readLastDevices()['dose-scale']).toEqual({ id: 'dose-id', name: 'Skale' });
		expect(readLastDevices().scale).toBeNull();
		expect(app.state.current.doseScale).toMatchObject({
			state: 'ready',
			deviceId: 'dose-id',
			remembered: true
		});
		// The cup scale's state is its own.
		expect(app.state.current.scaleState).toBe('idle');
		internals.doseScale.callbacks.onState('disconnected');
		expect(app.state.current.doseScale).toMatchObject({ state: 'disconnected', remembered: true });
	});

	it('dose readings and the follow fold into the dose scale view', async () => {
		const { app, internals } = await makeApp();
		internals.applyCoreOutput({
			events: [{ type: 'DoseScaleReading', content: { weight: 14.2, steady: false } }],
			commands: []
		});
		expect(app.state.current.doseScale.weight).toBe(14.2);
		expect(app.state.current.scaleWeight).toBeNull();
		internals.applyCoreOutput({ events: [{ type: 'DoseScaleStale' }], commands: [] });
		expect(app.state.current.doseScale.weight).toBeNull();
	});
});

describe('Independent scale assignments', () => {
	it('different model selection needs no role prompt', async () => {
		rememberDevice('scale', { id: 'cup-id', name: 'BOOKOO' });
		const { app, internals } = await makeApp();
		app.scalePairing = { role: 'dose-scale', stage: 'connecting' };
		internals.doseScale.callbacks.onState('ready');
		expect(app.scaleIdentification).toBeNull();
		expect(readLastDevices()['dose-scale']?.id).toBe('dose-id');
	});

	it.each(['scale', 'dose-scale'] as const)('same name replacement of %s is not remembered until confirmed', async (role) => {
		const other = role === 'scale' ? 'dose-scale' : 'scale';
		const candidate = role === 'scale' ? { id: 'cup-id', name: 'BOOKOO' } : { id: 'dose-id', name: 'Skale' };
		rememberDevice(other, { id: 'other-id', name: candidate.name });
		rememberDevice(role, { id: 'previous-id', name: candidate.name });
		const { app, internals } = await makeApp();
		app.scalePairing = { role, stage: 'connecting' };
		(role === 'scale' ? internals.scale : internals.doseScale).callbacks.onState('ready');
		expect(app.scaleIdentification?.candidate).toEqual(candidate);
		expect(readLastDevices()[role]?.id).toBe('previous-id');
		app.confirmScaleIdentification();
		expect(readLastDevices()[role]).toEqual(candidate);
		expect(readLastDevices()[other]?.id).toBe('other-id');
	});

	it('cancellation preserves previous role assignment and the other role', async () => {
		rememberDevice('scale', { id: 'cup-id', name: 'Skale' });
		rememberDevice('dose-scale', { id: 'previous-id', name: 'Skale' });
		const { app, internals } = await makeApp();
		const { ScaleManager } = await import('#lib/ble/index.js');
		const disconnect = vi.spyOn(ScaleManager.prototype, 'disconnect').mockResolvedValue();
		app.scalePairing = { role: 'dose-scale', stage: 'connecting' };
		internals.doseScale.callbacks.onState('ready');
		await app.dismissScaleIdentification();
		expect(disconnect.mock.contexts.map((c) => (c as { role: string }).role)).toEqual(['dose']);
		expect(readLastDevices()['dose-scale']?.id).toBe('previous-id');
		expect(readLastDevices().scale?.id).toBe('cup-id');
		expect(app.scaleIdentification).toBeNull();
	});

	it("Fill Brew's dose is device-local and reaches the core at launch", async () => {
		const fills: boolean[] = [];
		const setDoseFillEnabled = async (on: boolean) => {
			fills.push(on);
			return { events: [], commands: [] };
		};
		const first = await makeApp({ setDoseFillEnabled });
		expect(first.app.state.current.doseScale.fillBrew).toBe(true);
		await first.app.setDoseFillBrew(false);
		vi.restoreAllMocks();
		const next = await makeApp({ setDoseFillEnabled });
		expect(next.app.state.current.doseScale.fillBrew).toBe(false);
		expect(fills).toEqual([true, false, false]);
	});

	it('remembered reconnect uses exactly that browser device, not the chooser', async () => {
		rememberDevice('scale', { id: 'cup-id', name: 'BOOKOO' });
		const known = { id: 'cup-id', name: 'BOOKOO' } as BluetoothDevice;
		vi.stubGlobal('navigator', { bluetooth: { getDevices: async () => [{ id: 'other-id' }, known] } });
		const { app } = await makeApp();
		const { ScaleManager } = await import('#lib/ble/index.js');
		const connectKnown = vi.spyOn(ScaleManager.prototype, 'connectKnown').mockResolvedValue();
		const connect = vi.spyOn(ScaleManager.prototype, 'connect').mockResolvedValue();
		await app.connectScale();
		expect(connectKnown).toHaveBeenCalledExactlyOnceWith(known);
		expect(connect).not.toHaveBeenCalled();
	});

	it('manual reconnect does not use a stale assignment after awaiting permitted devices', async () => {
		rememberDevice('scale', { id: 'cup-id', name: 'BOOKOO' });
		let release!: (devices: BluetoothDevice[]) => void;
		vi.stubGlobal('navigator', { bluetooth: { getDevices: () => new Promise<BluetoothDevice[]>((resolve) => { release = resolve; }) } });
		const { app } = await makeApp();
		const { ScaleManager } = await import('#lib/ble/index.js');
		const connectKnown = vi.spyOn(ScaleManager.prototype, 'connectKnown').mockResolvedValue();
		const connect = vi.spyOn(ScaleManager.prototype, 'connect').mockResolvedValue();
		const pending = app.connectScale();
		rememberDevice('scale', { id: 'replacement-id', name: 'BOOKOO' });
		release([{ id: 'cup-id', name: 'BOOKOO' } as BluetoothDevice]);
		await pending;
		expect(connectKnown).not.toHaveBeenCalled();
		expect(connect).not.toHaveBeenCalled();
	});

	it('fallback chooser is constrained to the remembered ID; Choose another is explicit', async () => {
		rememberDevice('scale', { id: 'cup-id', name: 'BOOKOO' });
		vi.stubGlobal('navigator', { bluetooth: {} });
		const { app } = await makeApp();
		const { ScaleManager } = await import('#lib/ble/index.js');
		const connect = vi.spyOn(ScaleManager.prototype, 'connect').mockResolvedValue();
		await app.connectScale();
		await app.chooseAnotherScale('scale');
		expect(connect.mock.calls).toEqual([['cup-id'], [undefined]]);
		expect(readLastDevices().scale?.id).toBe('cup-id');
	});

	it.each(['scale', 'dose-scale'] as const)('firmware resume of %s revalidates its captured ID after teardown', async (role) => {
		const oldId = role === 'scale' ? 'cup-id' : 'dose-id';
		const old = { id: oldId, name: 'BOOKOO' } as BluetoothDevice;
		rememberDevice(role, { id: oldId, name: 'BOOKOO' });
		const { app, internals } = await makeApp();
		const { ScaleManager } = await import('#lib/ble/index.js');
		const manager = role === 'scale' ? internals.scale : internals.doseScale;
		manager.callbacks.onState('ready');
		vi.spyOn(ScaleManager.prototype, 'bluetoothDevice').mockImplementation(function (this: { role: string }) {
			return this.role === manager.role ? old : null;
		});
		let finish!: () => void;
		vi.spyOn(ScaleManager.prototype, 'disconnect').mockImplementation(() => new Promise<void>((resolve) => { finish = () => { manager.callbacks.onState('disconnected'); resolve(); }; }));
		const known = vi.spyOn(ScaleManager.prototype, 'connectKnown').mockResolvedValue();
		const keepAlive = (app.firmware as unknown as { deps: { keepAlive: { set(active: boolean): void } } }).deps.keepAlive;
		keepAlive.set(true);
		keepAlive.set(false);
		rememberDevice(role, { id: 'replacement-id', name: old.name ?? null });
		finish();
		await new Promise((resolve) => setTimeout(resolve, 0));
		expect(known).not.toHaveBeenCalled();
		keepAlive.set(false);
	});

	it('firmware stand-down clears an unconfirmed candidate and does not resume it', async () => {
		rememberDevice('scale', { id: 'cup-id', name: 'Skale' });
		rememberDevice('dose-scale', { id: 'previous-id', name: 'Skale' });
		const { app, internals } = await makeApp();
		const { ScaleManager } = await import('#lib/ble/index.js');
		app.scalePairing = { role: 'dose-scale', stage: 'connecting' };
		internals.doseScale.callbacks.onState('ready');
		const candidate = { id: 'dose-id', name: 'Skale' } as BluetoothDevice;
		vi.spyOn(ScaleManager.prototype, 'bluetoothDevice').mockImplementation(function (this: { role: string }) { return this.role === 'dose' ? candidate : null; });
		vi.spyOn(ScaleManager.prototype, 'disconnect').mockImplementation(async () => { internals.doseScale.callbacks.onState('disconnected'); });
		const known = vi.spyOn(ScaleManager.prototype, 'connectKnown').mockResolvedValue();
		const keepAlive = (app.firmware as unknown as { deps: { keepAlive: { set(active: boolean): void } } }).deps.keepAlive;
		keepAlive.set(true);
		expect(app.scaleIdentification).toBeNull();
		keepAlive.set(false);
		await new Promise((resolve) => setTimeout(resolve, 0));
		expect(known).not.toHaveBeenCalled();
		expect(readLastDevices()['dose-scale']?.id).toBe('previous-id');
	});

	it('forget is refused during a shot', async () => {
		rememberDevice('scale', { id: 'cup-id', name: 'BOOKOO' });
		const { app } = await makeApp();
		app.state.patch({ shotStarting: true });
		const { ScaleManager } = await import('#lib/ble/index.js');
		const disconnect = vi.spyOn(ScaleManager.prototype, 'disconnect').mockResolvedValue();
		await app.forgetScale();
		expect(disconnect).not.toHaveBeenCalled();
		expect(readLastDevices().scale?.id).toBe('cup-id');
	});
});
