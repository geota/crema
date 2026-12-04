/**
 * The shot start uploads the dialled profile (F6 validation): a real wasm core
 * in a real `CremaApp` with a runtime, the DE1's GATT write replaced. A start
 * with this cup's changes (#662, the core's own cup) must put them in the
 * frames it uploads, and what the core then holds as pushed is those bytes'
 * fingerprint. The dial's own push (F7) is checked too: debounced, it puts
 * the changed profile on the DE1 so a group-head start runs it.
 */

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { Effect, Layer, ManagedRuntime } from 'effect';
import { CupField, type CoreOutput } from '#lib/core/crema-core.js';
import { ghcInfoReply } from '#lib/testing/mmr-replies.js';

const IDLE = 2;

/** The MachineModel `ReadFromMMR` reply (model 1 = DE1). */
function modelReply(): Uint8Array {
	const packet = new Uint8Array(20);
	packet.set([0x80, 0x00, 0x0c], 1);
	new DataView(packet.buffer).setUint32(4, 1, true);
	return packet;
}

beforeEach(() => {
	localStorage.clear();
	vi.useFakeTimers({
		toFake: ['setTimeout', 'clearTimeout', 'setInterval', 'clearInterval', 'performance']
	});
});

afterEach(() => {
	vi.useRealTimers();
	vi.restoreAllMocks();
});

describe('the shot start uploads the dialled profile', () => {
	it('the start carries the brew-temp override into the frames and commits the core fingerprint', async () => {
		const { loadCore } = await import('#lib/core/index.js');
		const { CremaApp } = await import('#lib/state/app.svelte.js');
		const { De1Manager } = await import('#lib/ble/index.js');
		const { getProfileStore, brewTempRange, profileFingerprint } = await import(
			'#lib/profiles/index.js'
		);
		const { getSettingsStore } = await import('#lib/settings/index.js');
		const { UploadQueue } = await import('#lib/services/upload-queue.js');
		const { Webhooks } = await import('#lib/services/webhooks.js');

		const frames: Uint8Array[] = [];
		vi.spyOn(De1Manager.prototype, 'writeCharacteristic').mockImplementation(
			async (target: string, data: Uint8Array, guard?: () => boolean, settled?: (ok: boolean) => void) => {
				if (guard && !guard()) return false;
				if (target === 'De1ProfileFrame') frames.push(new Uint8Array(data));
				settled?.(true);
				return true;
			}
		);
		// The services the app reaches: inert upload-queue / webhooks.
		const layer = Layer.mergeAll(
			Layer.succeed(
				UploadQueue,
				UploadQueue.of({
					enqueue: () => Effect.void,
					drain: Effect.die('unused'),
					armLifecycle: Effect.void
				} as never)
			),
			Layer.succeed(
				Webhooks,
				Webhooks.of({ fire: () => Effect.void, sendTest: () => Effect.die('unused') } as never)
			)
		);
		const runtime = ManagedRuntime.make(layer);
		const core = await loadCore();
		core.reset();
		await core.setDesiredProfile(null, 0);
		// A reset keeps this cup (#662): start each test with none.
		await core.loadCupJson(null, 0);
		const app = new CremaApp(core, runtime as never);
		const internals = app as unknown as {
			de1: { callbacks: { onState(s: string): void } };
			applyCoreOutput(o: CoreOutput): void;
		};
		const profiles = getProfileStore();
		await profiles.ensureLoaded();
		const profile = profiles.all.find(
			(p) => p.segments.length >= 2 && p.segments.length <= 20 && brewTempRange(p).max >= brewTempRange(p).anchor + 2
		);
		if (!profile) throw new Error('no suitable built-in profile');
		profiles.setActive(profile.id);
		getSettingsStore().set('stopOnWeight', false);
		getSettingsStore().set('groupFlushBeforeShot', false);
		internals.applyCoreOutput(await core.onNotification('De1MmrRead', modelReply(), performance.now()));
		internals.applyCoreOutput(await core.onNotification('De1MmrRead', ghcInfoReply(0), performance.now()));
		internals.de1.callbacks.onState('ready');
		internals.applyCoreOutput(
			await core.onNotification('De1State', new Uint8Array([IDLE, 0]), performance.now())
		);
		await vi.advanceTimersByTimeAsync(10);
		frames.length = 0;

		const anchor = brewTempRange(profile).anchor;
		const qc = { brewTemp: anchor + 2 };
		// The active profile is the desired one (the boot push does it), and
		// this cup is set on it.
		await app.setDesiredProfile(profile);
		await app.setCupValue(CupField.BrewTemp, anchor + 2);
		void app.startShot();
		await vi.advanceTimersByTimeAsync(1_000);

		// ShotFrame byte 3: the temperature in half degrees. Frame 0 is the
		// first step, the anchor: dialled +2 °C.
		const first = frames.find((f) => f[0] === 0);
		expect(first, 'the start uploaded the profile').toBeDefined();
		expect(first![3]).toBe(Math.round((anchor + 2) * 2));
		// What the core pushed is the dialled profile's fingerprint.
		const pushed = (await core.profileSyncStatus()).lastPushed;
		expect(pushed).toBe(profileFingerprint(profile, qc));
		expect(pushed).not.toBe(profileFingerprint(profile, {}));
		await runtime.dispose();
	});
});

