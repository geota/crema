/**
 * `common-mapping.vitest` — the flat web `Settings` ↔ shared core `CommonSettings`
 * mapping that backs the cross-shell backup + the nested persisted store shape.
 * Pins the field renames, the `showVolume`↔`dispensedVolume` chart-key alias, the
 * `themeMode:"system"` coercion, and that web-only platform extras survive.
 */

import { beforeAll, describe, it, expect } from 'vitest';
import { initTestWasm } from '#lib/testing/test-init.js';
import { ButtonAction, ButtonContext, GraphBehind, KeepAwakeMode, ScaleRole, type CommonSettings } from '#lib/core/crema-core.js';
import {
	settingsToCommon,
	applyCommonToSettings,
	settingsPlatformExtras,
	withLegacyPlatformKeys,
	withAsciiWebhookHost,
	DEFAULT_SETTINGS,
	brewCueSoundOn,
	brewCueHapticsOn,
	resolveTheme,
	type Settings
} from './store.svelte';

describe('common-settings mapping', () => {
	it('round-trips every renamed common field', () => {
		const s: Settings = {
			...DEFAULT_SETTINGS,
			theme: 'light',
			autoTareOnShotStart: false,
			steamEcoMode: true,
			groupFlushBeforeShot: true,
			autoPurgeAfterSteam: true,
			defaultPreinfusionS: 11,
			maxShotDurationS: 42,
			grinderModel: 'Niche Zero',
			baristaName: 'Ana',
			qcSteamTempC: 150
		};
		const back = applyCommonToSettings(settingsToCommon(s), DEFAULT_SETTINGS);
		expect(back.theme).toBe('light');
		expect(back.autoTareOnShotStart).toBe(false);
		expect(back.steamEcoMode).toBe(true);
		expect(back.groupFlushBeforeShot).toBe(true);
		expect(back.autoPurgeAfterSteam).toBe(true);
		expect(back.defaultPreinfusionS).toBe(11);
		expect(back.maxShotDurationS).toBe(42);
		expect(back.grinderModel).toBe('Niche Zero');
		expect(back.baristaName).toBe('Ana');
		expect(back.qcSteamTempC).toBe(150);
		// No default barista travels as absent, and an older blob without
		// the field reads as empty.
		expect(settingsToCommon(DEFAULT_SETTINGS).baristaName).toBeUndefined();
		expect(applyCommonToSettings({ ...settingsToCommon(s), baristaName: undefined }, DEFAULT_SETTINGS).baristaName).toBe('');
	});

	it('maps showVolume to the canonical dispensedVolume key (and back)', () => {
		const s: Settings = {
			...DEFAULT_SETTINGS,
			showPressure: true,
			showFlow: false,
			showVolume: true,
			showWeight: true,
			showWeightFlow: false,
			showResistance: false,
			showHeadTemp: false,
			showMixTemp: false
		};
		const common = settingsToCommon(s);
		expect(common.chartChannels).toContain('dispensedVolume');
		expect(common.chartChannels).not.toContain('volume');
		expect(common.chartChannels).toEqual(['pressure', 'dispensedVolume', 'weight']);

		const back = applyCommonToSettings(common, DEFAULT_SETTINGS);
		expect(back.showVolume).toBe(true);
		expect(back.showFlow).toBe(false);
		expect(back.showPressure).toBe(true);
		expect(back.showWeight).toBe(true);
		expect(back.showWeightFlow).toBe(false);
	});

	it('keeps themeMode "system" (follow the device) and reads unknown values as dark', () => {
		const back = applyCommonToSettings(
			{ ...settingsToCommon(DEFAULT_SETTINGS), themeMode: 'system' },
			DEFAULT_SETTINGS
		);
		expect(back.theme).toBe('system');
		expect(settingsToCommon(back).themeMode).toBe('system');
		const odd = applyCommonToSettings(
			{ ...settingsToCommon(DEFAULT_SETTINGS), themeMode: 'sepia' },
			DEFAULT_SETTINGS
		);
		expect(odd.theme).toBe('dark');
	});

	it('resolves the system theme from the OS preference', () => {
		expect(resolveTheme('system', true)).toBe('light');
		expect(resolveTheme('system', false)).toBe('dark');
		expect(resolveTheme('light', false)).toBe('light');
		expect(resolveTheme('dark', true)).toBe('dark');
	});

	it('preserves the web-only platform extras through a common overlay', () => {
		const s: Settings = {
			...DEFAULT_SETTINGS,
			density: 'compact'
		};
		const back = applyCommonToSettings(settingsToCommon(s), s);
		expect(settingsPlatformExtras(back)).toMatchObject({
			density: 'compact'
		});
	});

	it('the webhooks are common settings now (#661, X19)', () => {
		const events = { ...DEFAULT_SETTINGS.webhookEvents, scaleConnected: true };
		const s: Settings = { ...DEFAULT_SETTINGS, webhookEnabled: true, webhookUrl: 'https://x.test/h', webhookEvents: events };
		const c = settingsToCommon(s);
		expect(c).toMatchObject({ webhookEnabled: true, webhookUrl: 'https://x.test/h', webhookEvents: events });
		expect(settingsPlatformExtras(s)).not.toHaveProperty('webhookUrl');
		const back = applyCommonToSettings(c, DEFAULT_SETTINGS);
		expect(back.webhookEnabled).toBe(true);
		expect(back.webhookUrl).toBe('https://x.test/h');
		expect(back.webhookEvents).toEqual(events);
		// The defaults are the core's.
		expect(DEFAULT_SETTINGS.webhookEnabled).toBe(false);
		expect(DEFAULT_SETTINGS.webhookUrl).toBe('');
		expect(DEFAULT_SETTINGS.webhookEvents).toEqual({
			shotCompleted: true,
			machineError: true,
			profileUploaded: false,
			scaleConnected: false,
			de1Connected: false
		});
	});

	it('pre-#661 stored or backed-up platform webhook keys carry over', () => {
		const common = settingsToCommon(DEFAULT_SETTINGS);
		delete (common as unknown as Record<string, unknown>).webhookEnabled;
		delete (common as unknown as Record<string, unknown>).webhookUrl;
		const moved = withLegacyPlatformKeys(common, { webhookEnabled: true, webhookUrl: 'https://old.test/h' });
		expect(moved.webhookEnabled).toBe(true);
		expect(moved.webhookUrl).toBe('https://old.test/h');
		// The shared value, once set, wins over a stale platform one.
		expect(
			withLegacyPlatformKeys({ ...common, webhookUrl: 'https://new.test/h' }, { webhookUrl: 'https://old.test/h' })
				.webhookUrl
		).toBe('https://new.test/h');
	});

	it('"Smooth pressure curve" is a common setting now, unset when on (X8, #630)', () => {
		expect(settingsToCommon({ ...DEFAULT_SETTINGS, smoothPressure: false }).smoothPressure).toBe(false);
		expect(settingsToCommon(DEFAULT_SETTINGS).smoothPressure).toBeUndefined();
		expect(settingsPlatformExtras(DEFAULT_SETTINGS)).not.toHaveProperty('smoothPressure');
		expect(settingsPlatformExtras(DEFAULT_SETTINGS)).not.toHaveProperty('telemetryRateHz');
		const off = applyCommonToSettings({ ...settingsToCommon(DEFAULT_SETTINGS), smoothPressure: false }, DEFAULT_SETTINGS);
		expect(off.smoothPressure).toBe(false);
		expect(applyCommonToSettings(settingsToCommon(DEFAULT_SETTINGS), off).smoothPressure).toBe(true);
	});

	it('a pre-X8 stored or backed-up platform smoothPressure: false carries over', () => {
		const common = settingsToCommon(DEFAULT_SETTINGS);
		expect(withLegacyPlatformKeys(common, { smoothPressure: false }).smoothPressure).toBe(false);
		expect(withLegacyPlatformKeys(common, { smoothPressure: true }).smoothPressure).toBeUndefined();
		// The shared value, once set, wins over a stale platform one.
		expect(withLegacyPlatformKeys({ ...common, smoothPressure: true }, { smoothPressure: false }).smoothPressure).toBe(true);
	});

	describe('guided-brew cue defaults (issue #10)', () => {
		// The never-chosen defaults come from the core.
		beforeAll(async () => {
			await initTestWasm();
		});

		it('untouched cues read sound off / haptics on and are not serialised', () => {
			expect(DEFAULT_SETTINGS.brewCueSound).toBeNull();
			expect(DEFAULT_SETTINGS.brewCueHaptics).toBeNull();
			expect(brewCueSoundOn(DEFAULT_SETTINGS)).toBe(false);
			expect(brewCueHapticsOn(DEFAULT_SETTINGS)).toBe(true);
			const json = JSON.stringify(settingsToCommon(DEFAULT_SETTINGS));
			expect(json).not.toContain('brewCueSound');
			expect(json).not.toContain('brewCueHaptics');
		});

		it('an older blob without the fields follows the defaults', () => {
			const common = settingsToCommon(DEFAULT_SETTINGS);
			delete common.brewCueSound;
			delete common.brewCueHaptics;
			const back = applyCommonToSettings(common, DEFAULT_SETTINGS);
			expect(back.brewCueSound).toBeNull();
			expect(brewCueSoundOn(back)).toBe(false);
			expect(brewCueHapticsOn(back)).toBe(true);
		});

		it('explicit choices win and round-trip', () => {
			const s: Settings = { ...DEFAULT_SETTINGS, brewCueSound: true, brewCueHaptics: false };
			const common = JSON.parse(JSON.stringify(settingsToCommon(s)));
			expect(common.brewCueSound).toBe(true);
			expect(common.brewCueHaptics).toBe(false);
			const back = applyCommonToSettings(common, DEFAULT_SETTINGS);
			expect(brewCueSoundOn(back)).toBe(true);
			expect(brewCueHapticsOn(back)).toBe(false);
		});

		it('the mode a shot switches each scale to is shared, unset while none is picked', () => {
			expect(DEFAULT_SETTINGS.scaleTimerModes).toEqual([]);
			expect(settingsToCommon(DEFAULT_SETTINGS).scaleTimerModes).toBeUndefined();
			const scaleTimerModes = [{ scale: 'Bookoo Ultra', mode: 2 }];
			const picked: Settings = { ...DEFAULT_SETTINGS, scaleTimerModes };
			expect(applyCommonToSettings(settingsToCommon(picked), DEFAULT_SETTINGS).scaleTimerModes).toEqual(scaleTimerModes);
			expect(applyCommonToSettings(settingsToCommon(DEFAULT_SETTINGS), picked).scaleTimerModes).toEqual([]);
		});

		it('turning each scale off with the DE1 is shared: unset when off, and off restores off', () => {
			for (const key of ['scaleOffOnSleep', 'doseScaleOffOnSleep'] as const) {
				expect(DEFAULT_SETTINGS[key]).toBe(false);
				expect(settingsToCommon(DEFAULT_SETTINGS)[key]).toBeUndefined();
				const on: Settings = { ...DEFAULT_SETTINGS, [key]: true };
				const back = applyCommonToSettings(settingsToCommon(on), DEFAULT_SETTINGS);
				expect([back.scaleOffOnSleep, back.doseScaleOffOnSleep]).toEqual([key === 'scaleOffOnSleep', key === 'doseScaleOffOnSleep']);
				expect(applyCommonToSettings(settingsToCommon(DEFAULT_SETTINGS), on)[key]).toBe(false);
			}
		});

		it('what is behind the graph is shared: nothing until chosen, and nothing restores nothing', () => {
			expect(DEFAULT_SETTINGS.graphBehind).toBe('off');
			expect(settingsToCommon(DEFAULT_SETTINGS).graphBehind).toBeUndefined();
			for (const graphBehind of [GraphBehind.Marked, GraphBehind.Last]) {
				const on: Settings = { ...DEFAULT_SETTINGS, graphBehind };
				expect(applyCommonToSettings(settingsToCommon(on), DEFAULT_SETTINGS).graphBehind).toBe(graphBehind);
				expect(applyCommonToSettings(settingsToCommon(DEFAULT_SETTINGS), on).graphBehind).toBe('off');
			}
		});

		it('the flow-estimate stop is shared: unset when off, and off restores off', () => {
			expect(DEFAULT_SETTINGS.flowEstimateStop).toBe(false);
			expect(JSON.stringify(settingsToCommon(DEFAULT_SETTINGS))).not.toContain('flowEstimateStop');
			const on: Settings = { ...DEFAULT_SETTINGS, flowEstimateStop: true };
			expect(settingsToCommon(on).flowEstimateStop).toBe(true);
			expect(applyCommonToSettings(settingsToCommon(on), DEFAULT_SETTINGS).flowEstimateStop).toBe(true);
			expect(applyCommonToSettings(settingsToCommon(DEFAULT_SETTINGS), on).flowEstimateStop).toBe(false);
		});

		it('hot water after the shot is shared: unset when off, and off restores off', () => {
			expect(DEFAULT_SETTINGS.waterAfterShot).toBe(false);
			expect(JSON.stringify(settingsToCommon(DEFAULT_SETTINGS))).not.toContain('waterAfterShot');
			const on: Settings = { ...DEFAULT_SETTINGS, waterAfterShot: true };
			expect(settingsToCommon(on).waterAfterShot).toBe(true);
			expect(applyCommonToSettings(settingsToCommon(on), DEFAULT_SETTINGS).waterAfterShot).toBe(true);
			expect(applyCommonToSettings(settingsToCommon(DEFAULT_SETTINGS), on).waterAfterShot).toBe(false);
		});

		it('steam from milk is on and learning off until chosen, and both are shared', () => {
			expect(DEFAULT_SETTINGS).toMatchObject({ steamFromMilk: true, steamLearnFromStops: false });
			const unset = JSON.stringify(settingsToCommon(DEFAULT_SETTINGS));
			expect(unset).not.toContain('steamFromMilk');
			expect(unset).not.toContain('steamLearnFromStops');
			const chosen: Settings = { ...DEFAULT_SETTINGS, steamFromMilk: false, steamLearnFromStops: true };
			const common = JSON.parse(JSON.stringify(settingsToCommon(chosen)));
			expect(applyCommonToSettings(common, DEFAULT_SETTINGS)).toMatchObject({ steamFromMilk: false, steamLearnFromStops: true });
			expect(applyCommonToSettings(JSON.parse(unset), chosen)).toMatchObject({ steamFromMilk: true, steamLearnFromStops: false });
		});

		it('the wake / sleep schedule is shared, and unset reads as none', () => {
			expect(DEFAULT_SETTINGS.machineSchedule).toBeNull();
			expect(JSON.stringify(settingsToCommon(DEFAULT_SETTINGS))).not.toContain('machineSchedule');
			const schedule = {
				enabled: true,
				wakes: [
					{ hour: 7, minute: 0, days: [1, 2, 3, 4, 5], enabled: true, keepAwakeMin: 60 }
				],
				sleeps: [{ hour: 22, minute: 30, days: [], enabled: true }]
			};
			const on: Settings = { ...DEFAULT_SETTINGS, machineSchedule: schedule };
			expect(applyCommonToSettings(settingsToCommon(on), DEFAULT_SETTINGS).machineSchedule).toEqual(schedule);
			expect(applyCommonToSettings(settingsToCommon(DEFAULT_SETTINGS), on).machineSchedule).toBeNull();
		});

		it('the grinder Devices switch is shared: unset when off, and off restores off', () => {
			expect(DEFAULT_SETTINGS.grinderInDevices).toBe(false);
			expect(JSON.stringify(settingsToCommon(DEFAULT_SETTINGS))).not.toContain('grinderInDevices');
			const on: Settings = { ...DEFAULT_SETTINGS, grinderInDevices: true };
			expect(settingsToCommon(on).grinderInDevices).toBe(true);
			expect(applyCommonToSettings(settingsToCommon(on), DEFAULT_SETTINGS).grinderInDevices).toBe(true);
			expect(applyCommonToSettings(settingsToCommon(DEFAULT_SETTINGS), on).grinderInDevices).toBe(false);
		});

		it('the scale-button map and its pill switch are shared (#672)', () => {
			expect(DEFAULT_SETTINGS.scaleButtons).toEqual([]);
			expect(DEFAULT_SETTINGS.showButtonFeedback).toBe(true);
			// Defaults travel as unset: an empty map, the pill on.
			const plain = JSON.stringify(settingsToCommon(DEFAULT_SETTINGS));
			expect(plain).not.toContain('showButtonFeedback');
			const map = [
				{ model: 'Skale II', role: ScaleRole.Cup, button: 2, action: ButtonAction.StartStopShot },
				{
					model: 'Skale II',
					role: ScaleRole.Cup,
					button: 2,
					context: ButtonContext.Manual,
					action: ButtonAction.NextStep
				},
				{ model: 'Decent Scale', role: ScaleRole.Cup, button: 1, long: true, action: ButtonAction.WakeSleep }
			];
			const set: Settings = { ...DEFAULT_SETTINGS, scaleButtons: map, showButtonFeedback: false };
			expect(settingsToCommon(set).scaleButtons).toEqual(map);
			expect(settingsToCommon(set).showButtonFeedback).toBe(false);
			const back = applyCommonToSettings(settingsToCommon(set), DEFAULT_SETTINGS);
			expect(back.scaleButtons).toEqual([
				{ ...map[0], long: false, context: ButtonContext.Any },
				{ ...map[1], long: false },
				{ ...map[2], context: ButtonContext.Any }
			]);
			expect(back.showButtonFeedback).toBe(false);
			// A blob without them (an older backup) reads as the defaults.
			const old = applyCommonToSettings(settingsToCommon(DEFAULT_SETTINGS), set);
			expect(old.scaleButtons).toEqual([]);
			expect(old.showButtonFeedback).toBe(true);
		});
	});
});

