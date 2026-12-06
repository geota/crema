/**
 * Brew Log rows in the history store (issue #10): the manual-save path
 * persists a zero-sample row with no DE1 machine stamp, the reload keeps
 * the brew fields, and `isBrewLog` is the one local-only gate.
 */
import { beforeAll, beforeEach, describe, expect, it } from 'vitest';
import { initTestWasm } from '#lib/testing/test-init.js';
import { BeanLibraryStore } from '#lib/bean/store.svelte.js';
import { coerceBean } from '#lib/bean/model.js';
import { brewLogSeeds, brewMethodPresets, guidedPrefillWeights } from '#lib/brew/methods.js';
import { brews_remaining_estimate } from '#lib/wasm/de1_wasm.js';
import { BREW_SERIES_CAP, HistoryStore, downsampleBrewSeries } from './store.svelte';
import { plannedStaircase } from '#lib/brew/staircase.js';
import { isBrewLog, isManualLog, ratioLabel, type StoredShot } from './model';

const input = {
	method: 'pourover',
	completedAt: 1_700_000_000_000,
	bean: null,
	dose: 15,
	waterG: 250,
	yieldOut: null,
	grinderSetting: '22',
	brewTempC: 94,
	durationMs: 185_000,
	rating: null,
	notes: null,
	nextPlan: null
};

beforeEach(() => localStorage.clear());

describe('HistoryStore.addManualBrew', () => {
	it('saves a zero-sample brew row with NO machine stamp', () => {
		const store = new HistoryStore();
		const row = store.addManualBrew(input);
		expect(row.record.samples).toEqual([]);
		expect(row.brewMethod).toBe('pourover');
		expect(row.metadata.waterG).toBe(250);
		expect(row.machine).toBeUndefined();
		expect(row.decentId).toBeUndefined();
		expect(isBrewLog(row)).toBe(true);
		expect(isManualLog(row)).toBe(true);
	});

	it('keeps the brew fields across a reload (no silent upcast to espresso)', () => {
		const first = new HistoryStore();
		const row = first.addManualBrew(input);
		const reloaded = new HistoryStore().get(row.id);
		expect(reloaded?.brewMethod).toBe('pourover');
		expect(reloaded?.metadata.waterG).toBe(250);
		expect(reloaded?.machine ?? undefined).toBeUndefined();
		expect(reloaded && isBrewLog(reloaded)).toBe(true);
	});
});

describe('isBrewLog', () => {
	it('is keyed on brewMethod alone — machine espresso is not a brew', () => {
		expect(isBrewLog({ brewMethod: null })).toBe(false);
		expect(isBrewLog({})).toBe(false);
		expect(isBrewLog({ brewMethod: 'espresso' })).toBe(true);
		expect(isBrewLog({ brewMethod: 'aeropress' })).toBe(true);
	});
	it('covers guided brews — a recorded weight series does not make a row uploadable', () => {
		const guided = {
			brewMethod: 'pourover',
			record: { duration: 180_000, samples: [] },
			brewSeries: { samples: [{ elapsedMs: 0, weightG: 0 }], stageMarks: [] }
		} as unknown as StoredShot;
		expect(isBrewLog(guided)).toBe(true);
		expect(isManualLog(guided)).toBe(false);
	});
});

// ── #99 drift fixes: core-backed rules the web now calls ──────────────

describe('isBrewLog / manual-save normalization (drift bug 8)', () => {
	it('treats an empty brewMethod as a brew, like the core', () => {
		expect(isBrewLog({ brewMethod: '' })).toBe(true);
	});

	it('never persists an empty method', () => {
		const store = new HistoryStore();
		const row = store.addManualBrew({ ...input, method: '  ' });
		expect(row.brewMethod).toBeNull();
	});

	it('a blank method patch leaves the manual row a brew', () => {
		const store = new HistoryStore();
		const row = store.addManualBrew(input);
		store.updateManualBrew(row.id, { method: '' });
		expect(store.get(row.id)?.brewMethod).toBe('pourover');
	});
});

