/**
 * Import de1app settings (#656) through the real wasm: the shared fixture
 * `settings.tdb` is planned over the store's settings, nothing is saved until
 * the plan is applied, and applying it saves the matched fields and pushes
 * the bundle (`onReplaced`).
 */
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { beforeAll, beforeEach, describe, expect, it } from 'vitest';
import { initTestWasm } from '#lib/testing/test-init.js';
import { DEFAULT_SETTINGS, SettingsStore } from './store.svelte';
import {
	ALREADY_IMPORTED,
	NOT_A_SETTINGS_TDB,
	NOTHING_TO_IMPORT,
	applyDe1appImport,
	reviewDe1appImport
} from './de1app-import';

const FIXTURE = readFileSync(resolve(process.cwd(), '../core/de1-domain/tests/fixtures/de1app/settings.tdb'), 'utf8');

beforeAll(async () => {
	await initTestWasm();
});

describe('import de1app settings', () => {
	let store: SettingsStore;
	beforeEach(() => {
		localStorage.clear();
		store = new SettingsStore();
		store.replaceAll({ ...DEFAULT_SETTINGS });
	});

	it('plans the fixture, then saves only on apply', () => {
		const before = store.current;
		const review = reviewDe1appImport(FIXTURE, store);
		if (review.kind !== 'changes') throw new Error(`expected changes, got ${review.kind}`);
		expect(review.plan.changes.map((c) => c.key)).toEqual([
			'machineSchedule',
			'idleSleepMin',
			'usbChargingMode',
			'defaultDoseG',
			'qcSteamTempC',
			'qcSteamTimeS',
			'qcHotWaterTempC',
			'qcHotWaterMode',
			'qcHotWaterVolumeMl',
			'qcFlushTimeS'
		]);
		expect(review.message).toContain('Steam temperature: 148 °C → 160 °C');
		expect(review.message).toContain(
			'Not imported, no Crema setting takes them: Awake window on a classic DE1 (it sleeps by Sleep after), Yield, Grinder model, Grinder setting, Flush flow, Keep scale on, Bluetooth addresses.'
		);
		expect(review.confirmLabel).toBe('Import 10 settings');
		expect(store.current).toEqual(before);

		let pushed = 0;
		store.onReplaced = () => pushed++;
		expect(applyDe1appImport(review.plan, store)).toBe('Imported 10 settings from de1app');
		expect(pushed).toBe(1);
		const s = store.current;
		expect(s.machineSchedule?.enabled).toBe(true);
		expect(s.machineSchedule?.sleeps).toEqual([]);
		expect(s.machineSchedule?.wakes).toEqual([
			{ hour: 7, minute: 5, days: [], enabled: true, keepAwakeMin: 720 }
		]);
		expect(s.idleSleepMin).toBe(60);
		expect(s.usbChargingMode).toBe('smartHigh');
		expect(s.defaultDoseG).toBe(18.5);
		expect(s.qcSteamTempC).toBe(160);
		expect(s.qcSteamTimeS).toBe(45);
		expect(s.qcHotWaterTempC).toBe(85);
		expect(s.qcHotWaterMode).toBe('volume');
		expect(s.qcHotWaterVolumeMl).toBe(200);
		expect(s.qcFlushTimeS).toBe(6);
		// Persisted: a fresh store reads the imported values back.
		expect(new SettingsStore().current.qcSteamTempC).toBe(160);

		// The same file again changes nothing.
		expect(reviewDe1appImport(FIXTURE, store)).toEqual({ kind: 'nothing', message: ALREADY_IMPORTED });
	});

	it('says so for a file with nothing to use and for one that is not a settings.tdb', () => {
		expect(reviewDe1appImport('', store)).toEqual({ kind: 'nothing', message: NOTHING_TO_IMPORT });
		expect(reviewDe1appImport('grinder_model {Niche Zero}\n', store)).toEqual({
			kind: 'nothing',
			message: NOTHING_TO_IMPORT
		});
		expect(reviewDe1appImport('one {two', store)).toEqual({ kind: 'invalid', message: NOT_A_SETTINGS_TDB });
	});
});
