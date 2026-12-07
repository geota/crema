/**
 * #723: the deleted-shots ledger is the core's rule (`record_deleted_shots`,
 * vectors in conformance.vitest.ts) kept in `crema.*` keys, so Erase all
 * data (which wipes every `crema.*` key) clears it. #729: one key per entry,
 * so two tabs deleting at once can't lose either delete.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { DELETED_SHOTS_KEY, DELETED_SHOT_PREFIX, deletedShots, recordDeletedShots } from './deleted-shots';

const entryKeys = (): string[] => {
	const out: string[] = [];
	for (let i = 0; i < localStorage.length; i++) {
		const k = localStorage.key(i);
		if (k?.startsWith(DELETED_SHOT_PREFIX)) out.push(k);
	}
	return out.sort();
};

/**
 * Run `other` (another tab's write) the first time this tab reads a ledger
 * key, after that read returns: the other tab lands between this tab's read
 * and its write.
 */
function interleave(other: () => void, key: (k: string) => boolean): void {
	const real = localStorage.getItem.bind(localStorage);
	let done = false;
	vi.spyOn(localStorage, 'getItem').mockImplementation((k: string) => {
		const v = real(k);
		if (!done && key(k)) {
			done = true;
			other();
		}
		return v;
	});
}

beforeEach(() => localStorage.clear());
afterEach(() => vi.restoreAllMocks());

