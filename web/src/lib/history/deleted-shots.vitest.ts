/**
 * #723: the deleted-shots ledger is the core's rule (`record_deleted_shots`,
 * vectors in conformance.vitest.ts) kept in a `crema.*` key, so Erase all
 * data (which wipes every `crema.*` key) clears it.
 */
import { beforeEach, describe, expect, it } from 'vitest';
import { DELETED_SHOTS_KEY, deletedShots, recordDeletedShots } from './deleted-shots';

beforeEach(() => localStorage.removeItem(DELETED_SHOTS_KEY));

describe('the deleted-shots ledger', () => {
	it('keeps one entry per shot, newest delete first', () => {
		recordDeletedShots([{ completedAt: 1_700_000_000_500, beanName: 'Kenya' }], 1);
		recordDeletedShots([{ completedAt: 1_700_000_100_000, beanName: undefined }], 2);
		recordDeletedShots([{ completedAt: 1_700_000_000_900, beanName: ' kenya ' }], 3);
		expect(deletedShots()).toEqual([
			{ completedAt: 1_700_000_000_000, beanName: 'kenya', deletedAt: 3 },
			{ completedAt: 1_700_000_100_000, beanName: '', deletedAt: 2 }
		]);
	});

	it('lives under a crema.* key, which Erase all data wipes', () => {
		expect(DELETED_SHOTS_KEY.startsWith('crema.')).toBe(true);
	});

	it('an unreadable ledger reads as empty', () => {
		localStorage.setItem(DELETED_SHOTS_KEY, '{"not":"a list"}');
		expect(deletedShots()).toEqual([]);
	});
});
