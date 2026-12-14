import { beforeAll, describe, expect, it } from 'vitest';
import { ButtonKind } from '#lib/core/crema-core.js';
import { initTestWasm } from '#lib/testing/test-init.js';
import {
	doseButtonsSub,
	shortScaleId
} from './dose-scale';

beforeAll(async () => {
	await initTestWasm();
});

describe('short ids and labels', () => {
	it('the serial wins, else the last four of the device id', () => {
		expect(shortScaleId('BK12345678', 'abc/def+gh4f21==')).toBe('…5678');
		expect(shortScaleId(null, 'abc/def+gh4f21==')).toBe('…4F21');
		expect(shortScaleId(null, null)).toBeNull();
	});

});

describe('the Buttons row', () => {
	it('names the button as the scale does', () => {
		expect(doseButtonsSub(ButtonKind.CircleSquare)).toBe(
			"Circle tares this scale. Start / stop shot isn't offered here."
		);
		expect(doseButtonsSub(ButtonKind.OSquare)).toBe(
			"O button tares this scale. Start / stop shot isn't offered here."
		);
	});

});
