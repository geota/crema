import { describe, expect, it } from 'vitest';
import { fill, times } from './copy';

describe('flow calibration copy (#674)', () => {
	it("fills the core's name and date placeholders", () => {
		const names: Record<string, string> = { a: 'D-Flow / Q', b: 'Filter 3' };
		expect(fill('{name:a} fixed at ×2.00', (id) => names[id] ?? id)).toBe('D-Flow / Q fixed at ×2.00');
		expect(fill('{name:a}  ×1.00 → ×1.12\n{name:b}  ×1.00 → ×0.96', (id) => names[id] ?? id)).toBe(
			'D-Flow / Q  ×1.00 → ×1.12\nFilter 3  ×1.00 → ×0.96'
		);
		const ms = new Date(2026, 10, 21, 12).getTime();
		expect(fill(`Auto · ↑ 6 % on {date:${ms}}`, (id) => id)).toBe('Auto · ↑ 6 % on 21 Nov');
		expect(fill('no placeholders', (id) => id)).toBe('no placeholders');
	});

	it('writes a multiplier to two places, rounded half up', () => {
		expect(times(1120)).toBe('×1.12');
		expect(times(1005)).toBe('×1.01');
		expect(times(null)).toBe('× —');
		expect(times(0)).toBe('× —');
	});
});
