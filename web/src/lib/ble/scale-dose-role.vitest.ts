/**
 * `ScaleManager` in the dose role (#666): it feeds the core's dose slot
 * (`connect_dose_scale`, `DoseScale*` sources, `on_dose_scale_write_result`),
 * never the cup scale's; and one scale holds one role, so a device that is
 * already the other role's is refused.
 */

import { describe, expect, it, vi } from 'vitest';
import { Exit } from 'effect';
import type { AppRuntime } from '#lib/effect/runtime.js';
import type { CremaCore } from '#lib/core/index.js';
import type { ScaleConnectDeps } from '#lib/services/scale-orchestrator.js';
import { ScaleManager, roleRefusal, type ScaleRole, type ScaleManagerOptions } from './scale';
import type { BleDevice } from './transport';

const programDeps: ScaleConnectDeps[] = [];
let chosen: BleDevice | null = null;
vi.mock('./transport', async (importOriginal) => ({
	...(await importOriginal<typeof import('./transport')>()),
	requestDevice: () => (chosen ? Promise.resolve(chosen) : Promise.reject(new Error('no device')))
}));
vi.mock('#lib/wasm/de1_wasm.js', async (importOriginal) => ({
	...(await importOriginal<typeof import('#lib/wasm/de1_wasm.js')>()),
	scaleScanUuids: () => JSON.stringify({ name_prefixes: ['BOOKOO'], service_uuids: [] })
}));
vi.mock('#lib/services/scale-orchestrator.js', () => ({
	scaleConnectProgram: (deps: ScaleConnectDeps) => {
		programDeps.push(deps);
		return {};
	}
}));

const UUIDS = {
	service: '0000ffe0-0000-1000-8000-00805f9b34fb',
	weight_notify: '0000ef81-0000-1000-8000-00805f9b34fb',
	command_write: '0000ef80-0000-1000-8000-00805f9b34fb',
	button_notify: '0000ef82-0000-1000-8000-00805f9b34fb',
	command_notifies: false,
	command_write_no_response: false
};

type Sink = (n: { characteristic: string; data: Uint8Array; atMs: number }) => void;

function fakeScale(id: string) {
	const box: { sink?: Sink } = {};
	const device = {
		name: 'Skale',
		id,
		device: { id, name: 'Skale' },
		connectionState: 'connected',
		disconnect: vi.fn(),
		write: vi.fn(async () => undefined),
		setSink: (s: Sink) => (box.sink = s),
		setReconnectTimeline: vi.fn(),
		setConnectRole: vi.fn(),
		onDisconnected: () => undefined,
		onStateChanged: () => undefined,
		onLinkEnded: () => undefined,
		onReconnectAttempt: () => undefined,
		onReconnected: () => undefined,
		onAdvertisement: () => undefined,
		onNotificationOverflow: () => undefined
	};
	return { device: device as unknown as BleDevice, raw: device, box };
}

function setup(role: ScaleRole, otherId: string | null = null, options: ScaleManagerOptions = {}) {
	programDeps.length = 0;
	const states: string[] = [];
	const refused: string[] = [];
	const outputs: unknown[] = [];
	const finishes: ((exit: Exit.Exit<void, unknown>) => void)[] = [];
	const empty = { events: [], commands: [] };
	const core = {
		connectScale: vi.fn(async () => 'Skale II'),
		connectDoseScale: vi.fn(async () => 'Skale II'),
		scaleUuids: vi.fn(async () => UUIDS),
		doseScaleUuids: vi.fn(async () => UUIDS),
		queryScaleSettings: vi.fn(async () => empty),
		disconnectScale: vi.fn(async () => undefined),
		disconnectDoseScale: vi.fn(async () => ({ events: [{ type: 'DoseScaleStale' }], commands: [] })),
		onNotification: vi.fn(async (_source: string, _data: Uint8Array, _at: number) => empty),
		onScaleWriteResult: vi.fn(async () => empty),
		onDoseScaleWriteResult: vi.fn(async () => empty)
	};
	const runtime = {
		runPromiseExit: () => new Promise((resolve) => finishes.push(resolve))
	} as unknown as AppRuntime;
	const manager = new ScaleManager(
		core as unknown as CremaCore,
		{
			onCoreOutput: (o) => outputs.push(o),
			onStatus: () => undefined,
			onState: (s) => states.push(s),
			onScaleIdentified: () => undefined,
			onReconnected: () => undefined
		},
		runtime,
		{ role, otherRoleDeviceId: () => otherId, onRefused: (m) => refused.push(m), ...options }
	);
	const attach = (d: BleDevice) =>
		(manager as unknown as { attach(d: BleDevice): Promise<void> }).attach(d);
	return { manager, core, states, refused, outputs, finishes, attach };
}

/** Attach `scale` and run its connect program to ready. */
async function connectReady(t: ReturnType<typeof setup>, scale: ReturnType<typeof fakeScale>) {
	const pending = t.attach(scale.device);
	await Promise.resolve();
	const deps = programDeps.at(-1)!;
	await deps.core.connectScale('Skale', []);
	deps.onUuidsResolved(UUIDS as never);
	await deps.core.queryScaleSettings();
	t.finishes.at(-1)!(Exit.void);
	await pending;
}

