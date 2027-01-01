import { expect, it } from 'vitest';
import { fitText } from './fit-text.js';

it('shortens a label to its room, and drops it when nothing fits', () => {
	const width = (t: string) => t.length;
	expect(fitText('Preinfusion', 11, width)).toBe('Preinfusion');
	expect(fitText('Preinfusion', 6, width)).toBe('Prein\u2026');
	expect(fitText('Rise and hold', 6, width)).toBe('Rise\u2026');
	expect(fitText('Preinfusion', 2, width)).toBe('');
});
