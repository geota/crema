import { describe, expect, it } from 'vitest';
import { nextFreeName } from './zip-names';

describe('nextFreeName (#885)', () => {
	it('numbers a clash instead of replacing the first entry', () => {
		const taken = new Set<string>();
		expect(nextFreeName('2026-12-06T08-00-00.jsonl', taken)).toBe('2026-12-06T08-00-00.jsonl');
		expect(nextFreeName('2026-12-06T08-00-00.jsonl', taken)).toBe('2026-12-06T08-00-00-2.jsonl');
		expect(nextFreeName('2026-12-06T08-00-00.jsonl', taken)).toBe('2026-12-06T08-00-00-3.jsonl');
		expect(nextFreeName('other.jsonl', taken)).toBe('other.jsonl');
	});
});
