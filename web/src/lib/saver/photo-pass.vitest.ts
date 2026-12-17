/** The slideshow's order (Android's `PhotoPass`). */
import { describe, expect, it } from 'vitest';
import { PhotoPass } from './photo-pass.js';

describe('PhotoPass', () => {
	it('shows each photo once a pass, new ones first, and skips removed ones', () => {
		const pass = new PhotoPass(() => 0);
		const first = [pass.next(['c', 'b', 'a']), pass.next(['c', 'b', 'a']), pass.next(['c', 'b', 'a'])];
		expect(first).toEqual(['c', 'b', 'a']);
		// "d" was added: it leads the next pass.
		expect(pass.next(['d', 'c', 'b', 'a'])).toBe('d');
		const rest = [pass.next(['d', 'c', 'b', 'a']), pass.next(['d', 'c', 'b', 'a']), pass.next(['d', 'c', 'b', 'a'])];
		expect(new Set(rest)).toEqual(new Set(['a', 'b', 'c']));
		expect(pass.next([])).toBeNull();
	});

	it('never repeats across a pass boundary when there is a choice', () => {
		const pass = new PhotoPass(() => 0.99);
		const keys = ['b', 'a'];
		let last = pass.next(keys);
		for (let i = 0; i < 20; i++) {
			const next = pass.next(keys);
			expect(next).not.toBe(last);
			last = next;
		}
	});
});
