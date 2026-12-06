import { beforeAll, describe, expect, it } from 'vitest';
import { ButtonKind, DoseFollowStatus, type DoseFollowView } from '#lib/core/crema-core.js';
import { initTestWasm } from '#lib/testing/test-init.js';
import {
	doseButtonsSub,
	doseStatusLine,
	roleMoved,
	scaleLabel,
	shortScaleId
} from './dose-scale';

beforeAll(async () => {
	await initTestWasm();
});

const view = (status: DoseFollowStatus, extra: Partial<DoseFollowView> = {}): DoseFollowView => ({
	status,
	...extra
});

describe('short ids and labels', () => {
	it('the serial wins, else the last four of the device id', () => {
		expect(shortScaleId('BK12345678', 'abc/def+gh4f21==')).toBe('…5678');
		expect(shortScaleId(null, 'abc/def+gh4f21==')).toBe('…4F21');
		expect(shortScaleId(null, null)).toBeNull();
	});

	it('name plus short id; "Scale" with no name', () => {
		expect(scaleLabel('Skale II', null, 'xx4f21')).toBe('Skale II · …4F21');
		expect(scaleLabel(null, null, null)).toBe('Scale');
		expect(scaleLabel('  ', null, 'ab12')).toBe('Scale · …AB12');
	});
});

describe('doseStatusLine (the DoseStates board)', () => {
	const line = (v: DoseFollowView | null) => doseStatusLine(v, 'Skale', 'g');

	it('one line per DoseFollowStatus', () => {
		expect(line(null)).toBe('Waiting for Skale');
		expect(line(view(DoseFollowStatus.Off))).toBe('Not connected');
		expect(line(view(DoseFollowStatus.Waiting))).toBe('Skale · tare, then weigh');
		expect(line(view(DoseFollowStatus.Waiting, { aboveRange: true, liveG: 212.4 }))).toBe(
			'212.4 g on the scale · tare with the cup on'
		);
		expect(line(view(DoseFollowStatus.Weighing, { liveG: 14.2 }))).toBe('weighing… holds when steady');
		expect(line(view(DoseFollowStatus.Captured, { doseG: 18.1 }))).toBe("Steady · Brew's dose is 18.1 g");
		expect(line(view(DoseFollowStatus.Typed, { doseG: 18 }))).toBe('the next steady weigh replaces it');
		expect(line(view(DoseFollowStatus.Held, { doseG: 18.1 }))).toBe('next shot: 18.1 g weighed');
		expect(line(view(DoseFollowStatus.Paused))).toBe('following paused for today');
		expect(line(view(DoseFollowStatus.Stale))).toBe('Skale disconnected');
		expect(line(view(DoseFollowStatus.Used))).toBe('used · weigh again');
	});

	it('Used and Stale name the wall-clock time', () => {
		const at = new Date(2026, 11, 6, 7, 41).getTime();
		expect(line(view(DoseFollowStatus.Used, { usedAtMs: at }))).toBe('used by the 7:41 shot · weigh again');
		expect(line(view(DoseFollowStatus.Stale, { capturedAtMs: at }))).toBe(
			'Skale disconnected · last weigh 7:41'
		);
	});

	it('follows the weight unit', () => {
		expect(doseStatusLine(view(DoseFollowStatus.Captured, { doseG: 18 }), 'Skale', 'oz')).toMatch(
			/^Steady · Brew's dose is 0\.6\d oz$/
		);
	});
});

describe('the Buttons row and the role sheet', () => {
	it('names the button as the scale does', () => {
		expect(doseButtonsSub(ButtonKind.CircleSquare)).toBe(
			"Circle tares this scale. Start / stop shot isn't offered here."
		);
		expect(doseButtonsSub(ButtonKind.OSquare)).toBe(
			"O button tares this scale. Start / stop shot isn't offered here."
		);
	});

	it('a scale moved once its weight changed by a gram', () => {
		expect(roleMoved(0.9, 0)).toBe(false);
		expect(roleMoved(42.6, 0)).toBe(true);
		expect(roleMoved(null, 0)).toBe(false);
	});
});
