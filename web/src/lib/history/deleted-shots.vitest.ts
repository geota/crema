/**
 * #723: the deleted-shots ledger is the core's rule (`record_deleted_shots`,
 * vectors in conformance.vitest.ts) kept in `crema.*` keys, so Erase all
 * data (which wipes every `crema.*` key) clears it. #729: one key per entry,
 * so two tabs deleting at once can't lose either delete.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
	DELETED_SHOTS_KEY,
	DELETED_SHOT_PREFIX,
	deletedShots,
	deletedShotsLine,
	readDeletedShots,
	recordDeletedShots,
	resetDeletedShotsForTest,
	restoreDeletedShots
} from './deleted-shots';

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
 * key `key` picks, past the first `skip` such reads, after that read returns:
 * the other tab lands between this tab's read and its write.
 */
function interleave(other: () => void, key: (k: string) => boolean, skip = 0): void {
	const real = localStorage.getItem.bind(localStorage);
	let seen = 0;
	vi.spyOn(localStorage, 'getItem').mockImplementation((k: string) => {
		const v = real(k);
		if (key(k) && seen++ === skip) other();
		return v;
	});
}

beforeEach(() => {
	localStorage.clear();
	resetDeletedShotsForTest();
});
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

	it('an entry with an id keeps its exact time and its own key: two shots in one second are two (#1013)', () => {
		recordDeletedShots([{ completedAt: 1_700_000_000_100, beanName: 'Kenya', shotId: 'shot-a' }], 1);
		recordDeletedShots([{ completedAt: 1_700_000_000_900, beanName: ' kenya ', shotId: 'shot-b' }], 2);
		recordDeletedShots([{ completedAt: 1_700_000_000_500, beanName: 'Kenya' }], 3);
		expect(deletedShots()).toEqual([
			{ completedAt: 1_700_000_000_000, beanName: 'kenya', deletedAt: 3 },
			{ completedAt: 1_700_000_000_900, beanName: 'kenya', deletedAt: 2, shotId: 'shot-b' },
			{ completedAt: 1_700_000_000_100, beanName: 'kenya', deletedAt: 1, shotId: 'shot-a' }
		]);
		expect(entryKeys()).toEqual([
			`${DELETED_SHOT_PREFIX}1700000000000|kenya`,
			`${DELETED_SHOT_PREFIX}id:shot-a`,
			`${DELETED_SHOT_PREFIX}id:shot-b`
		]);
	});

	it.each([
		['an entry that does not read', () => localStorage.setItem(`${DELETED_SHOT_PREFIX}1|x`, 'not json')],
		['a legacy list of the wrong shape', () => localStorage.setItem(DELETED_SHOTS_KEY, '{"not":"a list"}')],
		['a legacy list that is not JSON', () => localStorage.setItem(DELETED_SHOTS_KEY, '[{')]
	])('%s is reported unavailable, after a later delete and a reload too, until Erase all data (#1013, #1034 W8)', (_, damage) => {
		recordDeletedShots([{ completedAt: 1_700_000_000_100, shotId: 'shot-a' }], 1);
		expect(readDeletedShots().unavailable).toBe(false);
		damage();
		expect(readDeletedShots().unavailable).toBe(true);
		// The next delete sets aside a bad legacy list and leaves an entry that
		// didn't read where it is; the loss stays known.
		recordDeletedShots([{ completedAt: 1_700_000_000_900, shotId: 'shot-b' }], 2);
		expect(readDeletedShots()).toMatchObject({ unavailable: true });
		// A reload: what this load saw isn't in memory any more, and the
		// ledger still says it may be missing deletes, so Merge stays refused.
		resetDeletedShotsForTest();
		expect(readDeletedShots().unavailable).toBe(true);
		expect(deletedShots().map((e) => e.shotId)).toEqual(['shot-b', 'shot-a']);
		// Erase all data wipes every crema.* key, and the ledger reads whole again.
		localStorage.clear();
		resetDeletedShotsForTest();
		expect(readDeletedShots().unavailable).toBe(false);
	});

	it('storage that throws on read is reported unavailable (#1013)', () => {
		recordDeletedShots([{ completedAt: 1_700_000_000_100, shotId: 'shot-a' }], 1);
		vi.spyOn(localStorage, 'key').mockImplementation(() => {
			throw new DOMException('denied', 'SecurityError');
		});
		expect(readDeletedShots().unavailable).toBe(true);
	});

	it('two_tabs_delete_at_once: each tab deletes a different shot and both entries survive (#729)', () => {
		const otherTab = () => recordDeletedShots([{ completedAt: 1_700_000_200_000, beanName: 'Placeholder B' }], 11);
		// Between this tab's read of its entry's key and its write.
		interleave(otherTab, (k) => k === `${DELETED_SHOT_PREFIX}1700000100000|placeholder a`);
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
		// At the move's read of the list (the first read is the delete's own
		// read of the ledger, for the core's clock floor).
		interleave(oldTab, (k) => k === DELETED_SHOTS_KEY, 1);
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

	it('a clock that jumped back still files a new delete as the newest (#729)', () => {
		recordDeletedShots([{ completedAt: 1_700_000_000_000, beanName: 'Placeholder A' }], 500);
		recordDeletedShots([{ completedAt: 1_700_000_100_000, beanName: 'Placeholder B' }], 100);
		expect(deletedShots()).toEqual([
			{ completedAt: 1_700_000_100_000, beanName: 'placeholder b', deletedAt: 500 },
			{ completedAt: 1_700_000_000_000, beanName: 'placeholder a', deletedAt: 500 }
		]);
	});

	it('a restore adds a backup’s entries, keyed again, the newer delete kept (#944)', () => {
		recordDeletedShots([{ completedAt: 1_700_000_000_000, beanName: 'Placeholder A' }], 30);
		expect(
			restoreDeletedShots(
				[
					{ completedAt: 1_700_000_000_000, beanName: 'placeholder a', deletedAt: 20 },
					{ completedAt: 1_700_000_456_789, beanName: '  Placeholder C ', deletedAt: 10 }
				],
				40
			)
		).toBe(true);
		expect(deletedShots()).toEqual([
			{ completedAt: 1_700_000_000_000, beanName: 'placeholder a', deletedAt: 30 },
			{ completedAt: 1_700_000_456_000, beanName: 'placeholder c', deletedAt: 10 }
		]);
		expect(entryKeys()).toHaveLength(2);
	});

	it('a restore whose writes fail says so (#944)', () => {
		vi.spyOn(localStorage, 'setItem').mockImplementation(() => {
			throw new DOMException('full', 'QuotaExceededError');
		});
		expect(restoreDeletedShots([{ completedAt: 1_700_000_000_000, beanName: 'placeholder a', deletedAt: 1 }], 2)).toBe(false);
	});

	it('reads a backup line only when every entry is one', () => {
		const e = { completedAt: 1, beanName: 'x', deletedAt: 2 };
		expect(deletedShotsLine({ entries: [e] })).toEqual([e]);
		expect(deletedShotsLine({ entries: [e, { completedAt: 'soon' }] })).toBeNull();
		expect(deletedShotsLine(null)).toBeNull();
	});
});
