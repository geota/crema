/**
 * A shot's dose and where it came from (#666): shot detail's provenance
 * line, and the machine-shot dose edit through the core's `edit_shot_dose`
 * (the source becomes typed, the weighed capture stays, the bag re-settles).
 */

import { beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { initTestWasm } from '#lib/testing/test-init.js';
import { DoseSource } from '#lib/core/crema-core.js';
import { BeanLibraryStore } from '#lib/bean/store.svelte.js';
import { coerceBean } from '#lib/bean/model.js';
import { HistoryStore } from './store.svelte';
import type { ShotMetadata, StoredShot } from './model';
import { doseProvenanceLine, editedShotDose, saveManualBrewEdit, saveShotDose } from './dose-edit';

beforeAll(async () => {
	await initTestWasm();
});

beforeEach(() => localStorage.clear());

const WEIGHED = { grams: 18.1, atMs: 1_796_000_000_000, scale: 'Lunar' };

function machineShot(metadata: ShotMetadata, extra: Partial<StoredShot> = {}): StoredShot {
	return {
		formatVersion: 3,
		id: 'shot:m',
		completedAt: 1_796_000_100_000,
		profileName: 'Adaptive v2',
		metadata: { yieldOut: 36.2, ...metadata },
		record: { duration: 30_000, samples: [] },
		...extra
	};
}

describe('doseProvenanceLine', () => {
	it('names where the dose came from', () => {
		const line = (m: ShotMetadata) => doseProvenanceLine(m, 'g');
		expect(line({ dose: 18.1, doseSource: DoseSource.Scale, doseWeighed: WEIGHED })).toBe(
			'18.1 g · weighed on Lunar'
		);
		expect(line({ dose: 18.1, doseSource: DoseSource.Scale })).toBe('18.1 g · weighed');
		expect(line({ dose: 18, doseSource: DoseSource.Typed })).toBe('18.0 g · typed');
		expect(line({ dose: 18, doseSource: DoseSource.Profile })).toBe('18.0 g · from profile');
		expect(line({ dose: 18.4, doseSource: DoseSource.Typed, doseWeighed: WEIGHED })).toBe(
			'18.4 g · typed (weighed 18.1 g)'
		);
		expect(line({ dose: 18 })).toBe('18.0 g');
		expect(line({})).toBeNull();
	});

	it('a malformed weighed capture is never "weighed NaN g" (review-759)', () => {
		const bad = { grams: 'x', atMs: 0 } as unknown as ShotMetadata['doseWeighed'];
		expect(doseProvenanceLine({ dose: 18.4, doseSource: DoseSource.Typed, doseWeighed: bad }, 'g')).toBe(
			'18.4 g · typed'
		);
		const nan = { grams: Number.NaN, atMs: 0 };
		expect(doseProvenanceLine({ dose: 18.4, doseSource: DoseSource.Typed, doseWeighed: nan }, 'g')).toBe(
			'18.4 g · typed'
		);
	});
});

describe("a machine shot's dose edit", () => {
	it("the core's rule: the new dose, typed", () => {
		const shot = machineShot({ dose: 18.1, doseSource: DoseSource.Scale, doseWeighed: WEIGHED });
		expect(editedShotDose(shot, 18.4)).toEqual({ dose: 18.4, doseSource: DoseSource.Typed });
		// A dose that isn't positive clears it (the core's rule).
		expect(editedShotDose(shot, 0)).toEqual({ dose: null, doseSource: null });
	});

	it('sets "typed", keeps doseWeighed, and re-settles the bag', () => {
		const history = new HistoryStore();
		history.insertPulled(
			machineShot(
				{ dose: 18.1, doseSource: DoseSource.Scale, doseWeighed: WEIGHED },
				{ bean: { beanId: 'bean:1', name: 'Guji' }, bagDebit: 18.1 } as Partial<StoredShot>
			)
		);
		const beans = { resettleBean: vi.fn(() => 18.4) };
		saveShotDose('shot:m', 18.4, { history, beans });
		expect(beans.resettleBean).toHaveBeenCalledWith('bean:1', 18.1, 18.1, 18.4);
		const after = new HistoryStore().get('shot:m')!;
		expect(after.metadata).toMatchObject({
			dose: 18.4,
			doseSource: DoseSource.Typed,
			doseWeighed: WEIGHED,
			yieldOut: 36.2
		});
		expect(after.bagDebit).toBe(18.4);
		expect(doseProvenanceLine(after.metadata, 'g')).toBe('18.4 g · typed (weighed 18.1 g)');
	});

	it("a manual log never moves the bag here: its dose has its own edit (review-759)", () => {
		const history = new HistoryStore();
		history.insertPulled(
			machineShot(
				{ dose: 15 },
				{ brewMethod: 'v60', bean: { beanId: 'bean:1', name: 'Guji' }, bagDebit: 15 } as Partial<StoredShot>
			)
		);
		const beans = { resettleBean: vi.fn(() => 16) };
		saveShotDose('shot:m', 16, { history, beans });
		expect(beans.resettleBean).not.toHaveBeenCalled();
		expect(history.get('shot:m')!.metadata.dose).toBe(15);
		expect(history.get('shot:m')!.bagDebit).toBe(15);
	});

	it('a shot with no bag only changes the dose', () => {
		const history = new HistoryStore();
		history.insertPulled(machineShot({ dose: 18, doseSource: DoseSource.Profile }));
		const beans = { resettleBean: vi.fn(() => null) };
		expect(saveShotDose('shot:m', 17.5, { history, beans })).toBe(true);
		expect(beans.resettleBean).not.toHaveBeenCalled();
		expect(history.get('shot:m')!.metadata).toMatchObject({
			dose: 17.5,
			doseSource: DoseSource.Typed
		});
	});

	it('a Save that changes nothing writes nothing and moves no bag (X43)', () => {
		const history = new HistoryStore();
		history.insertPulled(
			machineShot(
				{ dose: 18.1, doseSource: DoseSource.Scale, doseWeighed: WEIGHED },
				{ bean: { beanId: 'bean:1', name: 'Guji' }, bagDebit: 18.1 } as Partial<StoredShot>
			)
		);
		const setShotDose = vi.spyOn(history, 'setShotDose');
		const beans = { resettleBean: vi.fn(() => 18.1) };
		expect(saveShotDose('shot:m', 18.1, { history, beans })).toBe(false);
		expect(beans.resettleBean).not.toHaveBeenCalled();
		expect(setShotDose).not.toHaveBeenCalled();
		// Still weighed: the source flips only with a real change.
		expect(history.get('shot:m')!.metadata.doseSource).toBe(DoseSource.Scale);
	});

	it.each([
		{ mark: 'a replay', extra: { replay: true } },
		{ mark: "a remote's copy of the hub's shot", extra: { mirrorCopy: true } }
	])('$mark took nothing from the bag: its dose edit moves none', ({ extra }) => {
		const history = new HistoryStore();
		history.insertPulled(
			machineShot({ dose: 18, doseSource: DoseSource.Profile }, {
				bean: { beanId: 'bean:1', name: 'Guji' },
				bagDebit: 0,
				...extra
			} as Partial<StoredShot>)
		);
		const beans = { resettleBean: vi.fn(() => 2) };
		expect(saveShotDose('shot:m', 20, { history, beans })).toBe(true);
		expect(beans.resettleBean).not.toHaveBeenCalled();
		expect(history.get('shot:m')!.metadata.dose).toBe(20);
		expect(history.get('shot:m')!.bagDebit).toBe(0);
	});
});

describe("a machine shot's dose Save settles the bag from what the row took (X43)", () => {
	/** A bag of `bagSize` (0 = sizeless) holding `remaining`, and a shot of `dose` that took `bagDebit`. */
	function setup(bagSize: number, remaining: number, dose: number, bagDebit: number) {
		const beans = new BeanLibraryStore();
		beans.upsertBean({ ...coerceBean({ id: 'bean:1', name: 'House' })!, bagSize, remaining });
		const history = new HistoryStore();
		history.insertPulled(
			machineShot({ dose, doseSource: DoseSource.Profile }, {
				bean: { beanId: 'bean:1', name: 'House' },
				bagDebit
			} as Partial<StoredShot>)
		);
		const stores = { history, beans };
		const bag = (): number | null | undefined => beans.getBean('bean:1')?.remaining;
		return { stores, history, bag };
	}

	it('a raise debits only the extra', () => {
		const t = setup(250, 200, 18, 18);
		saveShotDose('shot:m', 20, t.stores);
		expect(t.bag()).toBeCloseTo(198, 4);
		expect(t.history.get('shot:m')!.bagDebit).toBeCloseTo(20, 4);
	});

	it('a drop below what the row took credits the difference back', () => {
		const t = setup(250, 200, 18, 18);
		saveShotDose('shot:m', 15, t.stores);
		expect(t.bag()).toBeCloseTo(203, 4);
		expect(t.history.get('shot:m')!.bagDebit).toBeCloseTo(15, 4);
	});

	it('a drop that stays above what the row took moves nothing (the bag ran out under it)', () => {
		// The shot asked 18 g of a bag holding 10: it took 10 and emptied it.
		const t = setup(250, 0, 18, 10);
		saveShotDose('shot:m', 14, t.stores);
		expect(t.bag()).toBe(0);
		expect(t.history.get('shot:m')!.bagDebit).toBeCloseTo(10, 4);
		expect(t.history.get('shot:m')!.metadata.dose).toBe(14);
	});

	it('a sizeless bag takes the credit back too', () => {
		const t = setup(0, 50, 18, 18);
		saveShotDose('shot:m', 16, t.stores);
		expect(t.bag()).toBeCloseTo(52, 4);
		expect(t.history.get('shot:m')!.bagDebit).toBeCloseTo(16, 4);
	});

	it('stepping up and back, then Save, leaves the bag and the row as they were', () => {
		const t = setup(250, 200, 18, 18);
		const before = t.history.get('shot:m');
		expect(saveShotDose('shot:m', 18, t.stores)).toBe(false);
		expect(t.bag()).toBe(200);
		expect(t.history.get('shot:m')).toBe(before);
	});
});

describe('manual brew dose edits validate before any side effects (#899)', () => {
	function bagged(manual: boolean): StoredShot {
		return machineShot({ dose: 15 }, {
			...(manual ? { brewMethod: 'v60' } : {}),
			bean: { beanId: 'bean:1', name: 'Guji' },
			bagDebit: 15
		} as Partial<StoredShot>);
	}

	it.each([
		{ manual: false, completedAt: undefined },
		{ manual: true, completedAt: Date.now() + 86_400_000 },
		{ manual: true, completedAt: 0 },
		{ manual: true, completedAt: Number.NaN }
	])('refuses $manual / $completedAt before marking, debiting or saving', ({ manual, completedAt }) => {
		const history = new HistoryStore();
		history.insertPulled(bagged(manual));
		const before = history.get('shot:m');
		const storedBefore = new HistoryStore().get('shot:m');
		const beans = { resettleBean: vi.fn(() => 16) };
		const mark = vi.fn();
		const setDebit = vi.spyOn(history, 'setBagDebit');
		const update = vi.spyOn(history, 'updateManualBrew');
		expect(saveManualBrewEdit('shot:m', { dose: 16, completedAt }, { history, beans }, mark)).toBe(false);
		expect(mark).not.toHaveBeenCalled();
		expect(beans.resettleBean).not.toHaveBeenCalled();
		expect(setDebit).not.toHaveBeenCalled();
		expect(update).not.toHaveBeenCalled();
		expect(history.get('shot:m')).toEqual(before);
		expect(new HistoryStore().get('shot:m')).toEqual(storedBefore);
	});

	it('a non-dose edit still saves without marking or moving inventory', () => {
		const history = new HistoryStore();
		history.insertPulled(bagged(true));
		const mark = vi.fn();
		const beans = { resettleBean: vi.fn(() => 16) };
		expect(saveManualBrewEdit('shot:m', { waterG: 250 }, { history, beans }, mark)).toBe(true);
		expect(mark).not.toHaveBeenCalled();
		expect(beans.resettleBean).not.toHaveBeenCalled();
		const after = new HistoryStore().get('shot:m')!;
		expect(after.metadata.waterG).toBe(250);
		expect(after.metadata.dose).toBe(15);
		expect(after.bagDebit).toBe(15);
	});

	it('an accepted dose edit marks first, then re-settles the bag and saves the row', () => {
		const history = new HistoryStore();
		history.insertPulled(bagged(true));
		const mark = vi.fn();
		const beans = { resettleBean: vi.fn(() => {
			expect(mark).toHaveBeenCalledOnce();
			return 16;
		}) };
		expect(saveManualBrewEdit('shot:m', { dose: 16 }, { history, beans }, mark)).toBe(true);
		expect(beans.resettleBean).toHaveBeenCalledWith('bean:1', 15, 15, 16);
		const after = new HistoryStore().get('shot:m')!;
		expect(after.metadata.dose).toBe(16);
		expect(after.bagDebit).toBe(16);
	});
});
