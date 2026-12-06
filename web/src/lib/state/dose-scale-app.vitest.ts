/**
 * The app's dose scale (#666): the core's `WriteDoseScale` goes to the dose
 * manager (never the cup scale), `DoseScaleLinkDead` recycles the dose link,
 * a ready dose scale is remembered under its own kind, and its state lands
 * in the snapshot for the rail.
 */

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { readLastDevices, rememberDevice } from '#lib/ble/launch-reconnect.js';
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

beforeEach(() => localStorage.clear());
afterEach(() => vi.restoreAllMocks());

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

describe('CremaApp role sheet, Fill and Swap roles (#666 part 2)', () => {
	it('a new dose scale beside a remembered cup scale asks which one weighs the dose', async () => {
		rememberDevice('scale', { id: 'cup-id', name: 'BOOKOO' });
		const { app, internals } = await makeApp();
		internals.doseScale.callbacks.onState('ready');
		expect(app.state.current.doseScale.askRole).toBe(true);
	});

	it('no question for the remembered dose scale, or with no cup scale', async () => {
		rememberDevice('scale', { id: 'cup-id', name: 'BOOKOO' });
		rememberDevice('dose-scale', { id: 'dose-id', name: 'Skale' });
		const a = await makeApp();
		a.internals.doseScale.callbacks.onState('ready');
		expect(a.app.state.current.doseScale.askRole).toBe(false);
		vi.restoreAllMocks();
		localStorage.clear();
		const b = await makeApp();
		b.internals.doseScale.callbacks.onState('ready');
		expect(b.app.state.current.doseScale.askRole).toBe(false);
	});

	it('"Not now" disconnects the new scale and remembers nothing', async () => {
		rememberDevice('scale', { id: 'cup-id', name: 'BOOKOO' });
		const { app, internals } = await makeApp();
		const { ScaleManager } = await import('#lib/ble/index.js');
		const disconnect = vi.spyOn(ScaleManager.prototype, 'disconnect').mockResolvedValue();
		internals.doseScale.callbacks.onState('ready');
		await app.dismissDoseRole();
		expect(disconnect.mock.contexts.map((c) => (c as { role: string }).role)).toEqual(['dose']);
		expect(readLastDevices()['dose-scale']).toBeNull();
		expect(app.state.current.doseScale).toMatchObject({ askRole: false, remembered: false });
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

	it('Swap roles is refused mid-shot', async () => {
		rememberDevice('scale', { id: 'cup-id', name: 'BOOKOO' });
		rememberDevice('dose-scale', { id: 'dose-id', name: 'Skale' });
		const { app } = await makeApp({ swapScaleRoles: () => false });
		const { ScaleManager } = await import('#lib/ble/index.js');
		const disconnect = vi.spyOn(ScaleManager.prototype, 'disconnect').mockResolvedValue();
		await app.swapScaleRoles();
		expect(disconnect).not.toHaveBeenCalled();
		expect(readLastDevices().scale?.id).toBe('cup-id');
	});

	it('Swap roles waits for both disconnects, then reconnects each device into the other role', async () => {
		rememberDevice('scale', { id: 'cup-id', name: 'BOOKOO' });
		rememberDevice('dose-scale', { id: 'dose-id', name: 'Skale' });
		const { app } = await makeApp({ swapScaleRoles: () => true });
		const { ScaleManager } = await import('#lib/ble/index.js');
		const devices: Record<string, BluetoothDevice> = {
			cup: { id: 'cup-id', name: 'BOOKOO', gatt: { connected: false } } as unknown as BluetoothDevice,
			dose: { id: 'dose-id', name: 'Skale', gatt: { connected: false } } as unknown as BluetoothDevice
		};
		vi.spyOn(ScaleManager.prototype, 'bluetoothDevice').mockImplementation(function (this: {
			role: string;
		}) {
			return devices[this.role];
		});
		const pending: Record<string, () => void> = {};
		vi.spyOn(ScaleManager.prototype, 'disconnect').mockImplementation(function (this: {
			role: string;
		}) {
			return new Promise<void>((resolve) => (pending[this.role] = resolve));
		});
		const connects: [string, string][] = [];
		vi.spyOn(ScaleManager.prototype, 'connectKnown').mockImplementation(async function (
			this: { role: string },
			d: BluetoothDevice
		) {
			connects.push([this.role, d.id]);
		});
		const swap = app.swapScaleRoles();
		await vi.waitFor(() => expect(Object.keys(pending).sort()).toEqual(['cup', 'dose']));
		pending.cup();
		await new Promise((r) => setTimeout(r, 0));
		// One link is still letting go: nothing reconnects yet.
		expect(connects).toEqual([]);
		pending.dose();
		await swap;
		expect(connects.sort()).toEqual([
			['cup', 'dose-id'],
			['dose', 'cup-id']
		]);
		expect(readLastDevices().scale?.id).toBe('dose-id');
		expect(readLastDevices()['dose-scale']?.id).toBe('cup-id');
	});

	it('a Disconnect during the release wait cancels the swap reconnect', async () => {
		rememberDevice('scale', { id: 'cup-id', name: 'BOOKOO' });
		rememberDevice('dose-scale', { id: 'dose-id', name: 'Skale' });
		const { app } = await makeApp({ swapScaleRoles: () => true });
		const { ScaleManager } = await import('#lib/ble/index.js');
		vi.spyOn(ScaleManager.prototype, 'bluetoothDevice').mockImplementation(function (this: {
			role: string;
		}) {
			return { id: `${this.role}-id`, gatt: { connected: false } } as unknown as BluetoothDevice;
		});
		const pending: (() => void)[] = [];
		vi.spyOn(ScaleManager.prototype, 'disconnect').mockImplementation(
			() => new Promise<void>((resolve) => pending.push(resolve))
		);
		const known = vi.spyOn(ScaleManager.prototype, 'connectKnown').mockResolvedValue();
		const swap = app.swapScaleRoles();
		await vi.waitFor(() => expect(pending).toHaveLength(2));
		// The user taps Disconnect on the dose scale while the links let go.
		const tap = app.disconnectDoseScale();
		pending.forEach((resolve) => resolve());
		await vi.waitFor(() => expect(pending).toHaveLength(3));
		pending[2]();
		await Promise.all([swap, tap]);
		expect(known).not.toHaveBeenCalled();
		// The roles stay swapped, as the core's slots are.
		expect(readLastDevices().scale?.id).toBe('dose-id');
	});
});
