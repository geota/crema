/**
 * The app's dose scale (#666): the core's `WriteDoseScale` goes to the dose
 * manager (never the cup scale), `DoseScaleLinkDead` recycles the dose link,
 * a ready dose scale is remembered under its own kind, and its state lands
 * in the snapshot for the rail.
 */

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { Effect } from 'effect';
import { flushSync } from 'svelte';
import type { AppRuntime } from '#lib/effect/runtime.js';
import { readLastDevices, rememberDevice } from '#lib/ble/launch-reconnect.js';
import { getCremaUiState, INITIAL_SNAPSHOT, NO_DOSE_SCALE_SETTINGS } from '#lib/state/ui-state.svelte.js';
import { getActiveDialog, resolveActive } from '#lib/components/shared/confirm-dialog.svelte.js';
import { ScaleLinkDeadReason, ScaleRole } from '#lib/core/crema-core.js';

interface Internals {
	applyCoreOutput(output: unknown): void;
	scale: { role: string; callbacks: { onState(s: string): void } };
	doseScale: { role: string; callbacks: { onState(s: string): void } };
}

async function makeApp(overrides: Record<string, unknown> = {}, runtime: AppRuntime | null = null) {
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
	const app = new CremaApp(core as never, runtime);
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

	it("the core learns Brew's recipe, for how much the dose scale takes (#1216)", async () => {
		const { getRecipeStore } = await import('#lib/brew/recipes.svelte.js');
		const { getBrewSelectionStore } = await import('#lib/brew/selection.svelte.js');
		const picked: (string | null)[] = [];
		await makeApp({
			setPickedRecipe: async (doc: string | null) => {
				picked.push(doc);
				return { events: [], commands: [] };
			}
		});
		const selection = getBrewSelectionStore();
		selection.clearRecipe();
		flushSync();
		expect(picked).toEqual([null]);
		const recipe = getRecipeStore().builtins[0];
		selection.pickRecipe(recipe.id);
		flushSync();
		expect(JSON.parse(picked[1]!)).toMatchObject({ id: recipe.id, brew: { doseG: recipe.doseG } });
		// One whose document can't be read says nothing: its beans stay.
		vi.spyOn(getRecipeStore(), 'docJson').mockReturnValue(null);
		selection.pickRecipe(getRecipeStore().builtins[1].id);
		flushSync();
		expect(picked).toHaveLength(2);
		selection.clearRecipe();
		flushSync();
		expect(picked.slice(2)).toEqual([null]);
	});

	it.each(['deleted', 'gone in a restore'] as const)(
		"the core hears that Brew has no recipe once the picked one is %s (#700)",
		async (how) => {
			const { getRecipeStore } = await import('#lib/brew/recipes.svelte.js');
			const { getBrewSelectionStore } = await import('#lib/brew/selection.svelte.js');
			const picked: (string | null)[] = [];
			await makeApp({
				setPickedRecipe: async (doc: string | null) => {
					picked.push(doc);
					return { events: [], commands: [] };
				}
			});
			const recipes = getRecipeStore();
			const own = recipes.duplicate(recipes.builtins[0].id)!;
			getBrewSelectionStore().pickRecipe(own.id);
			flushSync();
			expect(JSON.parse(picked.at(-1)!)).toMatchObject({ id: own.id });
			if (how === 'deleted') recipes.remove(own.id);
			else recipes.restore([], null);
			flushSync();
			expect(getBrewSelectionStore().manual, 'Brew shows the profile').toBe(false);
			expect(picked.at(-1)).toBeNull();
			getBrewSelectionStore().clearRecipe();
			flushSync();
		}
	);

	it("a core that reset after an internal error gets Brew's recipe again (#1216)", async () => {
		const { getRecipeStore } = await import('#lib/brew/recipes.svelte.js');
		const { getBrewSelectionStore } = await import('#lib/brew/selection.svelte.js');
		const picked: (string | null)[] = [];
		let resets = 0;
		const { internals } = await makeApp({
			panicRecoveries: () => resets,
			setPickedRecipe: async (doc: string | null) => {
				picked.push(doc);
				return { events: [], commands: [] };
			}
		});
		const recipe = getRecipeStore().builtins[0];
		getBrewSelectionStore().pickRecipe(recipe.id);
		flushSync();
		const before = picked.length;
		resets = 1;
		internals.applyCoreOutput({ events: [], commands: [] });
		expect(picked).toHaveLength(before + 1);
		expect(JSON.parse(picked.at(-1)!)).toMatchObject({ id: recipe.id });
		getBrewSelectionStore().clearRecipe();
		flushSync();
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
	it.each(['scale', 'dose-scale'] as const)('chooser-confirmed same-name replacement of %s only remembers the selected role on ready', async (role) => {
		const other = role === 'scale' ? 'dose-scale' : 'scale';
		const candidate = role === 'scale' ? { id: 'cup-id', name: 'BOOKOO' } : { id: 'dose-id', name: 'Skale' };
		rememberDevice(other, { id: 'other-id', name: candidate.name });
		rememberDevice(role, { id: 'previous-id', name: candidate.name });
		const { app, internals } = await makeApp();
		const manager = role === 'scale' ? internals.scale : internals.doseScale;
		vi.stubGlobal('navigator', { bluetooth: {} });
		const { ScaleManager } = await import('#lib/ble/index.js');
		const connect = vi.spyOn(ScaleManager.prototype, 'connect').mockImplementation(async () => {
			expect(readLastDevices()[role]?.id).toBe('previous-id');
			manager.callbacks.onState('ready');
		});
		await app.chooseAnotherScale(role);
		expect(connect).toHaveBeenCalledExactlyOnceWith(undefined);
		expect(readLastDevices()[role]).toEqual(candidate);
		expect(readLastDevices()[other]?.id).toBe('other-id');
		expect(app.scalePairing).toBeNull();
	});

	it.each(['idle', 'failed'] as const)('chooser cancellation or failure preserves previous role assignment (%s)', async (state) => {
		rememberDevice('scale', { id: 'cup-id', name: 'Skale' });
		rememberDevice('dose-scale', { id: 'previous-id', name: 'Skale' });
		const { app, internals } = await makeApp();
		vi.stubGlobal('navigator', { bluetooth: {} });
		const { ScaleManager } = await import('#lib/ble/index.js');
		vi.spyOn(ScaleManager.prototype, 'connect').mockImplementation(async () => internals.doseScale.callbacks.onState(state));
		await app.chooseAnotherScale('dose-scale');
		expect(readLastDevices()['dose-scale']?.id).toBe('previous-id');
		expect(readLastDevices().scale?.id).toBe('cup-id');
		expect(app.scalePairing).toBeNull();
	});

	it('new assignment or replacement is refused during a shot', async () => {
		rememberDevice('scale', { id: 'cup-id', name: 'BOOKOO' });
		const { app } = await makeApp();
		vi.stubGlobal('navigator', { bluetooth: {} });
		const { ScaleManager } = await import('#lib/ble/index.js');
		const connect = vi.spyOn(ScaleManager.prototype, 'connect').mockResolvedValue();
		app.state.patch({ shotStarting: true });
		await app.chooseAnotherScale('scale');
		await app.connectDoseScale();
		expect(connect).not.toHaveBeenCalled();
	});

	it.each(['flow', 'assignment', 'other-role'] as const)('replacement stops before operational binding if %s changes during GATT discovery', async (change) => {
		rememberDevice('dose-scale', { id: 'old-id', name: 'Skale' });
		rememberDevice('scale', { id: 'cup-id', name: 'Skale' });
		const connectDoseScale = vi.fn(async () => 'Skale II');
		const runtime = {
			runPromise: async () => undefined,
			runPromiseExit: Effect.runPromiseExit
		} as unknown as AppRuntime;
		const { app } = await makeApp({ connectDoseScale }, runtime);
		const { ScaleManager } = await import('#lib/ble/index.js');
		vi.mocked(ScaleManager.prototype.identity).mockRestore();
		let finishDiscovery!: (services: BluetoothRemoteGATTService[]) => void;
		const gatt = {
			connected: true,
			disconnect: vi.fn(),
			getPrimaryServices: () => new Promise<BluetoothRemoteGATTService[]>((resolve) => {
				finishDiscovery = resolve;
			})
		};
		const selected = Object.assign(new EventTarget(), { id: 'candidate-id', name: 'Skale', gatt });
		vi.stubGlobal('navigator', { bluetooth: { requestDevice: async () => selected } });
		const pending = app.chooseAnotherScale('dose-scale');
		await vi.waitFor(() => expect(finishDiscovery).toBeTypeOf('function'));
		if (change === 'flow') app.state.patch({ shotStarting: true });
		if (change === 'assignment') rememberDevice('dose-scale', { id: 'replacement-id', name: 'Skale' });
		if (change === 'other-role') rememberDevice('scale', { id: 'candidate-id', name: 'Skale' });
		finishDiscovery([]);
		await pending;
		expect(connectDoseScale).not.toHaveBeenCalled();
		expect(readLastDevices()['dose-scale']?.id).toBe(change === 'assignment' ? 'replacement-id' : 'old-id');
		expect(readLastDevices().scale?.id).toBe(change === 'other-role' ? 'candidate-id' : 'cup-id');
		expect(app.scalePairing).toBeNull();
	});

	it.each(['drop', 'early-reconnect'] as const)('initial %s during delayed discovery never remembers the replacement, even when a flow starts', async (interruption) => {
		rememberDevice('scale', { id: 'cup-id', name: 'Skale' });
		rememberDevice('dose-scale', { id: 'old-id', name: 'Skale' });
		const connectDoseScale = vi.fn(async () => 'Skale II');
		const runtime = {
			runPromise: async () => undefined,
			runPromiseExit: Effect.runPromiseExit
		} as unknown as AppRuntime;
		const { app } = await makeApp({ connectDoseScale }, runtime);
		const { ScaleManager, BleDevice } = await import('#lib/ble/index.js');
		vi.mocked(ScaleManager.prototype.identity).mockRestore();
		const recovered = vi.spyOn(BleDevice.prototype, 'onReconnected');
		let finishDiscovery!: (services: BluetoothRemoteGATTService[]) => void;
		const gatt = {
			connected: true,
			disconnect: vi.fn(),
			getPrimaryServices: () => new Promise<BluetoothRemoteGATTService[]>((resolve) => {
				finishDiscovery = resolve;
			})
		};
		const selected = Object.assign(new EventTarget(), { id: 'candidate-id', name: 'Skale', gatt });
		vi.stubGlobal('navigator', { bluetooth: { requestDevice: async () => selected } });
		const pending = app.chooseAnotherScale('dose-scale');
		await vi.waitFor(() => expect(finishDiscovery).toBeTypeOf('function'));
		if (interruption === 'drop') {
			gatt.connected = false;
			selected.dispatchEvent(new Event('gattserverdisconnected'));
		} else {
			// Even if a transport recovery callback arrives before discovery is
			// done, it cannot announce a ready scale or persist this candidate.
			recovered.mock.calls[0][0]();
		}
		expect(app.state.current.doseScale.state).toBe('failed');
		expect(readLastDevices()['dose-scale']?.id).toBe('old-id');
		app.state.patch({ shotStarting: true });
		finishDiscovery([]);
		await pending;
		expect(connectDoseScale).not.toHaveBeenCalled();
		expect(gatt.disconnect).toHaveBeenCalled();
		expect(readLastDevices()['dose-scale']?.id).toBe('old-id');
		expect(readLastDevices().scale?.id).toBe('cup-id');
		expect(app.scalePairing).toBeNull();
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

	it('Tare a dosing cup is off, device-local, and reaches the core at launch', async () => {
		const sent: boolean[] = [];
		const setDoseCupTareEnabled = async (on: boolean) => {
			sent.push(on);
		};
		const first = await makeApp({ setDoseCupTareEnabled });
		expect(first.app.state.current.doseScale.tareCup).toBe(false);
		await first.app.setDoseCupTare(true);
		vi.restoreAllMocks();
		const next = await makeApp({ setDoseCupTareEnabled });
		expect(next.app.state.current.doseScale.tareCup).toBe(true);
		expect(sent).toEqual([false, true, true]);
	});

	it('Avoid Auto when dosing is off, device-local, and reaches the core at launch', async () => {
		const sent: boolean[] = [];
		const setDoseAvoidAutoEnabled = async (on: boolean) => {
			sent.push(on);
			return { events: [], commands: on ? [{ type: 'WriteDoseScale', content: { data: [9] } }] : [] };
		};
		const first = await makeApp({ setDoseAvoidAutoEnabled });
		expect(first.app.state.current.doseScale.avoidAuto).toBe(false);
		await first.app.setDoseAvoidAuto(true);
		await vi.waitFor(() => expect(first.writes).toEqual([{ role: 'dose', data: [9] }]));
		vi.restoreAllMocks();
		const next = await makeApp({ setDoseAvoidAutoEnabled });
		expect(next.app.state.current.doseScale.avoidAuto).toBe(true);
		expect(sent).toEqual([false, true, true]);
	});

	it("a dose scale setting goes to that scale, and shows there until its link goes", async () => {
		const calls: unknown[][] = [];
		const set = (name: string) => async (...args: unknown[]) => {
			calls.push([name, ...args]);
			return { events: [], commands: [] };
		};
		const { app, internals } = await makeApp({
			setScaleVolume: set('volume'), setScaleStandby: set('standby'), setScaleAntiMistouch: set('anti'),
			setScaleMode: set('mode'), setScalePowerOn: set('power'), setScaleModeOffered: set('offered'),
			doseScaleCapabilities: async () => ({ volume: { min: 0, max: 3 }, standby: { min: 5, max: 30 }, modes: [] })
		});
		internals.doseScale.callbacks.onState('ready');
		// Its firmware re-reads its own capabilities.
		internals.applyCoreOutput({ events: [{ type: 'ScaleConfig', content: { role: 'dose', firmware: '1.5.1' } }], commands: [] });
		await vi.waitFor(() => expect(app.state.current.doseScale.capabilities).not.toBeNull());
		expect(app.state.current.scaleCapabilities).toBeNull();
		const cup = app.state.current;
		const dose = ScaleRole.Dose;
		await app.setScaleVolume(9, dose);
		await app.setScaleStandby(1, dose);
		await app.setScaleAntiMistouch(true, dose);
		await app.setScaleMode(2, dose);
		await app.setScalePowerOn(1, dose);
		await app.setScaleModeOffered(3, true, dose);
		expect(calls).toEqual([
			['volume', 3, dose], ['standby', 5, dose], ['anti', true, dose],
			['mode', 2, dose], ['power', 1, dose], ['offered', 3, true, dose]
		]);
		const now = app.state.current;
		expect(now.doseScale.settings).toMatchObject({ volume: 3, standby: 5, antiMistouch: true, activeMode: 2 });
		expect(now.scaleVolume).toBe(cup.scaleVolume);
		expect(now.scaleActiveMode).toBe(cup.scaleActiveMode);
		internals.doseScale.callbacks.onState('reconnecting');
		expect(app.state.current.doseScale.settings).toEqual(NO_DOSE_SCALE_SETTINGS);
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

	it('firmware stand-down does not resume a selected scale whose connection never reached ready', async () => {
		rememberDevice('scale', { id: 'cup-id', name: 'Skale' });
		rememberDevice('dose-scale', { id: 'previous-id', name: 'Skale' });
		const { app, internals } = await makeApp();
		const { ScaleManager } = await import('#lib/ble/index.js');
		internals.doseScale.callbacks.onState('subscribing');
		const candidate = { id: 'dose-id', name: 'Skale' } as BluetoothDevice;
		vi.spyOn(ScaleManager.prototype, 'bluetoothDevice').mockImplementation(function (this: { role: string }) { return this.role === 'dose' ? candidate : null; });
		vi.spyOn(ScaleManager.prototype, 'disconnect').mockImplementation(async () => { internals.doseScale.callbacks.onState('disconnected'); });
		const known = vi.spyOn(ScaleManager.prototype, 'connectKnown').mockResolvedValue();
		const keepAlive = (app.firmware as unknown as { deps: { keepAlive: { set(active: boolean): void } } }).deps.keepAlive;
		keepAlive.set(true);
		keepAlive.set(false);
		await new Promise((resolve) => setTimeout(resolve, 0));
		expect(known).not.toHaveBeenCalled();
		expect(readLastDevices()['dose-scale']?.id).toBe('previous-id');
	});

	it.each(['scale', 'dose-scale'] as const)('forgetting %s asks before changing its assignment', async (role) => {
		const other = role === 'scale' ? 'dose-scale' : 'scale';
		rememberDevice(role, { id: 'selected-id', name: 'Test scale' });
		rememberDevice(other, { id: 'other-id', name: 'Other test scale' });
		const { app } = await makeApp();
		const { ScaleManager } = await import('#lib/ble/index.js');
		const disconnect = vi.spyOn(ScaleManager.prototype, 'disconnect').mockResolvedValue();
		const forget = () => role === 'scale' ? app.forgetScale() : app.forgetDoseScale();
		const cancelled = forget();
		expect(getActiveDialog()?.options.title).toBe('Forget this scale?');
		expect(disconnect).not.toHaveBeenCalled();
		resolveActive(false);
		await cancelled;
		expect(readLastDevices()[role]?.id).toBe('selected-id');

		const confirmed = forget();
		expect(disconnect).not.toHaveBeenCalled();
		resolveActive(true);
		await confirmed;
		expect(disconnect).toHaveBeenCalledOnce();
		expect(readLastDevices()[role]).toBeNull();
		expect(readLastDevices()[other]?.id).toBe('other-id');
	});

	it('forget rechecks the assignment lock after confirmation', async () => {
		rememberDevice('dose-scale', { id: 'selected-id', name: 'Test scale' });
		const { app } = await makeApp();
		const { ScaleManager } = await import('#lib/ble/index.js');
		const disconnect = vi.spyOn(ScaleManager.prototype, 'disconnect').mockResolvedValue();
		const pending = app.forgetDoseScale();
		app.state.patch({ shotStarting: true });
		resolveActive(true);
		await pending;
		expect(disconnect).not.toHaveBeenCalled();
		expect(readLastDevices()['dose-scale']?.id).toBe('selected-id');
	});

	it('confirmation does not forget an assignment that changed while the question was open', async () => {
		rememberDevice('scale', { id: 'selected-id', name: 'Test scale' });
		const { app } = await makeApp();
		const { ScaleManager } = await import('#lib/ble/index.js');
		const disconnect = vi.spyOn(ScaleManager.prototype, 'disconnect').mockResolvedValue();
		const pending = app.forgetScale();
		rememberDevice('scale', { id: 'new-id', name: 'Replacement test scale' });
		resolveActive(true);
		await pending;
		expect(disconnect).not.toHaveBeenCalled();
		expect(readLastDevices().scale?.id).toBe('new-id');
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