describe('the deleted-shots ledger', () => {
	it('keeps one entry per shot, newest delete first', () => {
		recordDeletedShots([{ completedAt: 1_700_000_000_500, beanName: 'Kenya' }], 1);
		recordDeletedShots([{ completedAt: 1_700_000_100_000, beanName: undefined }], 2);
		recordDeletedShots([{ completedAt: 1_700_000_000_900, beanName: ' kenya ' }], 3);
		expect(deletedShots()).toEqual([
			{ completedAt: 1_700_000_000_000, beanName: 'kenya', deletedAt: 3 },
			{ completedAt: 1_700_000_100_000, beanName: '', deletedAt: 2 }
		]);
		expect(entryKeys()).toHaveLength(2);
	});

	it('an older delete of the same shot leaves the newer time', () => {
		recordDeletedShots([{ completedAt: 1_700_000_000_000, beanName: 'Kenya' }], 5);
		recordDeletedShots([{ completedAt: 1_700_000_000_000, beanName: 'kenya' }], 4);
		expect(deletedShots()).toEqual([{ completedAt: 1_700_000_000_000, beanName: 'kenya', deletedAt: 5 }]);
	});

	it('lives under crema.* keys, which Erase all data wipes', () => {
		expect(DELETED_SHOTS_KEY.startsWith('crema.')).toBe(true);
		expect(DELETED_SHOT_PREFIX.startsWith('crema.')).toBe(true);
	});

	it('an unreadable ledger reads as empty', () => {
		localStorage.setItem(DELETED_SHOTS_KEY, '{"not":"a list"}');
		localStorage.setItem(`${DELETED_SHOT_PREFIX}1|x`, 'not json');
		expect(deletedShots()).toEqual([]);
	});

	it('two_tabs_delete_at_once: each tab deletes a different shot and both entries survive (#729)', () => {
		const otherTab = () => recordDeletedShots([{ completedAt: 1_700_000_200_000, beanName: 'Placeholder B' }], 11);
		interleave(otherTab, (k) => k === DELETED_SHOTS_KEY || k.startsWith(DELETED_SHOT_PREFIX));
		recordDeletedShots([{ completedAt: 1_700_000_100_000, beanName: 'Placeholder A' }], 10);
		expect(deletedShots()).toEqual([
			{ completedAt: 1_700_000_200_000, beanName: 'placeholder b', deletedAt: 11 },
			{ completedAt: 1_700_000_100_000, beanName: 'placeholder a', deletedAt: 10 }
		]);
	});

	it('legacy_list_moves_into_entries: the earlier single list is read, then moved at the next delete', () => {
		localStorage.setItem(
			DELETED_SHOTS_KEY,
			JSON.stringify([{ completedAt: 1_700_000_000_000, beanName: 'placeholder a', deletedAt: 1 }])
		);
		expect(deletedShots()).toEqual([{ completedAt: 1_700_000_000_000, beanName: 'placeholder a', deletedAt: 1 }]);
		recordDeletedShots([{ completedAt: 1_700_000_100_000, beanName: 'Placeholder B' }], 2);
		expect(localStorage.getItem(DELETED_SHOTS_KEY)).toBeNull();
		expect(entryKeys()).toHaveLength(2);
		expect(deletedShots().map((e) => e.beanName)).toEqual(['placeholder b', 'placeholder a']);
	});

	it('legacy_write_mid_move_kept: an old-version tab writing the list mid-move keeps its delete (#729)', () => {
		const first = [{ completedAt: 1_700_000_000_000, beanName: 'placeholder a', deletedAt: 1 }];
		localStorage.setItem(DELETED_SHOTS_KEY, JSON.stringify(first));
		// The old version's write: its read-modify-write of the whole list.
		const oldTab = () =>
			localStorage.setItem(
				DELETED_SHOTS_KEY,
				JSON.stringify([{ completedAt: 1_700_000_300_000, beanName: 'placeholder c', deletedAt: 3 }, ...first])
			);
		interleave(oldTab, (k) => k === DELETED_SHOTS_KEY);
		recordDeletedShots([{ completedAt: 1_700_000_100_000, beanName: 'Placeholder B' }], 2);
		// The list changed under the move, so it stays, and nothing is lost.
		expect(localStorage.getItem(DELETED_SHOTS_KEY)).not.toBeNull();
		expect(deletedShots().map((e) => e.beanName)).toEqual(['placeholder c', 'placeholder b', 'placeholder a']);
		// The next delete moves the rest.
		vi.restoreAllMocks();
		recordDeletedShots([{ completedAt: 1_700_000_400_000, beanName: 'Placeholder D' }], 4);
		expect(localStorage.getItem(DELETED_SHOTS_KEY)).toBeNull();
		expect(entryKeys()).toHaveLength(4);
		expect(deletedShots().map((e) => e.beanName)).toEqual([
			'placeholder d',
			'placeholder c',
			'placeholder b',
			'placeholder a'
		]);
	});

	it('legacy_list_kept_on_full_disk: a move whose writes fail keeps the list', () => {
		const list = [{ completedAt: 1_700_000_000_000, beanName: 'placeholder a', deletedAt: 1 }];
		localStorage.setItem(DELETED_SHOTS_KEY, JSON.stringify(list));
		vi.spyOn(localStorage, 'setItem').mockImplementation(() => {
			throw new DOMException('full', 'QuotaExceededError');
		});
		recordDeletedShots([{ completedAt: 1_700_000_100_000, beanName: 'Placeholder B' }], 2);
		vi.restoreAllMocks();
		expect(JSON.parse(localStorage.getItem(DELETED_SHOTS_KEY) ?? 'null')).toEqual(list);
		expect(deletedShots()).toEqual(list);
	});

	it('cap_prunes_oldest_entries: past the cap the oldest deletes lose their keys', () => {
		// 5000 is the core's DELETED_SHOTS_CAP.
		const full = Array.from({ length: 5000 }, (_, i) => ({
			completedAt: i * 1000,
			beanName: '',
			deletedAt: i + 1
		}));
		localStorage.setItem(DELETED_SHOTS_KEY, JSON.stringify(full));
		recordDeletedShots([{ completedAt: 99_999_000, beanName: 'Placeholder New' }], 1_000_000);
		const keys = entryKeys();
		expect(keys).toHaveLength(5000);
		expect(keys).not.toContain(`${DELETED_SHOT_PREFIX}0|`);
		expect(keys).toContain(`${DELETED_SHOT_PREFIX}99999000|placeholder new`);
		expect(deletedShots()).toHaveLength(5000);
	});
});
