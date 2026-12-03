/**
 * #623: the profile library and the Brew pickers are the core's
 * (`de1_domain::profile_view`, vectors in conformance.vitest.ts). This checks
 * what the web maps: its profile model to the core's rows (last used, a
 * missing roast), the view back to the page, and the phone strip's picker
 * order (a pinned profile you haven't used lately is in the first three, #41).
 */
import { describe, expect, it } from 'vitest';
import { ProfileSort, ProfileStatus } from '#lib/core/crema-core.js';
import { blankProfile, type CremaProfile } from './model';
import { profileLibraryView, profileRow, profileSortKeys, rankForPicker } from './library-view';

const profile = (id: string, patch: Partial<CremaProfile> = {}): CremaProfile => ({
	...blankProfile(),
	id,
	name: id,
	...patch
});

describe('profileRow', () => {
	it('carries last use as Unix ms, and no roast as none', () => {
		const row = profileRow(profile('a', { lastUsed: '2026-12-01T10:00:00.000Z', roast: null }));
		expect(row.lastUsedMs).toBe(Date.parse('2026-12-01T10:00:00.000Z'));
		expect(row.roast).toBeUndefined();
		expect(profileRow(profile('b', { lastUsed: 'just now' })).lastUsedMs).toBeUndefined();
	});
});

describe('profileLibraryView', () => {
	it('opens on Recent, newest first, with the hidden built-ins out of All', () => {
		expect(profileSortKeys().defaultKey).toBe('recent');
		expect(profileSortKeys().defaultDescending).toBe(true);
		const view = profileLibraryView(
			[
				profile('old', { lastUsed: '2026-11-01T00:00:00.000Z' }),
				profile('new', { lastUsed: '2026-12-01T00:00:00.000Z' }),
				profile('never')
			],
			[profile('tucked', { source: 'builtin' })],
			{
				status: ProfileStatus.All,
				facet: undefined,
				text: '',
				sort: ProfileSort.Recent,
				descending: true,
				activeId: undefined
			}
		);
		expect(view.ids).toEqual(['new', 'old', 'never']);
		expect(view.statusChips.map((c) => c.id)).toEqual(['all', 'pinned', 'hidden']);
	});
});

describe('rankForPicker', () => {
	it('puts a pinned profile in the first three, after the loaded one', () => {
		const byRecency = [
			profile('r1'),
			profile('r2'),
			profile('r3'),
			profile('pinned', { pinned: true }),
			profile('loaded')
		];
		const top = rankForPicker(byRecency, 'loaded').slice(0, 3).map((p) => p.id);
		expect(top).toEqual(['loaded', 'pinned', 'r1']);
	});
});
