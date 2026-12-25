/**
 * Shot detail's one save model (X43, amended 2026-12-10): every field edit
 * waits in one draft; one Save makes one row write, one bag settle (from the
 * row's recorded `bagDebit`, never a weight), one set of Visualizer marks, one
 * Visualizer sync and one Decent re-send; a Save with no net change does none.
 */

import { beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { initTestWasm } from '#lib/testing/test-init.js';
import { DoseSource } from '#lib/core/crema-core.js';
import { BeanLibraryStore } from '#lib/bean/store.svelte.js';
import { coerceBean } from '#lib/bean/model.js';
import { HistoryStore } from './store.svelte';
import type { ShotMetadata, StoredShot } from './model';
import {
	applyShotEdits,
	changedFields,
	draftConflicts,
	editDraftTags,
	pruneDraft,
	saveShotDraft,
	saveShotEdits,
	type ShotEditDraft
} from './shot-edits';

beforeAll(async () => {
	await initTestWasm();
});

beforeEach(() => localStorage.clear());

const WEIGHED = { grams: 18.1, atMs: 1_796_000_000_000, scale: 'Lunar' };

function machineShot(metadata: ShotMetadata, extra: Partial<StoredShot> = {}): StoredShot {
	return {
		formatVersion: 3,
		id: 'shot:m',
		completedAt: 1_796_000_100_000,
		profileName: 'Adaptive v2',
		metadata: { yieldOut: 36, ...metadata },
		record: { duration: 30_000, samples: [] },
		...extra
	};
}

/** Bags `bag:a` and `bag:b`, and the shot `shot:m` on them as given. */
function setup(shot: StoredShot, bags: Record<string, [bagSize: number, remaining: number]> = {}) {
	const beans = new BeanLibraryStore();
	for (const [id, [bagSize, remaining]] of Object.entries(bags)) {
		beans.upsertBean({ ...coerceBean({ id, name: `Bag ${id}` })!, bagSize, remaining });
	}
	const history = new HistoryStore();
	history.insertPulled(shot);
	const persist = vi.spyOn(history as unknown as { persist(): void }, 'persist');
	const out = { mark: vi.fn(), visualizer: vi.fn(), decent: vi.fn(), bagEmptied: vi.fn() };
	const save = (draft: ShotEditDraft) => saveShotEdits('shot:m', draft, { history, beans }, out);
	const bag = (id: string): number | undefined => beans.getBean(id)?.remaining;
	const row = () => history.get('shot:m')!;
	return { beans, history, persist, out, save, bag, row };
}

describe('one Save for every field (X43)', () => {
	it('several fields: one row write, one mark, one Visualizer sync, one Decent re-send', () => {
		const t = setup(
			machineShot(
				{ dose: 18, doseSource: DoseSource.Profile, rating: 2, notes: 'flat' },
				{ visualizerId: 'viz:1', tags: ['house'] } as Partial<StoredShot>
			)
		);
		const changed = t.save({
			rating: 4,
			notes: 'sweet, a bit sharp',
			nextPlan: 'go finer',
			barista: '  Pat Example ',
			tags: ['house', 'washed'],
			privacy: 'unlisted',
			grinderSetting: '12',
			dose: 18.5
		});
		expect(changed).not.toBeNull();
		expect(t.persist).toHaveBeenCalledTimes(1);
		expect(t.out.mark).toHaveBeenCalledTimes(1);
		expect(t.out.mark).toHaveBeenCalledWith({
			annotations: true,
			barista: true,
			extraction: false,
			tags: { before: ['house'], after: ['house', 'washed'] }
		});
		expect(t.out.visualizer).toHaveBeenCalledTimes(1);
		expect(t.out.decent).toHaveBeenCalledTimes(1);
		const saved = new HistoryStore().get('shot:m')!;
		expect(saved.metadata).toMatchObject({
			rating: 4,
			notes: 'sweet, a bit sharp',
			nextPlan: 'go finer',
			barista: 'Pat Example',
			grinderSetting: '12',
			dose: 18.5,
			doseSource: DoseSource.Typed
		});
		expect(saved.tags).toEqual(['house', 'washed']);
		expect(saved.privacy).toBe('unlisted');
	});

	it('the marks go before the row is written', () => {
		const t = setup(machineShot({ rating: 1 }, { visualizerId: 'viz:1' } as Partial<StoredShot>));
		t.out.mark.mockImplementation(() => expect(t.persist).not.toHaveBeenCalled());
		t.save({ rating: 5 });
		expect(t.out.mark).toHaveBeenCalledOnce();
		expect(t.persist).toHaveBeenCalledOnce();
	});

	it('edited and put back: nothing written, settled, marked or sent', () => {
		const t = setup(
			machineShot(
				{ dose: 18, doseSource: DoseSource.Scale, doseWeighed: WEIGHED, rating: 3, notes: 'ok' },
				{ bean: { beanId: 'bag:a', name: 'Bag a' }, bagDebit: 18, tags: ['x'] } as Partial<StoredShot>
			),
			{ 'bag:a': [250, 200] }
		);
		const before = t.row();
		expect(t.save({ rating: 3, notes: 'ok', tags: ['x'], dose: 18, privacy: null })).toBeNull();
		expect(t.persist).not.toHaveBeenCalled();
		expect(Object.values(t.out).every((f) => f.mock.calls.length === 0)).toBe(true);
		expect(t.bag('bag:a')).toBe(200);
		expect(t.row()).toBe(before);
		// Still weighed: the source flips only with a real change.
		expect(t.row().metadata.doseSource).toBe(DoseSource.Scale);
	});

	it('only the plan changed: written once, sent nowhere (local-only)', () => {
		const t = setup(machineShot({}, { visualizerId: 'viz:1' } as Partial<StoredShot>));
		t.save({ nextPlan: 'longer bloom' });
		expect(t.persist).toHaveBeenCalledOnce();
		expect(t.out.mark).not.toHaveBeenCalled();
		expect(t.out.visualizer).not.toHaveBeenCalled();
		expect(t.out.decent).not.toHaveBeenCalled();
	});

	it('privacy goes to Visualizer only; the drinker to Decent only', () => {
		const a = setup(machineShot({}, { visualizerId: 'viz:1' } as Partial<StoredShot>));
		a.save({ privacy: 'private' });
		expect([a.out.visualizer.mock.calls.length, a.out.decent.mock.calls.length]).toEqual([1, 0]);
		localStorage.clear();
		const b = setup(machineShot({}, { visualizerId: 'viz:1' } as Partial<StoredShot>));
		b.save({ drinker: 'Sam Sample' });
		expect(b.out.mark).not.toHaveBeenCalled();
		expect([b.out.visualizer.mock.calls.length, b.out.decent.mock.calls.length]).toEqual([0, 1]);
	});

	it('a deleted row saves nothing', () => {
		const t = setup(machineShot({ rating: 1 }));
		t.history.delete('shot:m');
		t.persist.mockClear();
		expect(t.save({ rating: 5 })).toBeNull();
		expect(t.persist).not.toHaveBeenCalled();
	});
});

describe('tags: the net change, marked once (#626/#942)', () => {
	it('stored tags as before, saved tags as after', () => {
		const t = setup(machineShot({}, { visualizerId: 'viz:1', tags: ['a', 'b'] } as Partial<StoredShot>));
		t.save({ tags: ['b', 'c'] });
		expect(t.out.mark).toHaveBeenCalledExactlyOnceWith({
			annotations: false,
			barista: false,
			extraction: false,
			tags: { before: ['a', 'b'], after: ['b', 'c'] }
		});
		expect(t.out.visualizer).toHaveBeenCalledOnce();
		expect(t.out.decent).not.toHaveBeenCalled();
	});

	it('a tag added and removed again is no tag edit at all', () => {
		const t = setup(machineShot({ rating: 1 }, { visualizerId: 'viz:1', tags: ['a'] } as Partial<StoredShot>));
		t.save({ tags: ['a'], rating: 2 });
		expect(t.out.mark).toHaveBeenCalledExactlyOnceWith({ annotations: true, barista: false, extraction: false, tags: null });
	});

	it('a tag a pull added while the edit waited stays; only the net change is marked', () => {
		const t = setup(machineShot({}, { visualizerId: 'viz:1', tags: ['a', 'b'] } as Partial<StoredShot>));
		// Edited from ['a', 'b']: 'a' taken away, 'c' added. Meanwhile the website's 'web' arrived.
		t.history.setTags('shot:m', ['a', 'b', 'web']);
		t.save({ tags: ['b', 'c'], tagsBase: ['a', 'b'] });
		expect(t.row().tags).toEqual(['b', 'web', 'c']);
		expect(t.out.mark).toHaveBeenCalledExactlyOnceWith({
			annotations: false,
			barista: false,
			extraction: false,
			tags: { before: ['a', 'b', 'web'], after: ['b', 'web', 'c'] }
		});
	});
});

describe("a machine shot's dose: the bag settles from what the row took", () => {
	const dosed = (dose: number, bagDebit: number, extra: Partial<StoredShot> = {}) =>
		machineShot({ dose, doseSource: DoseSource.Profile }, {
			bean: { beanId: 'bag:a', name: 'Bag a' },
			bagDebit,
			...extra
		} as Partial<StoredShot>);

	it('a raise debits only the extra', () => {
		const t = setup(dosed(18, 18), { 'bag:a': [250, 200] });
		t.save({ dose: 20 });
		expect(t.bag('bag:a')).toBeCloseTo(198, 4);
		expect(t.row().bagDebit).toBeCloseTo(20, 4);
		expect(t.persist).toHaveBeenCalledOnce();
	});

	it('a drop credits the difference back', () => {
		const t = setup(dosed(18, 18), { 'bag:a': [250, 200] });
		t.save({ dose: 15 });
		expect(t.bag('bag:a')).toBeCloseTo(203, 4);
		expect(t.row().bagDebit).toBeCloseTo(15, 4);
	});

	it('a drop that stays above what the row took moves nothing (the bag ran out under it)', () => {
		const t = setup(dosed(18, 10), { 'bag:a': [250, 0] });
		t.save({ dose: 14 });
		expect(t.bag('bag:a')).toBe(0);
		expect(t.row().bagDebit).toBeCloseTo(10, 4);
		expect(t.row().metadata.dose).toBe(14);
	});

	it('a sizeless bag takes the credit back too', () => {
		const t = setup(dosed(18, 18), { 'bag:a': [0, 50] });
		t.save({ dose: 16 });
		expect(t.bag('bag:a')).toBeCloseTo(52, 4);
	});

	it.each([
		{ mark: 'a replay', extra: { replay: true } },
		{ mark: "a remote's copy of the hub's shot", extra: { mirrorCopy: true } }
	])('$mark took nothing: its dose moves no bag', ({ extra }) => {
		const t = setup(dosed(18, 0, extra), { 'bag:a': [250, 200] });
		t.save({ dose: 20 });
		expect(t.bag('bag:a')).toBe(200);
		expect(t.row().metadata.dose).toBe(20);
		expect(t.row().bagDebit).toBe(0);
	});

	it('emptying the bag offers the bag-empty prompt', () => {
		const t = setup(dosed(18, 18), { 'bag:a': [250, 1] });
		t.save({ dose: 19 });
		expect(t.bag('bag:a')).toBe(0);
		expect(t.out.bagEmptied).toHaveBeenCalledExactlyOnceWith('bag:a');
	});
});

describe('a new bean re-settles both bags (core shot_bag_move)', () => {
	const onA = (bagDebit: number | undefined, extra: Partial<StoredShot> = {}) =>
		machineShot({ dose: 18, doseSource: DoseSource.Profile }, {
			bean: { beanId: 'bag:a', name: 'Bag a' },
			...(bagDebit !== undefined ? { bagDebit } : {}),
			...extra
		} as Partial<StoredShot>);
	const pick = (t: ReturnType<typeof setup>, id: string | null): ShotEditDraft['bean'] => ({
		bean: id ? t.beans.getBean(id)! : null,
		roaster: null
	});

	it('the old bag gets back what the row took; the new bag is debited', () => {
		const t = setup(onA(18), { 'bag:a': [250, 100], 'bag:b': [250, 200] });
		t.save({ bean: pick(t, 'bag:b') });
		expect(t.bag('bag:a')).toBeCloseTo(118, 4);
		expect(t.bag('bag:b')).toBeCloseTo(182, 4);
		expect(t.row().bean?.beanId).toBe('bag:b');
		expect(t.row().bagDebit).toBeCloseTo(18, 4);
		expect(t.persist).toHaveBeenCalledOnce();
	});

	it('a new bean and a new dose: the old bag credited, the new one debited the new dose', () => {
		const t = setup(onA(18), { 'bag:a': [250, 100], 'bag:b': [250, 200] });
		t.save({ bean: pick(t, 'bag:b'), dose: 20 });
		expect(t.bag('bag:a')).toBeCloseTo(118, 4);
		expect(t.bag('bag:b')).toBeCloseTo(180, 4);
		expect(t.row().bagDebit).toBeCloseTo(20, 4);
		expect(t.row().metadata.dose).toBe(20);
		expect(t.persist).toHaveBeenCalledOnce();
	});

	it('an older row with no recorded take: the old bag gets back the dose it was pulled at', () => {
		const t = setup(onA(undefined), { 'bag:a': [250, 100], 'bag:b': [250, 200] });
		t.save({ bean: pick(t, 'bag:b'), dose: 20 });
		expect(t.bag('bag:a')).toBeCloseTo(118, 4);
		expect(t.bag('bag:b')).toBeCloseTo(180, 4);
	});

	it('a new dose lowered on the new bag', () => {
		const t = setup(onA(18), { 'bag:a': [250, 100], 'bag:b': [250, 200] });
		t.save({ bean: pick(t, 'bag:b'), dose: 16 });
		expect(t.bag('bag:a')).toBeCloseTo(118, 4);
		expect(t.bag('bag:b')).toBeCloseTo(184, 4);
		expect(t.row().bagDebit).toBeCloseTo(16, 4);
	});

	it('no bean: the old bag gets its grams back, the row records none', () => {
		const t = setup(onA(18), { 'bag:a': [250, 100] });
		t.save({ bean: pick(t, null) });
		expect(t.bag('bag:a')).toBeCloseTo(118, 4);
		expect(t.row().bean ?? null).toBeNull();
	});

	it.each([
		{ mark: 'a replay', extra: { replay: true } },
		{ mark: "a remote's copy of the hub's shot", extra: { mirrorCopy: true } }
	])('$mark moves no grams, even with a new dose', ({ extra }) => {
		const t = setup(onA(0, extra), { 'bag:a': [250, 100], 'bag:b': [250, 200] });
		t.save({ bean: pick(t, 'bag:b'), dose: 20 });
		expect(t.bag('bag:a')).toBe(100);
		expect(t.bag('bag:b')).toBe(200);
		expect(t.row().bean?.beanId).toBe('bag:b');
	});

	it("the new bag's tags reach a shot with none of its own", () => {
		const t = setup(onA(18, { tags: [] }), { 'bag:a': [250, 100] });
		t.beans.upsertBean({ ...coerceBean({ id: 'bag:t', name: 'Tagged' })!, tags: ['fruity'] });
		t.save({ bean: pick(t, 'bag:t') });
		expect(t.row().tags).toEqual(['fruity']);
	});
});

describe("a manual log's facts", () => {
	const logged = () =>
		machineShot({ dose: 15, waterG: 240 }, {
			brewMethod: 'v60',
			bean: { beanId: 'bag:a', name: 'Bag a' },
			bagDebit: 15
		} as Partial<StoredShot>);

	it('a new dose re-settles the bag; other facts ride the same write', () => {
		const t = setup(logged(), { 'bag:a': [250, 100] });
		t.save({ dose: 16, waterG: 250, brewTempC: 94 });
		expect(t.bag('bag:a')).toBeCloseTo(99, 4);
		const row = new HistoryStore().get('shot:m')!;
		expect(row.metadata).toMatchObject({ dose: 16, waterG: 250 });
		expect(row.brewTempTarget).toBe(94);
		expect(row.bagDebit).toBeCloseTo(16, 4);
		expect(t.persist).toHaveBeenCalledOnce();
	});

	it('a fact that is not the dose moves no bag and sends nothing', () => {
		const t = setup(logged(), { 'bag:a': [250, 100] });
		t.save({ waterG: 260 });
		expect(t.bag('bag:a')).toBe(100);
		expect(t.out.mark).not.toHaveBeenCalled();
		expect(t.out.visualizer).not.toHaveBeenCalled();
	});

	it.each([Date.now() + 86_400_000, 0])('a refused date (%s) refuses the whole Save', (completedAt) => {
		const t = setup(logged(), { 'bag:a': [250, 100] });
		expect(t.save({ dose: 16, completedAt })).toBeNull();
		expect(t.bag('bag:a')).toBe(100);
		expect(t.persist).not.toHaveBeenCalled();
		expect(t.out.mark).not.toHaveBeenCalled();
	});

	it("a machine shot's facts are never edited this way", () => {
		const t = setup(machineShot({ waterG: 1 }));
		expect(t.save({ waterG: 300 })).toBeNull();
		expect(t.persist).not.toHaveBeenCalled();
	});
});

describe('the preview: the shot as Save would store it', () => {
	it('the pending dose shows in the ratio and as typed', () => {
		const shot = machineShot({ dose: 18, doseSource: DoseSource.Scale, doseWeighed: WEIGHED, yieldOut: 36 });
		const shown = applyShotEdits(shot, { dose: 20 }, { grinders: [] });
		expect(shown.metadata).toMatchObject({ dose: 20, doseSource: DoseSource.Typed, doseWeighed: WEIGHED });
		expect(changedFields(shot, shown)).toEqual(new Set(['dose']));
		expect(shot.metadata.dose).toBe(18);
	});

	it('an empty draft is the stored shot itself', () => {
		const shot = machineShot({ dose: 18 });
		expect(applyShotEdits(shot, {}, { grinders: [] })).toBe(shot);
	});
});

describe('PR #1014 review fixes', () => {
	const onA = (bagDebit: number | undefined, extra: Partial<StoredShot> = {}) =>
		machineShot({ dose: 18, doseSource: DoseSource.Profile, notes: 'Bright' }, {
			bean: { beanId: 'bag:a', name: 'Bag a' },
			...(bagDebit !== undefined ? { bagDebit } : {}),
			...extra
		} as Partial<StoredShot>);
	const pick = (t: ReturnType<typeof setup>, id: string | null): ShotEditDraft['bean'] => ({
		bean: id ? t.beans.getBean(id)! : null,
		roaster: null
	});
	/** A bag as the store holds it, tombstones included. */
	const stored = (t: ReturnType<typeof setup>, id: string) =>
		(t.beans as unknown as { envelope: { beans: { id: string; remaining: number; deletedAt?: number }[] } }).envelope.beans.find(
			(b) => b.id === id
		);
	const ctx = { grinders: [] };

	it('review 3: a recorded zero take settles a new dose (Android has the same numbers)', () => {
		const t = setup(onA(0), { 'bag:a': [250, 200] });
		t.save({ dose: 21 });
		expect(t.bag('bag:a')).toBeCloseTo(197, 4);
		expect(t.row().bagDebit).toBeCloseTo(3, 4);
	});

	it('review 4: a dose edit never credits a deleted (tombstoned) bag and keeps the recorded take', () => {
		const t = setup(onA(18), { 'bag:a': [250, 100] });
		t.beans.upsertBean({ ...t.beans.getBean('bag:a')!, visualizerId: 'viz:bag' });
		t.beans.deleteBean('bag:a');
		expect(stored(t, 'bag:a')?.deletedAt).toBeTruthy();
		const before = stored(t, 'bag:a')?.remaining;
		t.save({ dose: 15 });
		expect(stored(t, 'bag:a')?.remaining).toBe(before);
		expect(t.row().bagDebit).toBe(18);
		expect(t.row().metadata.dose).toBe(15);
	});

	it('review 4: a dose edit on a hard-deleted bag keeps the recorded take', () => {
		const t = setup(onA(18), { 'bag:a': [250, 100] });
		t.beans.deleteBean('bag:a');
		expect(stored(t, 'bag:a')).toBeUndefined();
		t.save({ dose: 15 });
		expect(t.row().bagDebit).toBe(18);
	});

	it('review 4: a move never credits a tombstoned old bag', () => {
		const t = setup(onA(18), { 'bag:a': [250, 100], 'bag:b': [250, 200] });
		t.beans.upsertBean({ ...t.beans.getBean('bag:a')!, visualizerId: 'viz:bag' });
		const b = pick(t, 'bag:b');
		t.beans.deleteBean('bag:a');
		const before = stored(t, 'bag:a')?.remaining;
		t.save({ bean: b });
		expect(stored(t, 'bag:a')?.remaining).toBe(before);
		expect(t.bag('bag:b')).toBeCloseTo(182, 4);
	});

	it.each([
		{ mark: 'a replay', extra: { replay: true } },
		{ mark: "a remote's copy of the hub's shot", extra: { mirrorCopy: true } }
	])('review 7: $mark with a positive recorded take moves no bag, old or new', ({ extra }) => {
		const t = setup(onA(18, extra), { 'bag:a': [250, 100], 'bag:b': [250, 200] });
		t.save({ bean: pick(t, 'bag:b'), dose: 20 });
		expect(t.bag('bag:a')).toBe(100);
		expect(t.bag('bag:b')).toBe(200);
		expect(t.row().bean?.beanId).toBe('bag:b');
		expect(t.row().bagDebit).toBe(0);
	});

	it('review 6: a field edited back to the base leaves the draft', () => {
		const base = onA(18);
		const draft = pruneDraft(base, { dose: 18, rating: 0, notes: 'Bright', tags: [], tagsBase: [] }, ctx);
		expect(draft).toEqual({});
		// As typed, a text field stays unless it is the stored text exactly.
		expect(pruneDraft(base, { barista: ' ' }, ctx, { asTyped: true })).toEqual({ barista: ' ' });
		expect(pruneDraft(base, { notes: 'Bright' }, ctx, { asTyped: true })).toEqual({});
	});

	it('review 6: a reverted field never overwrites a newer value; only the changed field is written', () => {
		const t = setup(onA(18), { 'bag:a': [250, 200] });
		const base = t.row();
		// Another tab sets the dose to 19 g meanwhile; this draft kept the 18 g it stepped back to.
		t.history.saveShotEdits('shot:m', { dose: 19 });
		const out = saveShotDraft('shot:m', { dose: 18, notes: 'Juicy' }, base, { history: t.history, beans: t.beans }, t.out);
		expect(out.kind).toBe('saved');
		expect(t.row().metadata.dose).toBe(19);
		expect(t.row().metadata.notes).toBe('Juicy');
	});

	it('review 6: a Save over a field changed elsewhere writes nothing and names it', () => {
		const t = setup(onA(18), { 'bag:a': [250, 200] });
		const base = t.row();
		t.history.saveShotEdits('shot:m', { dose: 19 });
		t.persist.mockClear();
		const out = saveShotDraft('shot:m', { dose: 20, rating: 4 }, base, { history: t.history, beans: t.beans }, t.out);
		expect(out.kind).toBe('conflict');
		if (out.kind !== 'conflict') return;
		expect(out.fields).toEqual(['dose']);
		expect(out.message).toBe(
			'Not saved: the dose changed elsewhere since you started editing. Save again to replace it with your edit, or Discard changes to keep it.'
		);
		expect(t.persist).not.toHaveBeenCalled();
		expect(t.row().metadata.rating ?? 0).toBe(0);
		// Re-based on the row as stored now, the second Save writes it.
		expect(draftConflicts(out.row, t.row(), { dose: 20 })).toEqual([]);
		const again = saveShotDraft('shot:m', { dose: 20, rating: 4 }, out.row, { history: t.history, beans: t.beans }, t.out);
		expect(again.kind).toBe('saved');
		expect(t.row().metadata.dose).toBe(20);
	});

	it('review 10: a tag copied from a new bean can be taken away before Save', () => {
		const t = setup(onA(18, { tags: [] }), { 'bag:a': [250, 100] });
		t.beans.upsertBean({ ...coerceBean({ id: 'bag:t', name: 'Tagged' })!, tags: ['washed'] });
		let draft: ShotEditDraft = { bean: pick(t, 'bag:t') };
		const shown = applyShotEdits(t.row(), draft, ctx).tags ?? [];
		expect(shown).toEqual(['washed']);
		draft = editDraftTags(draft, shown, []);
		expect(applyShotEdits(t.row(), draft, ctx).tags).toEqual([]);
		expect(pruneDraft(t.row(), draft, ctx).tags).toEqual([]);
		t.save(pruneDraft(t.row(), draft, ctx));
		expect(t.row().tags).toEqual([]);
	});

	it('review 10: a tag a pull brings in mid-draft can be taken away; untouched ones stay', () => {
		const t = setup(onA(18, { tags: ['house'] }), { 'bag:a': [250, 100] });
		let draft = editDraftTags({}, ['house'], ['house', 'mine']);
		// A pull adds "website" to the stored row meanwhile.
		t.history.saveShotEdits('shot:m', { tags: ['house', 'website'], tagsBase: ['house'] });
		const shown = applyShotEdits(t.row(), draft, ctx).tags ?? [];
		expect(shown).toEqual(['house', 'website', 'mine']);
		draft = editDraftTags(draft, shown, ['house', 'mine']);
		t.save(draft);
		expect(t.row().tags).toEqual(['house', 'mine']);
	});

	it('review 11: a refused brew date is refused with a message', () => {
		const t = setup(
			machineShot({ dose: 15, waterG: 240 }, { brewMethod: 'v60' } as Partial<StoredShot>)
		);
		const out = saveShotDraft(
			'shot:m',
			{ completedAt: Date.now() + 86_400_000, rating: 4 },
			t.row(),
			{ history: t.history, beans: t.beans },
			t.out
		);
		expect(out).toEqual({ kind: 'refused', message: 'Fix the date before saving.' });
		expect(t.row().metadata.rating ?? 0).toBe(0);
	});
});

describe('the TDS and the extraction it gives (#767)', () => {
	const V = { visualizerId: 'viz:1' } as Partial<StoredShot>;
	const MEASURED = { dose: 18, yieldOut: 38.2, tds: 9.35, extractionYield: 19.84 };

	it('a typed TDS stores both, and marks only them', () => {
		const t = setup(machineShot({ dose: 18, yieldOut: 38.2 }, V));
		expect(t.save({ tds: '9,35' })).toEqual(new Set(['extraction']));
		expect(t.row().metadata).toMatchObject({ tds: 9.35, extractionYield: 19.84 });
		expect(t.out.mark).toHaveBeenCalledWith({ annotations: false, barista: false, extraction: true, tags: null });
		expect(t.out.visualizer).toHaveBeenCalledOnce();
		expect(t.out.decent).toHaveBeenCalledOnce();
	});

	it('clearing the field removes both', () => {
		const t = setup(machineShot(MEASURED, V));
		t.save({ tds: '' });
		expect(t.row().metadata).toMatchObject({ tds: null, extractionYield: null });
	});

	it('a dose edit works the extraction out again, and marks it', () => {
		const t = setup(machineShot(MEASURED, V));
		t.save({ dose: 18.5 });
		expect(t.row().metadata).toMatchObject({ dose: 18.5, tds: 9.35, extractionYield: 19.31 });
		expect(t.out.mark).toHaveBeenCalledWith(expect.objectContaining({ annotations: true, extraction: true }));
	});

	it('an imported extraction stays through another edit; a dose edit without a TDS marks none', () => {
		const t = setup(machineShot({ ...MEASURED, extractionYield: 20.5 }, V));
		t.save({ rating: 4 });
		expect(t.row().metadata.extractionYield).toBe(20.5);
		const u = setup(machineShot({ dose: 18, yieldOut: 38.2 }, V));
		u.save({ dose: 18.5 });
		expect(u.out.mark).toHaveBeenCalledWith(expect.objectContaining({ extraction: false }));
	});

	it("a logged espresso's yield edit works it out; a hand brew's water never stands in", () => {
		const log = { manual: true, brewMethod: 'espresso' } as unknown as Partial<StoredShot>;
		const t = setup(machineShot({ dose: 18, yieldOut: null, tds: 9.35 }, log));
		expect(applyShotEdits(t.row(), { yieldOut: 38.2 }, { grinders: [], manual: true }).metadata.extractionYield).toBe(19.84);
		const v60 = machineShot({ dose: 15, yieldOut: null, waterG: 250 }, { brewMethod: 'v60' } as Partial<StoredShot>);
		const after = applyShotEdits(v60, { tds: '1.35' }, { grinders: [], manual: true });
		expect(after.metadata).toMatchObject({ tds: 1.35, extractionYield: null });
	});

	it('a refused TDS stays in the draft as typed, and is never saved', () => {
		const t = setup(machineShot(MEASURED, V));
		const base = t.row();
		const draft = pruneDraft(base, { tds: '93.5', rating: 4 }, { grinders: [] }, { asTyped: true });
		expect(draft.tds).toBe('93.5');
		const outcome = saveShotDraft('shot:m', draft, base, { history: t.history, beans: t.beans }, t.out);
		expect(outcome).toMatchObject({ kind: 'refused' });
		expect(t.persist).not.toHaveBeenCalled();
	});

	it('a TDS changed elsewhere since is a conflict', () => {
		const base = machineShot(MEASURED);
		const stored = machineShot({ ...MEASURED, tds: 8 });
		expect(draftConflicts(base, stored, { tds: '9.5' })).toEqual(['TDS']);
	});
});