describe('core-backed brew-log rules', () => {
	beforeAll(async () => {
		await initTestWasm();
	});

	it('ratioLabel uses the core rule — no invented 18 g espresso dose (drift bug 6)', () => {
		const store = new HistoryStore();
		const esp = store.addManualBrew({ ...input, method: 'espresso', dose: null, waterG: null, yieldOut: 36 });
		expect(ratioLabel(esp)).toBe('1:—');
		const pour = store.addManualBrew(input);
		expect(ratioLabel(pour)).toBe('1:16.7');
	});

	it('brewLogSeeds opens on the last-used method and keeps the preset table in core', () => {
		localStorage.setItem('crema.brewlog.lastMethod.v1', 'aeropress');
		// The bag's saved grind for the active grinder (none here: the "no
		// grinder" slot) and this method's family, never its legacy
		// grinderSetting (REVIEW-FINAL S4) and never the espresso row (#833).
		const espresso = { grinderId: '', grinderName: '', grind: '9.5', starred: false };
		const bag = {
			...coerceBean({ id: 'b1', name: 'House', grinderSetting: '9' })!,
			grinds: [espresso, { grinderId: '', grinderName: '', grind: '20', starred: false, family: 'aeropress' }]
		};
		const s = brewLogSeeds({ method: null, beanId: 'b1', bag, grinder: null, prefill: undefined, rows: [] });
		expect(s.method).toBe('aeropress');
		expect(s.dose).toBe(14);
		expect(s.water).toBe(220);
		expect(s.grind).toBe(20);
		const espressoOnly = { ...bag, grinds: [espresso] };
		const t = brewLogSeeds({ method: null, beanId: 'b1', bag: espressoOnly, grinder: null, prefill: undefined, rows: [] });
		expect(t.grind).toBeNull();
		expect(brewMethodPresets().map((p) => p.id)).not.toContain('other');
		expect(brewMethodPresets()[0]).toMatchObject({ id: 'espresso', label: 'Espresso', seedYieldG: 36 });
	});

	it('resettleBean leaves a full bag alone when the dose is unchanged (drift bug 7)', () => {
		const lib = new BeanLibraryStore();
		lib.upsertBean({ ...coerceBean({ id: 'b1', name: 'House' })!, bagSize: 250, remaining: 250 });
		lib.resettleBean('b1', null, 18, 18);
		expect(lib.getBean('b1')?.remaining).toBe(250);
		// Only the net +2 g comes off; the old full-credit-then-debit lost 18 g.
		lib.resettleBean('b1', null, 18, 20);
		expect(lib.getBean('b1')?.remaining).toBe(248);
	});

	it('resettleBean gives back no more than the row took (#303)', () => {
		const lib = new BeanLibraryStore();
		lib.upsertBean({ ...coerceBean({ id: 'b1', name: 'House' })!, bagSize: 250, remaining: 0 });
		// Took 10 of an 18 g dose: 14 g still used all 10.
		expect(lib.resettleBean('b1', 10, 18, 14)).toBe(10);
		expect(lib.getBean('b1')?.remaining).toBe(0);
		// 5 g puts 5 back, and the row now records 5.
		expect(lib.resettleBean('b1', 10, 18, 5)).toBe(5);
		expect(lib.getBean('b1')?.remaining).toBe(5);
	});

	it('brews_remaining_estimate uses the bag’s own mean dose', () => {
		expect(brews_remaining_estimate(200, Float32Array.from([30, 30]))).toBe(6);
		expect(brews_remaining_estimate(180, new Float32Array())).toBe(10);
	});

	it('thins a guided series with the core picker, keeping the ends and every stage mark', () => {
		const samples = Array.from({ length: 4500 }, (_, i) => ({
			elapsedMs: i * 50,
			weightG: i / 18
		}));
		const stageMarks = [
			{ elapsedMs: 0, stepIndex: 0, targetWaterG: 45 },
			{ elapsedMs: 45_000, stepIndex: 1, targetWaterG: 250 },
			{ elapsedMs: 130_000, stepIndex: 2 }
		];
		const thin = downsampleBrewSeries({ samples, stageMarks });
		// Every Nth (N = len / cap) plus the last: ~cap, never the raw 4500.
		expect(thin.samples.length).toBeLessThanOrEqual(BREW_SERIES_CAP * 1.1);
		expect(thin.samples.length).toBeGreaterThanOrEqual(BREW_SERIES_CAP);
		expect(thin.samples[0]).toBe(samples[0]);
		expect(thin.samples.at(-1)).toBe(samples.at(-1));
		expect(thin.stageMarks).toEqual(stageMarks);
		// The chart's end (last sample) is unchanged, so the staircase still
		// runs to the same place over the thinned curve.
		const endMs = thin.samples.at(-1)!.elapsedMs;
		expect(plannedStaircase(thin.stageMarks, endMs).at(-1)?.t1Ms).toBe(224_950);
		// Short series pass through untouched.
		const short = { samples: samples.slice(0, 10), stageMarks };
		expect(downsampleBrewSeries(short)).toBe(short);
	});

	it('a guided espresso seeds its measured final weight as the yield (drift bug 9)', () => {
		localStorage.removeItem('crema.brewlog.lastMethod.v1');
		// A prior espresso with a different yield must not win over the measurement.
		const rows = [{ brewMethod: 'espresso', doseG: 18, yieldG: 40, durationMs: 0 }];
		const w = guidedPrefillWeights('espresso', 38.4, 36);
		expect(w).toEqual({ waterG: null, yieldOut: 38.4 });
		const s = brewLogSeeds({
			method: null,
			beanId: null,
			prefill: { method: 'espresso', dose: 18, durationMs: 29_000, ...w },
			rows
		});
		expect(s.method).toBe('espresso');
		expect(s.water).toBeCloseTo(38.4); // the form's espresso field is beverage-out
		// A filter guided brew keeps the weight as water-in.
		expect(guidedPrefillWeights('pourover', 251, 250)).toEqual({ waterG: 251, yieldOut: null });
		// No scale: the plan stands in.
		expect(guidedPrefillWeights('espresso', null, 36)).toEqual({ waterG: null, yieldOut: 36 });
	});
});
