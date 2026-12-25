/**
 * A bag's weight changes one way (DECISIONS X70, bag debits design section 2):
 * every library save goes through the store's `saveLibrary`, where a bag
 * already here keeps its weight unless the save sets it.
 */

import 'fake-indexeddb/auto';
import { beforeEach, describe, expect, it } from 'vitest';
import { blankBean, blankRoaster, getBeanStore, type Bean } from './index';

const library = getBeanStore();
const KEY = 'crema.beans.v1';

/** `id`'s weight, in memory and as stored: they must agree. */
function weight(id = 'bean:a'): [number, number] {
	const bean = library.getBean(id)!;
	const stored = (JSON.parse(localStorage.getItem(KEY)!).beans as Bean[]).find((b) => b.id === id)!;
	expect([stored.remaining, stored.bagSize]).toEqual([bean.remaining, bean.bagSize]);
	return [bean.remaining, bean.bagSize];
}

function bag(id = 'bean:a', patch: Partial<Bean> = {}): Bean {
	return { ...blankBean(id), name: 'Example bag', bagSize: 250, remaining: 200, ...patch };
}

beforeEach(() => {
	localStorage.clear();
	library.clearAll();
	library.upsertBean(bag());
});

describe('an ordinary save of an old copy keeps the weight', () => {
	const stale = (): Bean => bag('bean:a', { name: 'Renamed', remaining: 7, bagSize: 9 });
	const saves: Record<string, () => unknown> = {
		upsertBean: () => library.upsertBean(stale()),
		updateBean: () => library.updateBean('bean:a', stale()),
		saveEditedBean: () => library.saveEditedBean(stale(), false),
		'replaceBean (a sync)': () => library.replaceBean(stale()),
		'storeBagFromCore (a grind and its Undo)': () => library.storeBagFromCore(stale())
	};
	for (const [name, save] of Object.entries(saves)) {
		it(name, () => {
			library.debitBean('bean:a', 18);
			save();
			expect(library.getBean('bean:a')?.name).toBe('Renamed');
			expect(weight()).toEqual([182, 250]);
		});
	}

	it('and so do the saves that leave the bags alone', () => {
		library.upsertRoaster({ ...blankRoaster('Example Roaster'), id: 'roaster:x' });
		library.toggleFavourite('bean:a');
		library.toggleArchived('bean:a');
		library.updateBean('bean:a', { roasterId: 'roaster:x' });
		library.deleteRoaster('roaster:x', { localOnly: false });
		expect(weight()).toEqual([200, 250]);
	});
});

describe('what sets a weight', () => {
	it('a debit, a move and a dose edit', () => {
		library.upsertBean(bag('bean:b', { remaining: 100 }));
		library.debitBean('bean:a', 18);
		expect(weight()).toEqual([182, 250]);
		library.settleShotEdit({
			fromBagId: 'bean:a', toBagId: 'bean:b', bagDebit: 18, oldDoseG: 18, newDoseG: 18, replay: false, mirrorCopy: false
		});
		expect([weight(), weight('bean:b')]).toEqual([[200, 250], [82, 250]]);
		library.resettleBean('bean:b', 18, 18, 20);
		expect(weight('bean:b')).toEqual([80, 250]);
	});

	it('an editor whose Remaining or size changed', () => {
		library.saveEditedBean(bag('bean:a', { remaining: 340, bagSize: 340 }), true);
		expect(weight()).toEqual([340, 340]);
	});

	it('an import that replaces the bag, and a restore', () => {
		library.bulkAdd([bag('bean:a', { remaining: 50 })], []);
		expect(weight()).toEqual([50, 250]);
		expect(library.restoreLibrary([bag('bean:a', { remaining: 120, bagSize: 300 })], [], false)).toBe(true);
		expect(weight()).toEqual([120, 300]);
	});

	it('entering the library: a new bag, and a deleted one that comes back', () => {
		library.replaceBean(bag('bean:b', { remaining: 33 }));
		expect(weight('bean:b')).toEqual([33, 250]);
		library.updateBean('bean:b', { visualizerId: 'example-remote' });
		library.deleteBean('bean:b');
		expect(library.allBeans.find((b) => b.id === 'bean:b')).toMatchObject({ remaining: 0 });
		library.upsertBean(bag('bean:b', { remaining: 44 }));
		expect(weight('bean:b')).toEqual([44, 250]);
	});
});
