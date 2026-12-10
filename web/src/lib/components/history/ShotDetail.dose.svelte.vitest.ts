/**
 * A machine shot's dose in its detail (#666): where it came from ("18.1 g ·
 * weighed on Lunar"), and shot detail's one save model (X43, amended
 * 2026-12-10): the dose stepper and every other field edit wait in one draft
 * the detail shows applied (the ratio too); one Save hands it to the page
 * once; Discard puts it all back; delete and start-from-shot ask first. Both
 * arrangements.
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
const guard = vi.hoisted(() => ({ confirm: vi.fn(async () => true), goto: vi.fn() }));
vi.mock('#lib/beans/unsaved-guard.js', () => ({
	confirmDiscardChanges: () => guard.confirm(),
	guardUnsavedChanges: () => ({ release: () => {} })
}));
vi.mock('$app/navigation', () => ({ goto: guard.goto, beforeNavigate: () => {} }));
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
	const onSaveEdits = vi.fn();
	const onUnsavedChange = vi.fn();
	const onDelete = vi.fn();
	host = mount(WithAppContext, {
		target: document.body,
		props: {
			app: null,
			component: ShotDetail,
			// The phone's ⋮ sheet open, so its Delete rows are on the page.
			props: { shot, onSaveEdits, onUnsavedChange, onDelete, phoneMenuOpen: true }
		}
	});
	flushSync();
	return { onSaveEdits, onUnsavedChange, onDelete };
}

const fact = (): Element => document.querySelector('[data-testid="dose-provenance"]')!;
const button = (label: string): HTMLButtonElement =>
	[...fact().querySelectorAll('button')].find((b) => b.textContent?.trim() === label)!;
/** The ratio as the detail shows it, phone line or wide tile. */
const ratio = (): string => {
	const text = document.body.textContent ?? '';
	return /1:\d+(?:\.\d+)?/.exec(text.slice(text.indexOf('Ratio')))?.[0] ?? '';
};
const star = (n: number): void => {
	document.querySelectorAll<HTMLButtonElement>('[role="radio"]')[n - 1].click();
	flushSync();
};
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

		it('stepping saves nothing; Save sends the draft once', () => {
			layout.current = phone;
			const t = show(
				shotOf({ metadata: { dose: 18.1, doseSource: DoseSource.Scale, doseWeighed: WEIGHED } })
			);
			expect(fact().textContent).toContain('18.1 g · weighed on Lunar');
			button('Edit dose').click();
			flushSync();
			step('Increase');
			step('Increase');
			expect(t.onSaveEdits).not.toHaveBeenCalled();
			// The line reads as the Save would leave it.
			expect(fact().textContent).toContain('Dose 18.3 g · typed (weighed 18.1 g)');
			expect(t.onUnsavedChange).toHaveBeenLastCalledWith(true, 'shot:a');
			button('Save').click();
			flushSync();
			expect(t.onSaveEdits).toHaveBeenCalledTimes(1);
			const [id, draft] = t.onSaveEdits.mock.calls[0];
			expect(id).toBe('shot:a');
			expect(draft.dose).toBeCloseTo(18.3, 5);
			expect(t.onUnsavedChange).toHaveBeenLastCalledWith(false, 'shot:a');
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
			expect(t.onSaveEdits).not.toHaveBeenCalled();
			expect(fact().textContent).toContain('Dose 18.1 g · weighed on Lunar');
			expect(t.onUnsavedChange).toHaveBeenLastCalledWith(false, 'shot:a');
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
			expect(t.onSaveEdits).not.toHaveBeenCalled();
			expect(t.onUnsavedChange).toHaveBeenLastCalledWith(false, 'shot:a');
		});

		it('the ratio shows the pending dose; Save and Discard show while any edit waits', () => {
			layout.current = phone;
			show(shotOf({ metadata: { dose: 18, doseSource: DoseSource.Profile, yieldOut: 36 } }));
			expect(ratio()).toBe('1:2.0');
			expect(document.querySelector('[data-testid="shot-edits"]')).toBeNull();
			button('Edit dose').click();
			flushSync();
			for (let i = 0; i < 20; i++) step('Increase');
			expect(fact().textContent).toContain('Dose 20.0 g · typed');
			expect(ratio()).toBe('1:1.8');
			// The rating alone is enough to bring the row up, stepper closed.
			button('Discard').click();
			flushSync();
			expect(ratio()).toBe('1:2.0');
			star(4);
			expect(document.querySelector('[data-testid="shot-edits"]')).not.toBeNull();
			expect(fact().classList.contains('is-pending')).toBe(true);
		});

		it('every field joins one Save; Discard puts every one back', () => {
			layout.current = phone;
			const t = show(shotOf({ metadata: { dose: 18, rating: 2, notes: '', yieldOut: 36 } }));
			star(5);
			button('Edit dose').click();
			flushSync();
			step('Increase');
			document.querySelectorAll<HTMLButtonElement>('.hi-privacy-chip')[2].click();
			flushSync();
			button('Discard').click();
			flushSync();
			expect(t.onSaveEdits).not.toHaveBeenCalled();
			expect(document.querySelectorAll('[role="radio"][aria-checked="true"]').length).toBeLessThanOrEqual(1);
			expect(document.querySelector('[data-testid="shot-edits"]')).toBeNull();
			expect(t.onUnsavedChange).toHaveBeenLastCalledWith(false, 'shot:a');
			star(5);
			button('Edit dose').click();
			flushSync();
			step('Increase');
			document.querySelectorAll<HTMLButtonElement>('.hi-privacy-chip')[2].click();
			flushSync();
			button('Save').click();
			flushSync();
			expect(t.onSaveEdits).toHaveBeenCalledOnce();
			const [, draft] = t.onSaveEdits.mock.calls[0];
			expect(draft).toMatchObject({ rating: 5, privacy: 'private' });
			expect(draft.dose).toBeCloseTo(18.1, 5);
		});

		it('a star set and set back leaves nothing to save', () => {
			layout.current = phone;
			const t = show(shotOf({ metadata: { dose: 18, rating: 3 } }));
			star(5);
			expect(button('Save').disabled).toBe(false);
			star(3);
			expect(document.querySelector('[data-testid="shot-edits"]')).toBeNull();
			expect(t.onSaveEdits).not.toHaveBeenCalled();
		});

		it('delete asks "Discard unsaved changes?" first; kept edits stop the delete', async () => {
			layout.current = phone;
			const t = show(shotOf({ metadata: { dose: 18, rating: 1 } }));
			star(4);
			guard.confirm.mockResolvedValueOnce(false);
			await deleteFromMenu(phone);
			expect(guard.confirm).toHaveBeenCalledOnce();
			expect(t.onDelete).not.toHaveBeenCalled();
			guard.confirm.mockResolvedValueOnce(true);
			await deleteFromMenu(phone);
			expect(t.onDelete).toHaveBeenCalledExactlyOnceWith('shot:a', { remote: false });
			expect(t.onSaveEdits).not.toHaveBeenCalled();
		});

		it('delete with nothing pending asks nothing here', async () => {
			layout.current = phone;
			const t = show(shotOf({ metadata: { dose: 18 } }));
			await deleteFromMenu(phone);
			expect(guard.confirm).not.toHaveBeenCalled();
			expect(t.onDelete).toHaveBeenCalledOnce();
		});

		it('start from this shot asks first, and stays when the edits are kept', async () => {
			layout.current = phone;
			show(shotOf({ metadata: { dose: 18, rating: 1 } }));
			star(4);
			guard.confirm.mockResolvedValueOnce(false);
			await startFromShot(phone);
			expect(guard.confirm).toHaveBeenCalledOnce();
			expect(guard.goto).not.toHaveBeenCalled();
			guard.confirm.mockResolvedValueOnce(true);
			await startFromShot(phone);
			expect(guard.goto).toHaveBeenCalledOnce();
		});

		it('pin keeps the pending edits', () => {
			layout.current = phone;
			const onPinnedChange = vi.fn();
			host = mount(WithAppContext, {
				target: document.body,
				props: {
					app: null,
					component: ShotDetail,
					props: { shot: shotOf({ metadata: { dose: 18 } }), onSaveEdits: vi.fn(), onPinnedChange, phoneMenuOpen: false }
				}
			});
			flushSync();
			star(4);
			onPinnedChange.mockClear();
			if (!phone) {
				[...document.querySelectorAll<HTMLButtonElement>('button')].find((b) => b.textContent?.trim() === 'Pin')!.click();
				flushSync();
				expect(onPinnedChange).toHaveBeenCalledOnce();
			}
			expect(document.querySelector('[data-testid="shot-edits"]')).not.toBeNull();
		});
	});
}