describe('ScaleManager, dose role', () => {
	it('identifies into the dose slot and maps notifications to DoseScale sources', async () => {
		const t = setup('dose');
		const scale = fakeScale('dose-A');
		await connectReady(t, scale);
		expect(t.core.connectDoseScale).toHaveBeenCalledWith('Skale', []);
		expect(t.core.connectScale).not.toHaveBeenCalled();
		expect(t.core.queryScaleSettings).not.toHaveBeenCalled();
		expect(scale.raw.setReconnectTimeline).toHaveBeenCalledWith('Dose scale');
		expect(scale.raw.setConnectRole).toHaveBeenCalledWith('accessory');
		expect(t.states.at(-1)).toBe('ready');

		const data = new Uint8Array([1, 2]);
		scale.box.sink!({ characteristic: UUIDS.weight_notify, data, atMs: 5 });
		scale.box.sink!({ characteristic: UUIDS.button_notify, data, atMs: 6 });
		expect(t.core.onNotification.mock.calls).toEqual([
			['DoseScaleWeight', data, 5, expect.any(Function)],
			['DoseScaleButton', data, 6, expect.any(Function)]
		]);
	});

	it('writes to its own device and reports to the dose slot (WriteDoseScale)', async () => {
		const t = setup('dose');
		const scale = fakeScale('dose-A');
		await connectReady(t, scale);
		const bytes = new Uint8Array([0x10]);
		await t.manager.writeScale(bytes);
		expect(scale.raw.write).toHaveBeenCalledWith(UUIDS.service, UUIDS.command_write, bytes, true);
		await vi.waitFor(() => expect(t.core.onDoseScaleWriteResult).toHaveBeenCalledWith(true));
		expect(t.core.onScaleWriteResult).not.toHaveBeenCalled();
	});

	it("a disconnect clears the dose slot and folds its output (the follow goes Stale)", async () => {
		const t = setup('dose');
		await connectReady(t, fakeScale('dose-A'));
		await t.manager.disconnect();
		expect(t.core.disconnectDoseScale).toHaveBeenCalledTimes(1);
		expect(t.core.disconnectScale).not.toHaveBeenCalled();
		expect(t.outputs).toContainEqual({ events: [{ type: 'DoseScaleStale' }], commands: [] });
	});

	it('the cup role keeps the cup slot', async () => {
		const t = setup('cup');
		const scale = fakeScale('cup-A');
		await connectReady(t, scale);
		expect(t.core.connectScale).toHaveBeenCalled();
		expect(t.core.connectDoseScale).not.toHaveBeenCalled();
		scale.box.sink!({ characteristic: UUIDS.weight_notify, data: new Uint8Array(), atMs: 1 });
		expect(t.core.onNotification.mock.calls[0][0]).toBe('ScaleWeight');
	});
});

describe('one scale, one role', () => {
	it("connecting the cup scale's device as the dose scale is refused", async () => {
		const t = setup('dose', 'cup-A');
		const scale = fakeScale('cup-A');
		await t.manager.connectKnown(scale.raw.device as unknown as BluetoothDevice);
		expect(programDeps).toHaveLength(0);
		expect(t.core.connectDoseScale).not.toHaveBeenCalled();
		expect(t.refused).toEqual(['Already your brew scale']);
		expect(t.states).toEqual(['idle']);
	});

	it('the chooser path refuses it too, after the pick', async () => {
		const t = setup('dose', 'cup-A');
		chosen = fakeScale('cup-A').device;
		try {
			await t.manager.connect();
		} finally {
			chosen = null;
		}
		expect(programDeps).toHaveLength(0);
		expect(t.refused).toEqual(['Already your brew scale']);
		expect(t.states.at(-1)).toBe('idle');
	});

	it("the cup scale refuses the dose scale's device", async () => {
		const t = setup('cup', 'dose-A');
		await t.manager.connectKnown(fakeScale('dose-A').raw.device as unknown as BluetoothDevice);
		expect(t.refused).toEqual([roleRefusal('cup')]);
		expect(roleRefusal('cup')).toBe('Already your dose scale');
	});

	it('the reconnect chooser refuses a different unassigned device', async () => {
		const t = setup('dose', 'cup-A');
		chosen = fakeScale('dose-B').device;
		try {
			await t.manager.connect('dose-A');
		} finally {
			chosen = null;
		}
		expect(programDeps).toHaveLength(0);
		expect(t.states.at(-1)).toBe('idle');
		expect(t.refused[0]).toContain('Choose the remembered scale');
	});

	it('known candidate not persisted in its role is refused before GATT', async () => {
		const t = setup('dose', null, { canReconnectKnown: (id) => id === 'remembered' });
		await t.manager.connectKnown(fakeScale('pending-candidate').raw.device as unknown as BluetoothDevice);
		expect(programDeps).toHaveLength(0);
		expect(t.core.connectDoseScale).not.toHaveBeenCalled();
	});

	it('an explicit selection must remain authorized when the asynchronous GATT step reaches core binding', async () => {
		let allowed = true;
		const t = setup('dose', null, { canSelect: () => allowed });
		chosen = fakeScale('dose-B').device;
		try {
			const pending = t.manager.connect();
			await vi.waitFor(() => expect(programDeps).toHaveLength(1));
			allowed = false;
			await expect(programDeps[0].core.connectScale('Skale', [])).rejects.toThrow();
			expect(t.core.connectDoseScale).not.toHaveBeenCalled();
			t.finishes[0](Exit.fail(new Error('stale selection')));
			await pending;
		} finally {
			chosen = null;
		}
	});

	it('another device connects', async () => {
		const t = setup('dose', 'cup-A');
		chosen = fakeScale('dose-B').device;
		try {
			const pending = t.manager.connect();
			await vi.waitFor(() => expect(programDeps).toHaveLength(1));
			t.finishes[0](Exit.void);
			await pending;
		} finally {
			chosen = null;
		}
		expect(t.refused).toEqual([]);
		expect(t.states.at(-1)).toBe('ready');
	});
});