describe('core-owned defaults, sanitize and reset (F15)', () => {
	beforeAll(async () => {
		await initTestWasm();
	});

	it('default settings come from the core bundle', async () => {
		const { defaultCommonSettingsJson, defaultIdleSleepMin } = await import('#lib/wasm/de1_wasm.js');
		const { sanitizeCommon } = await import('./store.svelte');
		const core = JSON.parse(defaultCommonSettingsJson()) as CommonSettings;
		expect(sanitizeCommon(settingsToCommon(DEFAULT_SETTINGS))).toEqual(
			sanitizeCommon({ ...core, idleSleepMin: defaultIdleSleepMin() })
		);
		// The resolved "unset reads as" values come from the core too.
		expect(DEFAULT_SETTINGS.fanThresholdC).toBe(core.fanThresholdC);
		expect(DEFAULT_SETTINGS.usbChargingMode).toBe(core.usbChargingMode);
		expect(DEFAULT_SETTINGS.qcSteamTempC).toBe(core.qcSteamTempC);
	});

	it('a restored settings line with a wrong-typed field restores the rest', () => {
		const common = {
			...settingsToCommon(DEFAULT_SETTINGS),
			autoTare: 'yes',
			tempUnit: 'F',
			fanThresholdC: 400,
			chartChannels: ['flow', 'bogus']
		} as unknown as CommonSettings;
		const s = applyCommonToSettings(common, DEFAULT_SETTINGS);
		expect(s.tempUnit).toBe('F');
		expect(s.autoTareOnShotStart).toBe(true);
		expect(s.fanThresholdC).toBe(60);
		expect([s.showFlow, s.showPressure]).toEqual([true, false]);
	});

	it('reset keeps weightUnit, lineFrequencyHz and the grinder', async () => {
		const { getSettingsStore } = await import('./store.svelte');
		const store = getSettingsStore();
		store.onReplaced = null;
		store.set('theme', 'light');
		store.set('weightUnit', 'oz');
		store.set('lineFrequencyHz', 60);
		store.set('grinderModel', 'Niche');
		store.reset();
		expect(store.current.weightUnit).toBe('oz');
		expect(store.current.lineFrequencyHz).toBe(60);
		expect(store.current.theme).toBe('dark');
		// #488: the grinder is equipment, kept like the weight unit.
		expect(store.current.grinderModel).toBe('Niche');
		store.set('weightUnit', 'g');
		store.set('lineFrequencyHz', 0);
		store.set('grinderModel', '');
	});
});

