/**
 * The History page's side of shot detail's unsaved edits (X43): the shot
 * stays in the detail while its edits wait (a filter that drops it can't take
 * them away), and every pick that would replace the detail (a row, compare,
 * a just-logged brew) asks "Discard unsaved changes?" first.
 */
import { describe, expect, it, vi } from 'vitest';
import { selectedShot } from './selection';
import { DetailHold } from './detail-hold.svelte';

const rows = [{ id: 'shot:a' }, { id: 'shot:b' }, { id: 'shot:c' }];
const lookup = (id: string) => rows.find((r) => r.id === id);

/** The page's rule: the held shot, else the ordinary selection. */
function shown(hold: DetailHold, filtered: readonly { id: string }[], selectedId: string | null) {
	return hold.held(lookup) ?? selectedShot(filtered, selectedId);
}

describe('a detail with unsaved edits keeps its shot', () => {
	it('a filter change that drops the shot leaves the detail on it', () => {
		const hold = new DetailHold(vi.fn(async () => true));
		hold.report(true, 'shot:b');
		// The filter now lists only shot:c.
		expect(shown(hold, [rows[2]], 'shot:b')?.id).toBe('shot:b');
		hold.report(false, 'shot:b');
		expect(shown(hold, [rows[2]], 'shot:b')?.id).toBe('shot:c');
	});

	it('a shot gone from the store (deleted elsewhere) is not held', () => {
		const hold = new DetailHold(vi.fn(async () => true));
		hold.report(true, 'shot:gone');
		expect(shown(hold, rows, 'shot:a')?.id).toBe('shot:a');
	});

	it('a closing detail for another shot does not release the held one', () => {
		const hold = new DetailHold(vi.fn(async () => true));
		hold.report(true, 'shot:b');
		hold.report(false, 'shot:a');
		expect(hold.heldId).toBe('shot:b');
		expect(hold.unsaved).toBe(true);
	});
});

describe('a pick that replaces the detail asks first (row, compare, Log brew)', () => {
	it('kept edits: the pick does not happen and the shot stays held', async () => {
		const confirm = vi.fn(async () => false);
		const hold = new DetailHold(confirm);
		hold.report(true, 'shot:b');
		const go = vi.fn();
		expect(await hold.afterDiscard(go)).toBe(false);
		expect(confirm).toHaveBeenCalledOnce();
		expect(go).not.toHaveBeenCalled();
		expect(hold.heldId).toBe('shot:b');
	});

	it('discarded: the hold goes before the pick runs', async () => {
		const hold = new DetailHold(vi.fn(async () => true));
		hold.report(true, 'shot:b');
		let heldDuringGo: string | null = 'unset';
		expect(await hold.afterDiscard(() => (heldDuringGo = hold.heldId))).toBe(true);
		expect(heldDuringGo).toBeNull();
		expect(hold.unsaved).toBe(false);
	});

	it('nothing unsaved: no question, the pick runs', async () => {
		const confirm = vi.fn(async () => true);
		const hold = new DetailHold(confirm);
		const go = vi.fn();
		await hold.afterDiscard(go);
		expect(confirm).not.toHaveBeenCalled();
		expect(go).toHaveBeenCalledOnce();
	});
});
