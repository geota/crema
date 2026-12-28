/** Every row of the water display's table (`water-pour-display.md` §2 and §3). */
import { expect, it } from 'vitest';
import { WaterPourSource, WaterPourStatus, type WaterPourView } from '#lib/core/crema-core.js';
import { pourWords } from './water-pour.js';

const { Scale, Estimate } = WaterPourSource;
const line = (view: WaterPourView, s = 12.7, unit: 'g' | 'oz' = 'g') => {
	const w = pourWords(view, s, unit);
	return [[w.about ? 'about' : '', w.value, w.unit, w.of].filter(Boolean).join(' '), w.side, Math.round(w.pct)];
};

it.each<[string, WaterPourView, (string | number)[]]>([
	['the scale', { targetG: 165, addedG: 62.4, source: Scale }, ['62 of 165 g', '12 s', 38]],
	['an estimate', { targetG: 165, addedG: 62.4, source: Estimate }, ['about 62 of 165 g', '12 s', 38]],
	['by time', { targetS: 30, addedG: 62, source: Estimate }, ['12 / 30 s', 'about 62 g', 42]],
	['by time, nothing measured', { targetS: 30 }, ['12 / 30 s', '', 42]],
	['nothing known yet, or seen midway', { targetG: 165 }, ['165 g', '12 s', 0]],
	['past the target it stays as it is', { targetG: 100, addedG: 104, source: Scale }, ['104 of 100 g', '12 s', 100]],
	['a cup lifted mid-pour', { targetG: 100, addedG: -3, source: Scale }, ['0 of 100 g', '12 s', 0]],
	['no limit', { addedG: 40, source: Estimate }, ['about 40 g', '12 s', 0]],
	['no limit, nothing measured', {}, ['12 s', '', 0]]
])('%s', (_, view, want) => {
	expect(line(view)).toEqual(want);
	expect(JSON.stringify(pourWords(view, 12.7, 'g'))).not.toContain('/ 0 s');
});

it('has the line of what stops it, and the chips', () => {
	const est = pourWords({ targetG: 109, addedG: 62, source: Estimate, status: WaterPourStatus.EstimatedStop }, 12, 'g');
	expect(est.status).toBe('Using estimated water. The scale’s weight can’t be used.');
	expect([est.chip, est.phoneChip]).toEqual(['about 62 of 109 g', 'about 62 / 109 g']);
	expect(pourWords({ targetG: 109, status: WaterPourStatus.CheckCup }, 12, 'g').status).toBe('Check the cup. Stop by hand if needed.');
	expect(pourWords({ targetG: 108, addedG: 62, source: Scale }, 12, 'g')).toMatchObject({ status: null, phoneChip: '62 / 108 g' });
});

it('follows the weight unit', () => {
	expect(line({ targetG: 165, addedG: 62.4, source: Scale }, 12, 'oz')[0]).toBe('2.20 of 5.82 oz');
});
