import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { initTestWasm } from '#lib/testing/test-init.js';

import {
	LEGACY_BARISTA_PENDING_KEY,
	PENDING_EDITS_KEY,
	clearPendingEdits,
	markShotEdit,
	markShotEdits,
	pendingEdit,
	pendingEdits,
	resetPendingEditsForTest,
	settlePendingEdit
} from './pending-edits.ts';

beforeAll(async () => {
	await initTestWasm();
});

describe('pending edits', () => {
	beforeEach(() => {
		localStorage.clear();
		resetPendingEditsForTest();
	});
	afterEach(() => vi.restoreAllMocks());

	it('a mark cleared in another tab is cleared here too (C3 #8)', () => {
		markShotEdit('x', 'barista');
		expect(pendingEdit('x')).toEqual({ barista: true });
		// Another tab's PATCH lands.
		localStorage.setItem(PENDING_EDITS_KEY, '{}');
		expect(pendingEdit('x')).toBeUndefined();
	});

	it('the set reads storage once and holds every pending shot (C3 #10)', () => {
		markShotEdit('a', 'annotations');
		markShotEdit('b', 'barista');
		const reads = vi.spyOn(localStorage, 'getItem');
		const all = pendingEdits();
		// The current set and the old one it migrates from.
		expect(reads).toHaveBeenCalledTimes(2);
		expect([...all.keys()].sort()).toEqual(['a', 'b']);
	});

	it('the latest edit of a tag wins and stays marked, so a removal on its way is undone', () => {
		markShotEdit('x', { tags: { before: ['a', 'b'], after: ['a'] } });
		expect(pendingEdit('x')?.tags).toEqual({ add: [], remove: ['b'] });
		markShotEdit('x', { tags: { before: ['a'], after: ['a', 'B', 'c'] } });
		expect(pendingEdit('x')?.tags).toEqual({ add: ['B', 'c'], remove: [] });
	});

	it('one shot detail Save marks everything it changed in one write (X43)', () => {
		markShotEdit('x', { tags: { before: ['a'], after: ['a', 'b'] } });
		const writes = vi.spyOn(localStorage, 'setItem');
		markShotEdits('x', { annotations: true, barista: true, tags: { before: ['a', 'b'], after: ['b'] } });
		expect(writes.mock.calls.filter(([k]) => k === PENDING_EDITS_KEY)).toHaveLength(1);
		// The net tag change, merged with the mark already waiting.
		expect(pendingEdit('x')).toEqual({ annotations: true, barista: true, tags: { add: ['b'], remove: ['a'] } });
	});

	it('a Save that marks nothing writes nothing', () => {
		const writes = vi.spyOn(localStorage, 'setItem');
		markShotEdits('x', { annotations: false, barista: false, tags: null });
		expect(writes).not.toHaveBeenCalled();
		expect(pendingEdit('x')).toBeUndefined();
	});

	it('a shot that owes nothing drops out', () => {
		markShotEdit('y', 'annotations');
		settlePendingEdit('y', { annotations: undefined });
		expect(pendingEdits().size).toBe(0);
	});

	it('a new edit makes the shot due at once', () => {
		settlePendingEdit('x', { annotations: true, attempts: 2, nextAttemptAt: Date.now() + 60_000 });
		markShotEdit('x', 'barista');
		expect(pendingEdit('x')).toEqual({ annotations: true, barista: true });
	});

	it('the old baristaPending list migrates in on the first read', () => {
		localStorage.setItem(LEGACY_BARISTA_PENDING_KEY, JSON.stringify(['x', 'y']));
		markShotEdit('y', 'annotations');
		expect(Object.fromEntries(pendingEdits())).toEqual({
			x: { barista: true },
			y: { barista: true, annotations: true }
		});
		expect(localStorage.getItem(LEGACY_BARISTA_PENDING_KEY)).toBe('[]');
	});

	it('an account change clears both sets', () => {
		markShotEdit('x', 'annotations');
		localStorage.setItem(LEGACY_BARISTA_PENDING_KEY, JSON.stringify(['y']));
		clearPendingEdits();
		expect(pendingEdits().size).toBe(0);
	});

	it('keeps a mark storage refused in memory for this tab', () => {
		vi.spyOn(localStorage, 'setItem').mockImplementation(() => {
			throw new DOMException('full', 'QuotaExceededError');
		});
		markShotEdit('y', 'barista');
		expect(pendingEdit('y')).toEqual({ barista: true });
		expect(localStorage.getItem(PENDING_EDITS_KEY), 'nothing was persisted').toBeNull();
		settlePendingEdit('y', undefined);
		expect(pendingEdit('y')).toBeUndefined();
	});
});
