/**
 * The steam / hot-water write through the real app wiring (core/shell fixes
 * AC-F5.2): a real wasm core inside a real `CremaApp`, with only the DE1's
 * GATT write replaced. The shell pushes the steam / hot-water targets and the
 * hot-water dose from the settings store; the core does the read-modify-write,
 * so the fields the shell doesn't own (flags included) reach the DE1
 * unchanged.
 */

import { afterEach, describe, expect, it, vi } from 'vitest';

/** A cuuid_0B packet: flags, steam °C, steam s, water °C, water ml, water s,
 *  espresso ml, group °C (U16P8). */
function shotSettings(v: number[], groupC: number): Uint8Array {
	return new Uint8Array([...v, Math.floor(groupC), Math.round((groupC % 1) * 256)]);
}

afterEach(() => {
	vi.restoreAllMocks();
});

describe('steam / hot-water targets (AC-F5.2)', () => {
	it('the web shell writes through the core and keeps the fields it does not own', async () => {
		const { loadCore } = await import('#lib/core/index.js');
		const { CremaApp } = await import('#lib/state/app.svelte.js');
		const { De1Manager } = await import('#lib/ble/index.js');
		const written: Uint8Array[] = [];
		vi.spyOn(De1Manager.prototype, 'writeCharacteristic').mockImplementation((async (
			target: string,
			data: Uint8Array
		) => {
			// A packet that changes the steam timeout goes to its idle-only
			// target (#847); the DE1 is idle throughout here.
			if (target === 'De1ShotSettings' || target === 'De1ShotSettingsWhenIdle') written.push(data);
			return true;
		}) as never);
		const core = await loadCore();
		core.reset();
		const app = new CremaApp(core, null);
		const internals = app as unknown as {
			de1: { callbacks: { onState(s: string): void } };
			applyCoreOutput(o: unknown): void;
		};
		// The machine reports a set flag bit and its own timeout, espresso
		// volume and group target (the connect-time seed read), then Idle;
		// the on-ready sweep settles the link and writes its packet.
		internals.applyCoreOutput(
			await core.onNotification(
				'De1ShotSettings',
				shotSettings([0x40, 160, 30, 90, 200, 45, 220], 88.5),
				0
			)
		);
		internals.applyCoreOutput(await core.onNotification('De1State', new Uint8Array([2, 0]), 0));
		internals.de1.callbacks.onState('ready');
		await vi.waitFor(() => expect(written.length).toBeGreaterThan(0));
		written.length = 0;

		// Values other than the defaults the sweep just wrote (the same bytes
		// are never written twice), pushed from the settings store.
		const { getSettingsStore } = await import('#lib/settings/index.js');
		const { HotWaterMode } = await import('#lib/core/crema-core.js');
		const settings = getSettingsStore();
		settings.set('qcSteamTempC', 150);
		settings.set('qcSteamTimeS', 20);
		settings.set('qcHotWaterTempC', 85);
		settings.setHotWaterDose({ ...settings.hotWaterDose(), mode: HotWaterMode.Volume, volumeMl: 160 });
		await app.pushSteamHotwater();
		await vi.waitFor(() => expect(written).toHaveLength(1));

		// The hot-water timeout is Crema's now (the 60 s backstop of a
		// volume dose); the flags, espresso volume and group target are kept.
		expect([...written[0]]).toEqual([...shotSettings([0x40, 150, 20, 85, 160, 60, 220], 88.5)]);
	});

	it('a steam-timeout change held in the queue goes on the next idle DE1 (#847)', async () => {
		const { loadCore } = await import('#lib/core/index.js');
		const { CremaApp } = await import('#lib/state/app.svelte.js');
		const { De1Manager } = await import('#lib/ble/index.js');
		const written: Uint8Array[] = [];
		// Idle-only packets wait in the queue until released, then ask their
		// guard, as the GATT queue does at its head.
		let release: (() => void) | null = null;
		vi.spyOn(De1Manager.prototype, 'writeCharacteristic').mockImplementation((async (
			target: string,
			data: Uint8Array,
			guard?: () => boolean
		) => {
			if (target === 'De1ShotSettingsWhenIdle') {
				await new Promise<void>((resolve) => (release = resolve));
				if (guard !== undefined && !guard()) return false;
			}
			if (target === 'De1ShotSettings' || target === 'De1ShotSettingsWhenIdle') written.push(data);
			return true;
		}) as never);
		const core = await loadCore();
		core.reset();
		const reported = vi.spyOn(core, 'shotSettingsWriteResult');
		const app = new CremaApp(core, null);
		const internals = app as unknown as {
			de1: { callbacks: { onState(s: string): void } };
			applyCoreOutput(o: unknown): void;
		};
		internals.applyCoreOutput(
			await core.onNotification(
				'De1ShotSettings',
				shotSettings([0x40, 160, 30, 90, 200, 45, 220], 88.5),
				0
			)
		);
		internals.applyCoreOutput(await core.onNotification('De1State', new Uint8Array([2, 0]), 0));
		internals.de1.callbacks.onState('ready');
		// The sweep's own change of the DE1's 30 s goes idle-only: let it land.
		await vi.waitFor(() => expect(release).not.toBeNull());
		(release as unknown as () => void)();
		await vi.waitFor(() => expect(reported).toHaveBeenCalledTimes(1));
		release = null;
		written.length = 0;

		const { getSettingsStore } = await import('#lib/settings/index.js');
		const settings = getSettingsStore();
		// A time the store doesn't hold already (the stores outlive a test).
		settings.set('qcSteamTimeS', 27);
		await app.pushSteamHotwater();
		await vi.waitFor(() => expect(release).not.toBeNull());
		// Steam starts at the group head while the packet waits.
		internals.applyCoreOutput(await core.onNotification('De1State', new Uint8Array([5, 7]), 1_000));
		(release as unknown as () => void)();
		await vi.waitFor(() => expect(reported).toHaveBeenCalledTimes(2));
		expect(reported.mock.calls[1][1]).toBe(false);
		expect(written).toHaveLength(0);

		// Idle again: the core writes it again, and it lands.
		release = null;
		internals.applyCoreOutput(await core.onNotification('De1State', new Uint8Array([2, 0]), 30_000));
		await vi.waitFor(() => expect(release).not.toBeNull());
		(release as unknown as () => void)();
		await vi.waitFor(() => expect(written).toHaveLength(1));
		expect(written[0][2]).toBe(27);
		await vi.waitFor(() => expect(reported).toHaveBeenCalledTimes(3));
		expect(reported.mock.calls[2][1]).toBe(true);
	});

	it('after an Idle-to-Idle reconnect a typed steam time reaches the DE1 (#1095)', async () => {
		const { loadCore } = await import('#lib/core/index.js');
		const { CremaApp } = await import('#lib/state/app.svelte.js');
		const { De1Manager } = await import('#lib/ble/index.js');
		const written: number[] = [];
		const held: number[] = [];
		// The guard runs as the GATT queue's head would, at once.
		vi.spyOn(De1Manager.prototype, 'writeCharacteristic').mockImplementation((async (
			target: string,
			data: Uint8Array,
			guard?: () => boolean
		) => {
			if (target === 'De1ShotSettingsWhenIdle' && guard !== undefined && !guard()) {
				held.push(data[2]);
				return false;
			}
			if (target === 'De1ShotSettings' || target === 'De1ShotSettingsWhenIdle') written.push(data[2]);
			return true;
		}) as never);
		const core = await loadCore();
		core.reset();
		const app = new CremaApp(core, null);
		const internals = app as unknown as {
			de1: { callbacks: { onState(s: string): void } };
			applyCoreOutput(o: unknown): void;
		};
		const seed = shotSettings([0x40, 160, 30, 90, 200, 45, 220], 88.5);
		const link = async (at: number) => {
			internals.applyCoreOutput(await core.onNotification('De1ShotSettings', seed, at));
			internals.applyCoreOutput(await core.onNotification('De1State', new Uint8Array([2, 0]), at));
			internals.de1.callbacks.onState('ready');
		};
		await link(0);
		await vi.waitFor(() => expect(written.length).toBeGreaterThan(0));
		// The link drops and comes back on a DE1 that stayed Idle.
		internals.applyCoreOutput(await core.de1LinkLost());
		internals.de1.callbacks.onState('disconnected');
		written.length = 0;
		await link(10_000);
		await vi.waitFor(() => expect(app.state.current.machineStateName).toBe('Idle'));
		await vi.waitFor(() => expect(written.length).toBeGreaterThan(0));
		written.length = 0;
		// What the steppers do, with a time the store doesn't hold already
		// (the stores outlive a test).
		const { getSettingsStore } = await import('#lib/settings/index.js');
		getSettingsStore().set('qcSteamTimeS', 33);
		await app.setSteamTime(33);
		await vi.waitFor(() => expect(written).toContain(33));
		expect(held).toEqual([]);
	});

	it('a steam-timeout write that fails is reported as unknown, not held (#1095)', async () => {
		const { loadCore } = await import('#lib/core/index.js');
		const { CremaApp } = await import('#lib/state/app.svelte.js');
		const { De1Manager } = await import('#lib/ble/index.js');
		// The write passes its guard and then fails (a GATT timeout): the DE1
		// may hold it.
		let fail = false;
		vi.spyOn(De1Manager.prototype, 'writeCharacteristic').mockImplementation((async (
			target: string,
			_data: Uint8Array,
			guard?: () => boolean
		) => {
			if (target === 'De1ShotSettingsWhenIdle' && guard !== undefined && !guard()) return false;
			return !fail;
		}) as never);
		const core = await loadCore();
		core.reset();
		const result = vi.spyOn(core, 'shotSettingsWriteResult');
		const unknown = vi.spyOn(core, 'shotSettingsWriteUnknown');
		const app = new CremaApp(core, null);
		const internals = app as unknown as {
			de1: { callbacks: { onState(s: string): void } };
			applyCoreOutput(o: unknown): void;
		};
		internals.applyCoreOutput(
			await core.onNotification(
				'De1ShotSettings',
				shotSettings([0x40, 160, 30, 90, 200, 45, 220], 88.5),
				0
			)
		);
		internals.applyCoreOutput(await core.onNotification('De1State', new Uint8Array([2, 0]), 0));
		internals.de1.callbacks.onState('ready');
		await vi.waitFor(() => expect(result).toHaveBeenCalledTimes(1));

		fail = true;
		const { getSettingsStore } = await import('#lib/settings/index.js');
		// A time the store doesn't hold already (the stores outlive a test).
		getSettingsStore().set('qcSteamTimeS', 23);
		await app.pushSteamHotwater();
		await vi.waitFor(() => expect(unknown).toHaveBeenCalledTimes(1));
		// Named by its own write, not the one before it.
		expect(unknown.mock.calls[0][0]).toEqual(expect.any(String));
		expect(unknown.mock.calls[0][0]).not.toBe(result.mock.calls[0][0]);
		expect(result).toHaveBeenCalledTimes(1);
	});

	it('settings steam edit keeps the dose', async () => {
		// AC-HW22: Settings → Steam goes through the app's one push, which
		// sends the persisted dose — ratio mode stays ratio mode in the core
		// call, never a bare volume.
		const { loadCore } = await import('#lib/core/index.js');
		const { CremaApp } = await import('#lib/state/app.svelte.js');
		const { getSettingsStore } = await import('#lib/settings/index.js');
		const { HotWaterMode } = await import('#lib/core/crema-core.js');
		const core = await loadCore();
		core.reset();
		const app = new CremaApp(core, null);
		const sent = vi.spyOn(core, 'setSteamHotwaterTargets');
		const settings = getSettingsStore();
		settings.setHotWaterDose({ ...settings.hotWaterDose(), mode: HotWaterMode.Ratio, ratio: 2.5 });
		// What `BrewDefaultsSection`'s steam stepper does.
		settings.set('qcSteamTempC', 155);
		await app.pushSteamHotwater();
		const targets = sent.mock.calls.at(-1)?.[0];
		expect(targets?.steamTempC).toBe(155);
		expect(targets?.hotWater.mode).toBe(HotWaterMode.Ratio);
		expect(targets?.hotWater.ratio).toBe(2.5);
	});
});
