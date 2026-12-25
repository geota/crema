/**
 * A shot's dose and where it came from (#666): shot detail's provenance
 * line, and the machine-shot dose edit through the core's `edit_shot_dose`
 * (the source becomes typed, the weighed capture stays). Its Save, with the
 * bag settle, is `shot-edits.vitest.ts`.
 */

import { beforeAll, beforeEach, describe, expect, it } from 'vitest';
import { initTestWasm } from '#lib/testing/test-init.js';
import { DoseSource } from '#lib/core/crema-core.js';
import type { ShotMetadata, StoredShot } from './model';
import { doseProvenance, editedShotDose } from './dose-edit';

const doseProvenanceLine = (m: ShotMetadata, unit: 'g') => doseProvenance(m, unit).line;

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

	it('gives the source on its own, for under the dose stepper', () => {
		const source = (m: ShotMetadata) => doseProvenance(m, 'g').source;
		expect(source({ dose: 18.1, doseSource: DoseSource.Scale, doseWeighed: WEIGHED })).toBe('weighed on Lunar');
		expect(source({ dose: 18.4, doseSource: DoseSource.Typed, doseWeighed: WEIGHED })).toBe(
			'typed (weighed 18.1 g)'
		);
		expect(source({ dose: 18, doseSource: DoseSource.Profile })).toBe('from profile');
		expect(source({ dose: 18 })).toBeNull();
		expect(source({})).toBeNull();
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
});
