/**
 * Brew's words for the dose scale (#666): the one weight tile (Option A) for
 * each of the core's `weight_chip` answers, and the Dose stepper's line,
 * badge, live weight and action for each `DoseFollowStatus`.
 */
import { beforeAll, describe, expect, it } from 'vitest';
import { initTestWasm } from '#lib/testing/test-init.js';
import { DoseFollowStatus, WeightChipShows, type DoseFollowView } from '#lib/core/crema-core.js';
import { doseStepperView, weightChipDisplay } from './dose-brew';

beforeAll(async () => {
	await initTestWasm();
});

const AT = new Date(2026, 11, 6, 7, 38).getTime();
const USED = new Date(2026, 11, 6, 7, 41).getTime();
const f = (status: DoseFollowStatus, extra: Partial<DoseFollowView> = {}): DoseFollowView => ({
	status,
	...extra
});

describe('weightChipDisplay (Option A)', () => {
	const chip = (shows: WeightChipShows, follow: DoseFollowView | null = null) =>
		weightChipDisplay(shows, { follow, doseName: 'Skale II', ratio: '1:2.2' });

	it('the cup scale: one scale, the shot, after it, and a dose scale gone', () => {
		expect(chip(WeightChipShows.Scale)).toMatchObject({ label: 'Weight', phoneLabel: 'Scale', scale: 'cup', note: null });
		expect(chip(WeightChipShows.Cup)).toMatchObject({ label: 'Cup', scale: 'cup', note: '↻ now the cup' });
		expect(chip(WeightChipShows.CupAfterShot)).toMatchObject({
			label: 'Cup',
			note: 'shot · then the dose',
			phoneNote: 'shot done'
		});
		expect(chip(WeightChipShows.DoseGone)).toMatchObject({
			label: 'Cup',
			phoneLabel: 'Scale',
			note: 'dose scale gone'
		});
	});

	it('the dose scale, by follow status', () => {
		expect(chip(WeightChipShows.Dose, f(DoseFollowStatus.Captured, { doseG: 18.1, liveG: 18.12, capturedAtMs: AT }))).toMatchObject({
			label: 'Dose',
			scale: 'dose',
			doseG: 18.1,
			weighed: true,
			note: 'Skale II · 7:38 · 1:2.2',
			phoneNote: 'weighed 7:38'
		});
		expect(chip(WeightChipShows.Dose, f(DoseFollowStatus.Weighing, { liveG: 14.2 }))).toMatchObject({
			doseG: 14.2,
			weighed: false,
			note: 'Skale II · weighing…',
			phoneNote: 'weighing…'
		});
		expect(chip(WeightChipShows.Dose, f(DoseFollowStatus.Paused, { liveG: 0 })).note).toBe('Skale II · following paused');
		expect(chip(WeightChipShows.Dose, f(DoseFollowStatus.Used, { liveG: 0 })).phoneNote).toBe('weigh again');
		expect(chip(WeightChipShows.Dose, f(DoseFollowStatus.Waiting, { liveG: 0 }))).toMatchObject({
			note: 'Skale II · tare, then weigh',
			phoneNote: 'Skale II'
		});
	});
});

describe('doseStepperView (the DoseStates board)', () => {
	const view = (follow: DoseFollowView | null, cupGone = false) =>
		doseStepperView({ follow, doseName: 'Skale II', unit: 'g', ratio: '1:2.2', cupGone });

	it('one case per DoseFollowStatus', () => {
		expect(view(f(DoseFollowStatus.Off))).toEqual({ badge: null, line: null, action: null });
		expect(view(f(DoseFollowStatus.Waiting))).toEqual({ badge: null, line: 'Skale II · tare, then weigh', action: null });
		expect(view(f(DoseFollowStatus.Waiting, { aboveRange: true, liveG: 142.6 })).line).toBe(
			'142.6 g on the scale · tare with the cup on'
		);
		// The live weight is in the line; the stepper keeps its value (owner, as Android).
		expect(view(f(DoseFollowStatus.Weighing, { liveG: 14.2 }))).toEqual({
			badge: null,
			line: 'weighing… · 14.2 g · holds when steady',
			action: null
		});
		expect(view(f(DoseFollowStatus.Weighing)).line).toBe('weighing… · holds when steady');
		expect(view(f(DoseFollowStatus.Captured, { doseG: 18.1, capturedAtMs: AT }))).toEqual({
			badge: 'Weighed',
			line: 'Skale II · 7:38 · ratio 1:2.2',
			action: { kind: 'pause', label: 'Pause following' }
		});
		expect(view(f(DoseFollowStatus.Typed, { doseG: 18.1 }))).toMatchObject({
			badge: 'Typed',
			line: 'the next steady weigh replaces it'
		});
		expect(view(f(DoseFollowStatus.Held, { doseG: 18.4 }))).toMatchObject({
			badge: 'Weighed',
			line: 'next shot: 18.4 g weighed',
			action: null
		});
		expect(view(f(DoseFollowStatus.Used, { usedAtMs: USED })).line).toBe('used by the 7:41 shot · weigh again');
		expect(view(f(DoseFollowStatus.Paused))).toMatchObject({
			line: 'following paused for today',
			action: { kind: 'resume', label: 'Resume following' }
		});
		expect(view(f(DoseFollowStatus.Stale, { capturedAtMs: AT }))).toMatchObject({
			line: 'Skale II disconnected · last weigh 7:38',
			action: null
		});
		expect(view(null)).toEqual({ badge: null, line: null, action: null });
	});

	it("one scale: the core's offer, and nothing without it", () => {
		expect(view(f(DoseFollowStatus.Off, { cupOfferG: 18.3 }))).toMatchObject({
			line: 'cup scale reads a steady 18.3 g',
			action: { kind: 'offer', label: 'Use 18.3 g as dose' }
		});
	});

	it('the cup scale gone with the dose scale here: use it as the cup scale', () => {
		expect(view(f(DoseFollowStatus.Captured, { doseG: 18.1 }), true)).toMatchObject({
			badge: 'Weighed',
			line: 'no cup scale: shot stops on time and volume',
			action: { kind: 'use-as-cup', label: 'Use Skale II as cup scale' }
		});
	});
});