describe('a failed start leaves no dial snapshot behind', () => {
	it('the snapshot set for a start that fails is not recorded onto a later shot', async () => {
		const { loadCore } = await import('#lib/core/index.js');
		const { CremaApp } = await import('#lib/state/app.svelte.js');
		const { getProfileStore } = await import('#lib/profiles/index.js');
		const core = await loadCore();
		core.reset();
		const app = new CremaApp(core, null);
		const profiles = getProfileStore();
		await profiles.ensureLoaded();
		profiles.setActive(null);
		app.setBrewParamsSnapshot({
			yieldTarget: 40,
			brewTemp: 95,
			preinfuseTarget: 6,
			stopOnWeight: true,
			autoTare: true
		});
		await expect(app.startShot()).rejects.toThrow();
		expect((app as unknown as { brewParamsAtShotStart: unknown }).brewParamsAtShotStart).toBeNull();
	});
});

describe('the dial is part of the desired profile (F7, validation P2)', () => {
	it('f7_dial a dial change pushes the overridden profile after 0.5 s, and re-activation keeps it', async () => {
		const { loadCore } = await import('#lib/core/index.js');
		const { CremaApp } = await import('#lib/state/app.svelte.js');
		const { De1Manager } = await import('#lib/ble/index.js');
		const { getProfileStore, brewTempRange, profileFingerprint } = await import(
			'#lib/profiles/index.js'
		);
		const frames: Uint8Array[] = [];
		vi.spyOn(De1Manager.prototype, 'writeCharacteristic').mockImplementation(
			async (target: string, data: Uint8Array, guard?: () => boolean, settled?: (ok: boolean) => void) => {
				if (guard && !guard()) return false;
				if (target === 'De1ProfileFrame') frames.push(new Uint8Array(data));
				settled?.(true);
				return true;
			}
		);
		const core = await loadCore();
		core.reset();
		await core.setDesiredProfile(null, 0);
		// A reset keeps this cup (#662): start each test with none.
		await core.loadCupJson(null, 0);
		const app = new CremaApp(core, null);
		const internals = app as unknown as {
			de1: { callbacks: { onState(s: string): void } };
			applyCoreOutput(o: CoreOutput): void;
		};
		const profiles = getProfileStore();
		await profiles.ensureLoaded();
		const profile = profiles.all.find(
			(p) => p.segments.length >= 2 && p.segments.length <= 20 && brewTempRange(p).max >= brewTempRange(p).anchor + 2
		);
		if (!profile) throw new Error('no suitable built-in profile');
		internals.applyCoreOutput(await core.onNotification('De1MmrRead', modelReply(), performance.now()));
		internals.applyCoreOutput(await core.onNotification('De1MmrRead', ghcInfoReply(0), performance.now()));
		internals.de1.callbacks.onState('ready');
		internals.applyCoreOutput(
			await core.onNotification('De1State', new Uint8Array([IDLE, 0]), performance.now())
		);
		await app.setDesiredProfile(profile);
		// The core lets a new desired profile rest 0.5 s before it uploads.
		await vi.advanceTimersByTimeAsync(600);
		expect((await core.profileSyncStatus()).lastPushed).toBe(profileFingerprint(profile, {}));
		frames.length = 0;

		// The dial moves +2 °C (several steps): nothing goes out while it moves.
		const anchor = brewTempRange(profile).anchor;
		await app.setCupValue(CupField.BrewTemp, anchor + 1);
		await vi.advanceTimersByTimeAsync(200);
		const qc = { brewTemp: anchor + 2 };
		await app.setCupValue(CupField.BrewTemp, anchor + 2);
		await vi.advanceTimersByTimeAsync(400);
		expect(frames, "the core's settle: nothing before the dial rests 0.5 s").toEqual([]);
		await vi.advanceTimersByTimeAsync(200);
		const first = frames.find((f) => f[0] === 0);
		expect(first, 'the dialled profile went out').toBeDefined();
		expect(first![3]).toBe(Math.round((anchor + 2) * 2));
		expect((await core.profileSyncStatus()).lastPushed).toBe(profileFingerprint(profile, qc));

		// Re-activating the same profile (or the boot push) keeps the dial: no
		// bare upload over it.
		frames.length = 0;
		await app.setDesiredProfile(profile);
		await vi.advanceTimersByTimeAsync(10);
		expect(frames).toEqual([]);
		expect((await core.profileSyncStatus()).desired).toBe(profileFingerprint(profile, qc));
		// No Brew screen was involved: this cup lives in the core.
		expect(app.resolvedCup?.brewTemp.value).toBe(anchor + 2);
		expect(app.resolvedCup?.brewTemp.from).toBe('cup');

		// Another profile becomes active: this cup ends, and it stays ended
		// when the first profile comes back (Undo is how it returns).
		const other = profiles.all.find((p) => p.id !== profile.id && p.segments.length <= 20)!;
		await app.setDesiredProfile(other);
		expect(app.resolvedCup?.brewTemp.from).toBe('profile');
		await app.setDesiredProfile(profile);
		expect((await core.profileSyncStatus()).desired).toBe(profileFingerprint(profile, {}));
	});
});

