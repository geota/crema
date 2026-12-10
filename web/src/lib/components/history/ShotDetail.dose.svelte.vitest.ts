/**
 * A machine shot's dose in its detail (#666): where it came from ("18.1 g ·
 * weighed on Lunar"), and the dose edit (X43): the stepper holds the dose
 * until Save, which goes to the page once (the core's `edit_shot_dose`);
 * Discard puts it back. Both arrangements.
 */
import '#lib/testing/dom-stubs.js';
import { afterEach, beforeAll, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { initTestWasm } from '#lib/testing/test-init.js';
import type { StoredShot } from '#lib/history/index.js';
import { DoseSource } from '#lib/core/crema-core.js';
import ShotDetail from './ShotDetail.svelte';
import WithAppContext from '#lib/testing/WithAppContext.svelte';

const layout = vi.hoisted(() => ({ current: true }));
vi.mock('#lib/shell/phone.svelte.js', () => ({ phoneLayout: layout }));
Element.prototype.animate = vi.fn(() => ({ cancel: vi.fn(), finish: vi.fn() }) as unknown as Animation);

beforeAll(async () => {
	await initTestWasm();
});

const shotOf = (over: Partial<StoredShot>): StoredShot =>
	({
		id: 'shot:a',
		profileName: 'Profile',
		completedAt: 1_790_000_000_000,
		metadata: { notes: '', rating: 0, grinderSetting: '470', yieldOut: 36.2 },
		record: { duration: 30_000, samples: [] },
		bean: null,
		tags: [],
		grinderModel: 'Motto 80',
		...over
	}) as unknown as StoredShot;

let host: ReturnType<typeof mount> | null = null;

afterEach(() => {
	if (host) unmount(host);
	host = null;
	document.body.innerHTML = '';
});

function show(shot: StoredShot) {
	const onShotDoseEdit = vi.fn();
	const onUnsavedChange = vi.fn();
	const noop = vi.fn();
	host = mount(WithAppContext, {
		target: document.body,
		props: {
			app: null,
			component: ShotDetail,
			props: {
				shot,
				onNotesChange: noop,
				onNextPlanChange: noop,
				onRatingChange: noop,
				onPrivacyChange: noop,
				onGrinderModelChange: noop,
				onPersonChange: noop,
				onTagsChange: noop,
				onGrindChange: noop,
				onBeanChange: noop,
				onShotDoseEdit,
				onUnsavedChange
			}
		}
	});
	flushSync();
	return { onShotDoseEdit, onUnsavedChange };
}

const fact = (): Element => document.querySelector('[data-testid="dose-provenance"]')!;
const button = (label: string): HTMLButtonElement =>
	[...fact().querySelectorAll('button')].find((b) => b.textContent?.trim() === label)!;
const step = (dir: 'Increase' | 'Decrease'): void => {
	fact().querySelector<HTMLButtonElement>(`[aria-label="${dir} Dose"]`)!.click();
	flushSync();
};

const WEIGHED = { grams: 18.1, atMs: 1_796_000_000_000, scale: 'Lunar' };

for (const phone of [true, false]) {
	describe(`a machine shot's dose in its detail (${phone ? 'phone' : 'wide'})`, () => {
		it('names where the dose came from', () => {
			layout.current = phone;
			show(
				shotOf({
					metadata: {
						dose: 18.4,
						doseSource: DoseSource.Typed,
						doseWeighed: WEIGHED,
						yieldOut: 36.2
					}
				})
			);
			const line = document.querySelector('[data-testid="dose-provenance"]')!.textContent;
			expect(line).toContain('Dose 18.4 g · typed (weighed 18.1 g)');
		});

		it('stepping saves nothing; Save sends the dose once', () => {
			layout.current = phone;
			const t = show(
				shotOf({ metadata: { dose: 18.1, doseSource: DoseSource.Scale, doseWeighed: WEIGHED } })
			);
			expect(fact().textContent).toContain('18.1 g · weighed on Lunar');
			button('Edit dose').click();
			flushSync();
			step('Increase');
			step('Increase');
			expect(t.onShotDoseEdit).not.toHaveBeenCalled();
			// The line reads as the Save would leave it.
			expect(fact().textContent).toContain('Dose 18.3 g · typed (weighed 18.1 g)');
			expect(t.onUnsavedChange).toHaveBeenLastCalledWith(true);
			button('Save').click();
			flushSync();
			expect(t.onShotDoseEdit).toHaveBeenCalledTimes(1);
			const [id, dose] = t.onShotDoseEdit.mock.calls[0];
			expect(id).toBe('shot:a');
			expect(dose).toBeCloseTo(18.3, 5);
			expect(t.onUnsavedChange).toHaveBeenLastCalledWith(false);
			expect(button('Edit dose')).toBeTruthy();
		});

		it('Discard puts the saved dose back and sends nothing', () => {
			layout.current = phone;
			const t = show(
				shotOf({ metadata: { dose: 18.1, doseSource: DoseSource.Scale, doseWeighed: WEIGHED } })
			);
			button('Edit dose').click();
			flushSync();
			step('Decrease');
			expect(fact().textContent).toContain('18.0 g · typed');
			button('Discard').click();
			flushSync();
			expect(t.onShotDoseEdit).not.toHaveBeenCalled();
			expect(fact().textContent).toContain('Dose 18.1 g · weighed on Lunar');
			expect(t.onUnsavedChange).toHaveBeenLastCalledWith(false);
		});

		it('stepping up and back leaves nothing to save', () => {
			layout.current = phone;
			const t = show(
				shotOf({ metadata: { dose: 18.1, doseSource: DoseSource.Scale, doseWeighed: WEIGHED } })
			);
			button('Edit dose').click();
			flushSync();
			step('Increase');
			step('Decrease');
			expect(fact().textContent).toContain('Dose 18.1 g · weighed on Lunar');
			expect(button('Save').disabled).toBe(true);
			button('Save').click();
			flushSync();
			expect(t.onShotDoseEdit).not.toHaveBeenCalled();
			expect(t.onUnsavedChange).toHaveBeenLastCalledWith(false);
		});
	});
}