describe('pre-unification flat settings go through the core sanitize too (F15)', () => {
	beforeAll(async () => {
		await initTestWasm();
	});

	it('an old flat settings file loads sanitized', async () => {
		const { SettingsStore } = await import('./store.svelte');
		localStorage.setItem(
			'crema.settings.v1',
			JSON.stringify({ theme: 'light', fanThresholdC: 400, weightUnit: 'stone', baristaName: 7 })
		);
		const s = new SettingsStore().current;
		expect(s.theme).toBe('light');
		expect(s.fanThresholdC).toBe(60);
		expect(s.weightUnit).toBe('g');
		expect(s.baristaName).toBe('');
		localStorage.clear();
	});

	it('reads device-local Keep screen awake without changing common settings', async () => {
		const { SettingsStore, settingsToCommon } = await import('./store.svelte');
		localStorage.setItem('crema.settings.v1', JSON.stringify({ theme: 'light' }));
		try {
			const store = new SettingsStore();
			expect(store.current.keepScreenAwake).toEqual({ mode: 'device', minutes: 30 });
			for (const choice of [
				{ mode: KeepAwakeMode.UntilSaver, minutes: 30 },
				{ mode: KeepAwakeMode.Minutes, minutes: 137 },
				{ mode: KeepAwakeMode.Always, minutes: 137 },
				{ mode: KeepAwakeMode.Device, minutes: 5 }
			]) {
				store.set('keepScreenAwake', choice);
				expect(new SettingsStore().current.keepScreenAwake).toEqual(choice);
				expect(settingsToCommon(store.current)).not.toHaveProperty('keepScreenAwake');
			}
			// Old, unknown or wrong-typed values load as the default; a bad
			// duration alone keeps the mode.
			// "Until the screensaver starts" is offered since the web saver (#841).
			for (const invalid of [null, 12, 'always', { mode: 'later', minutes: 5 }, {}]) {
				localStorage.setItem('crema.settings.v1', JSON.stringify({ common: { themeMode: 'light' }, keepScreenAwake: invalid, screenOffAfterMin: 0 }));
				const prefs = new SettingsStore().current;
				expect(prefs.keepScreenAwake).toEqual({ mode: 'device', minutes: 30 });
				expect(prefs.theme).toBe('light');
				expect(prefs).not.toHaveProperty('screenOffAfterMin');
			}
			for (const minutes of [0, -1, 1.5, 2147483648, '12']) {
				localStorage.setItem('crema.settings.v1', JSON.stringify({ common: {}, keepScreenAwake: { mode: 'minutes', minutes } }));
				expect(new SettingsStore().current.keepScreenAwake).toEqual({ mode: 'minutes', minutes: 30 });
			}
		} finally {
			localStorage.removeItem('crema.settings.v1');
		}
	});

	it('an old flat web backup line restores sanitized', async () => {
		const { getSettingsStore } = await import('./store.svelte');
		const { restoreBackup } = await import('#lib/backup/index.js');
		const store = getSettingsStore();
		store.onReplaced = null;
		const bundle = [
			JSON.stringify({ kind: 'crema-backup/v1', createdAt: 1 }),
			JSON.stringify({ kind: 'settings', _shell: 'web', tempUnit: 'F', fanThresholdC: -5 })
		].join('\n');
		await restoreBackup(bundle, 'wipe');
		expect(store.current.tempUnit).toBe('F');
		expect(store.current.fanThresholdC).toBe(0);
		store.set('tempUnit', 'C');
		store.set('fanThresholdC', 55);
	});
});

// #896: a stored non-ASCII host (allowed before #892) moves to its xn-- form.
describe('withAsciiWebhookHost', () => {
	it('rewrites only a non-ASCII host, and only to a URL the rule allows', () => {
		const idn = withAsciiWebhookHost({ ...DEFAULT_SETTINGS, webhookUrl: 'https://bücher.example/hook' });
		expect(idn.webhookUrl).toBe('https://xn--bcher-kva.example/hook');
		for (const kept of ['https://ok.example/h', 'https://bücher.example/\tx', 'https://me@bücher.example/', '']) {
			expect(withAsciiWebhookHost({ ...DEFAULT_SETTINGS, webhookUrl: kept }).webhookUrl).toBe(kept);
		}
	});
});