describe('a group-head shot records the dial (F7 validation P2)', () => {
	it('a shot started at the machine after a dial change records the dialled profile', async () => {
		const { loadCore } = await import('#lib/core/index.js');
		const { CremaApp } = await import('#lib/state/app.svelte.js');
		const { getActiveShotStore } = await import('#lib/state/active-shot.svelte.js');
		const { getProfileStore, brewTempRange, preinfusionDial } = await import(
			'#lib/profiles/index.js'
		);
		const { getSettingsStore } = await import('#lib/settings/index.js');
		const core = await loadCore();
		core.reset();
		await core.setDesiredProfile(null, 0);
		// A reset keeps this cup (#662): start each test with none.
		await core.loadCupJson(null, 0);
		const app = new CremaApp(core, null);
		const internals = app as unknown as { applyCoreOutput(o: CoreOutput): void };
		const profiles = getProfileStore();
		await profiles.ensureLoaded();
		const profile = profiles.all.find(
			(p) =>
				p.segments.length >= 2 &&
				p.segments.length <= 20 &&
				brewTempRange(p).max >= brewTempRange(p).anchor + 2 &&
				preinfusionDial(p).adjustable
		);
		if (!profile) throw new Error('no suitable built-in profile');
		profiles.setActive(profile.id);
		getSettingsStore().set('stopOnWeight', false);
		await app.setDesiredProfile(profile);

		// The dial moves, rests, and goes to the core; no Coffee tap follows.
		const anchor = brewTempRange(profile).anchor;
		const preinf = preinfusionDial(profile).seconds + 2;
		await app.setCupValue(CupField.BrewTemp, anchor + 2);
		await app.setCupValue(CupField.Preinf, preinf);
		await app.setCupValue(CupField.Yield, profile.yieldOut + 4);
		await vi.advanceTimersByTimeAsync(600);

		// The shot starts at the group head.
		getActiveShotStore().clear();
		internals.applyCoreOutput({ events: [{ type: 'ShotStarted' }], commands: [] } as CoreOutput);
		const recorded = getActiveShotStore().brewParams;
		expect(recorded, 'the group-head shot has a dial snapshot').not.toBeNull();
		expect(recorded!.brewTemp).toBeCloseTo(anchor + 2, 5);
		expect(recorded!.preinfuseTarget).toBeCloseTo(preinf, 5);
		expect(recorded!.yieldTarget).toBeCloseTo(profile.yieldOut + 4, 5);
		expect(recorded!.stopOnWeight).toBe(false);
		// History's as-run profile is the core's since F10 (the profile the DE1
		// held): `a_shot_records_the_profile_and_overrides_the_de1_ran`.
		getActiveShotStore().clear();
	});
});
