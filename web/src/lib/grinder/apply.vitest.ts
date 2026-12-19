/**
 * A pick's grinder settings reach the app, and Brew's grind note shows the
 * core's apply view only while it is the selected bag's and grinder's.
 */
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { GrinderApplyTarget, GrinderApplyView } from '#lib/core/crema-core.js';
import { grinderApplyNote, requestGrinderApply, setGrinderApplySink } from './apply';

const target: GrinderApplyTarget = {
	beanId: 'bean:placeholder',
	grinderId: 'grinder:motto',
	grinderName: 'Motto 80',
	settings: { grindRpm: 1200 }
};
const view = (over: Partial<GrinderApplyView> = {}): GrinderApplyView => ({
	status: { type: 'Applied' },
	message: 'Motto 80 set to 1200 rpm',
	undo: false,
	canUndo: true,
	...over
} as GrinderApplyView);
const active = { beanId: 'bean:placeholder', grinderId: 'grinder:motto' };

afterEach(() => setGrinderApplySink(null));

describe('the pick hands its target to the app', () => {
	it('sends a target, and nothing without one or without an app', () => {
		requestGrinderApply(target);
		const sink = vi.fn();
		setGrinderApplySink(sink);
		requestGrinderApply(undefined);
		requestGrinderApply(null);
		expect(sink).not.toHaveBeenCalled();
		requestGrinderApply(target);
		expect(sink).toHaveBeenCalledWith(target);
	});
});

describe("Brew's grind note", () => {
	it("is the core's words with Undo while the pick is still selected", () => {
		const undo = vi.fn();
		const note = grinderApplyNote(view(), target, active, undo)!;
		expect(note.message).toBe('Motto 80 set to 1200 rpm');
		expect(note.pending).toBe(false);
		expect(note.failed).toBe(false);
		expect(note.onUndo).toBe(undo);
	});

	it('says pending and failed, and offers Undo only when the core does', () => {
		const pending = grinderApplyNote(view({ status: { type: 'Pending' } as never, canUndo: false }), target, active, vi.fn())!;
		expect(pending.pending).toBe(true);
		expect(pending.onUndo).toBeNull();
		const failed = grinderApplyNote(
			view({ status: { type: 'Failed', content: { reason: { type: 'Unanswered' } } } as never }),
			target,
			active,
			vi.fn()
		)!;
		expect(failed.failed).toBe(true);
	});

	it('is gone with another bag or grinder selected, or no apply', () => {
		expect(grinderApplyNote(view(), target, { ...active, beanId: 'bean:other' }, vi.fn())).toBeNull();
		expect(grinderApplyNote(view(), target, { ...active, grinderId: null }, vi.fn())).toBeNull();
		expect(grinderApplyNote(null, target, active, vi.fn())).toBeNull();
		expect(grinderApplyNote(view(), null, active, vi.fn())).toBeNull();
		expect(grinderApplyNote(view({ message: '' }), target, active, vi.fn())).toBeNull();
	});
});

describe('the UI snapshot keeps the apply view and the presets', () => {
	it('a view replaces the last, Dropped clears it; presets land on the grinder', async () => {
		const { applyEvent, INITIAL_SNAPSHOT } = await import('#lib/state/ui-state.svelte.js');
		const applied = view();
		let s = applyEvent(INITIAL_SNAPSHOT, { type: 'GrinderApply', content: { apply: applied } } as never);
		expect(s.grinderApply).toEqual(applied);
		s = applyEvent(s, {
			type: 'GrinderApply',
			content: { apply: view({ status: { type: 'Dropped' } as never, message: '' }) }
		} as never);
		expect(s.grinderApply).toBeNull();
		const presets = [{ uid: 'u'.repeat(32), name: 'Espresso', index: 2 }];
		s = applyEvent(s, { type: 'GrinderPresets', content: { presets } } as never);
		expect(s.grinder.presets).toEqual(presets);
	});
});
