/**
 * A shot's dose and where it came from (#666): shot detail's provenance
 * line, and the machine-shot dose edit through the core's `edit_shot_dose`
 * (the source becomes typed, the weighed capture stays, the bag re-settles).
 */

import { beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { initTestWasm } from '#lib/testing/test-init.js';
import { DoseSource } from '#lib/core/crema-core.js';
import { HistoryStore } from './store.svelte';
import type { ShotMetadata, StoredShot } from './model';
import { doseProvenanceLine, editedShotDose, saveShotDose } from './dose-edit';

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
		saveShotDose('shot:m', 17.5, { history, beans });
		expect(beans.resettleBean).not.toHaveBeenCalled();
		expect(history.get('shot:m')!.metadata).toMatchObject({
			dose: 17.5,
			doseSource: DoseSource.Typed
		});
	});
});
