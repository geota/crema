import { describe, expect, it } from 'vitest';
import { historyPageScroller } from './page-scroll';

describe('History page scroll memory (PR #1014 review 15)', () => {
	it('follows .hi-page on a wide layout, never the window', () => {
		const page = document.createElement('div');
		expect(historyPageScroller(false, page)).toBe(page);
		expect(historyPageScroller(false, page)).not.toBe(window);
	});

	it('waits for the element to be bound', () => {
		expect(historyPageScroller(false, undefined)).toBeNull();
	});

	it('leaves a phone page to the list memory', () => {
		expect(historyPageScroller(true, document.createElement('div'))).toBeNull();
	});
});