afterEach(() => {
	guard.confirm.mockReset();
	guard.confirm.mockImplementation(async () => true);
	guard.goto.mockReset();
});

/** Delete from this device: the ⋮ sheet on the phone, the Delete button wide. */
async function deleteFromMenu(phone: boolean): Promise<void> {
	if (phone) {
		[...document.querySelectorAll<HTMLButtonElement>('button')]
			.find((b) => b.textContent?.includes('Delete shot'))!
			.click();
	} else {
		[...document.querySelectorAll<HTMLButtonElement>('button')].find((b) => b.textContent?.trim() === 'Delete')!.click();
	}
	await new Promise((r) => setTimeout(r, 0));
	flushSync();
}

async function startFromShot(phone: boolean): Promise<void> {
	const label = phone ? 'Start from shot' : 'Start from this shot';
	[...document.querySelectorAll<HTMLButtonElement>('button')].find((b) => b.textContent?.trim() === label)!.click();
	await new Promise((r) => setTimeout(r, 0));
	flushSync();
}

describe('the edits row scrolled out of view', () => {
	/** Stand in for the browser's observer: `scroll(false)` reports the row gone. */
	function observe() {
		const seen: Array<(entries: Array<{ isIntersecting: boolean }>) => void> = [];
		vi.stubGlobal(
			'IntersectionObserver',
			class {
				constructor(cb: (entries: Array<{ isIntersecting: boolean }>) => void) {
					seen.push(cb);
				}
				observe() {}
				disconnect() {}
			}
		);
		return (inView: boolean) => {
			for (const cb of seen) cb([{ isIntersecting: inView }]);
			flushSync();
		};
	}
	const float = () => document.querySelector('[data-testid="shot-edits-float"]');
	const floatButton = (label: string) =>
		[...float()!.querySelectorAll('button')].find((b) => b.textContent?.trim() === label)!;

	afterEach(() => vi.unstubAllGlobals());

	it('wide: a floating Save sends the draft once, only while edits wait', () => {
		layout.current = false;
		const scroll = observe();
		const t = show(shotOf({ metadata: { dose: 18 } }));
		scroll(false);
		expect(float()).toBeNull();
		star(4);
		expect(float()).not.toBeNull();
		scroll(true);
		expect(float()).toBeNull();
		scroll(false);
		floatButton('Save').click();
		flushSync();
		expect(t.onSaveEdits).toHaveBeenCalledTimes(1);
		expect(t.onSaveEdits.mock.calls[0][1].rating).toBe(4);
	});

	it('wide: the floating Discard puts the edits back', () => {
		layout.current = false;
		const scroll = observe();
		const t = show(shotOf({ metadata: { dose: 18 } }));
		star(4);
		scroll(false);
		floatButton('Discard').click();
		flushSync();
		expect(float()).toBeNull();
		expect(document.querySelector('[data-testid="shot-edits"]')).toBeNull();
		expect(t.onSaveEdits).not.toHaveBeenCalled();
	});

	it('phone: no floating bar; the row sticks in the scrolling page', () => {
		layout.current = true;
		const scroll = observe();
		show(shotOf({ metadata: { dose: 18 } }));
		star(4);
		scroll(false);
		expect(float()).toBeNull();
	});
});
