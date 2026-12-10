/**
 * Shot detail's one save model (X43, amended 2026-12-10), both arrangements:
 * the Dose stepper sits beside Grind below the chart with the core's source
 * under it ("weighed on Lunar"), and the pending ratio once stepped; every
 * edit waits in one draft the detail shows applied; the header's Save (the
 * phone's sits in the page's top bar and calls the detail's `saveEdits`) is
 * greyed until something differs and hands the draft to the page once; the
 * ⋮ menu's "Discard changes" puts it all back; delete and start-from-shot ask
 * first.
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

afterEach(() => {
	guard.confirm.mockReset();
	guard.confirm.mockImplementation(async () => true);
	guard.goto.mockReset();
});

interface Shown {
	onSaveEdits: ReturnType<typeof vi.fn>;
	onUnsavedChange: ReturnType<typeof vi.fn>;
	onDelete: ReturnType<typeof vi.fn>;
	/** The detail's exports, as the page's `bind:this` holds them. */
	detail: { saveEdits(): void; discardEdits(): void };
}

function show(shot: StoredShot, extra: Record<string, unknown> = {}): Shown {
	const onSaveEdits = vi.fn();
	const onUnsavedChange = vi.fn();
	const onDelete = vi.fn();
	let detail: Shown['detail'] | undefined;
	host = mount(WithAppContext, {
		target: document.body,
		props: {
			app: null,
			component: ShotDetail,
			// The phone's ⋮ sheet open, so its rows are on the page.
			props: { shot, onSaveEdits, onUnsavedChange, onDelete, phoneMenuOpen: true, ...extra },
			onRef: (r: Record<string, unknown>) => (detail = r as unknown as Shown['detail'])
		}
	});
	flushSync();
	return { onSaveEdits, onUnsavedChange, onDelete, detail: detail! };
}

const stepper = (): Element => document.querySelector('[data-testid="dose-stepper"]')!;
const note = (): string => document.querySelector('[data-testid="dose-source"]')?.textContent?.trim() ?? '';
const byText = (label: string): HTMLButtonElement | undefined =>
	[...document.querySelectorAll<HTMLButtonElement>('button')].find((b) => b.textContent?.trim() === label);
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
	stepper().querySelector<HTMLButtonElement>(`[aria-label="${dir} Dose"]`)!.click();
	flushSync();
};
/** The wide header's Save. */
const headerSave = (): HTMLButtonElement | null => document.querySelector('[data-testid="shot-save"]');
/** Save as the user would: the header's button wide, the top bar's call on the phone. */
function save(t: Shown, phone: boolean): void {
	if (phone) t.detail.saveEdits();
	else headerSave()!.click();
	flushSync();
}
/** The ⋮ menu's "Discard changes": the phone sheet's row, the wide header menu's item. */
function discardRow(phone: boolean): HTMLButtonElement {
	if (!phone && !document.querySelector('[role="menu"]')) {
		document.querySelector<HTMLButtonElement>('[aria-label="Shot options"]')!.click();
		flushSync();
	}
	return [...document.querySelectorAll<HTMLButtonElement>('button')].find((b) =>
		b.textContent?.includes('Discard changes')
	)!;
}
function discard(phone: boolean): void {
	discardRow(phone).click();
	flushSync();
}

const WEIGHED = { grams: 18.1, atMs: 1_796_000_000_000, scale: 'Lunar' };
const scaleShot = () =>
	shotOf({ metadata: { dose: 18.1, doseSource: DoseSource.Scale, doseWeighed: WEIGHED, yieldOut: 36.2 } });

describe('the wide header Save', () => {
	it('is there and greyed with nothing pending; a pending edit turns it on; it saves once', () => {
		layout.current = false;
		const t = show(scaleShot());
		expect(headerSave()).not.toBeNull();
		expect(headerSave()!.disabled).toBe(true);
		star(4);
		expect(headerSave()!.disabled).toBe(false);
		headerSave()!.click();
		flushSync();
		headerSave()!.click();
		flushSync();
		expect(t.onSaveEdits).toHaveBeenCalledOnce();
		expect(t.onSaveEdits.mock.calls[0][1]).toMatchObject({ rating: 4 });
		expect(headerSave()!.disabled).toBe(true);
	});

	it('sits in the pinned header beside the ⋮, not beside any field', () => {
		layout.current = false;
		show(scaleShot());
		star(4);
		const head = document.querySelector('.hi-detail-head')!;
		expect(head.contains(headerSave())).toBe(true);
		expect(head.querySelector('[aria-label="Shot options"]')).not.toBeNull();
		expect(document.querySelectorAll('[data-testid="shot-save"]')).toHaveLength(1);
		expect(byText('Discard')).toBeUndefined();
		expect(byText('Edit dose')).toBeUndefined();
	});
});

for (const phone of [true, false]) {
	describe(`shot detail's one Save (${phone ? 'phone' : 'wide'})`, () => {
		it('the Dose stepper beside Grind shows where the dose came from', () => {
			layout.current = phone;
			show(shotOf({ metadata: { dose: 18.4, doseSource: DoseSource.Typed, doseWeighed: WEIGHED, yieldOut: 36.2 } }));
			const pair = stepper().parentElement!;
			expect(pair.querySelector('[aria-label="Increase Grind"]')).not.toBeNull();
			expect(stepper().textContent).toContain('Dose');
			expect(note()).toBe('typed (weighed 18.1 g)');
		});

		it('stepping the dose saves nothing; the note gains the pending ratio; Save sends it once', () => {
			layout.current = phone;
			const t = show(scaleShot());
			expect(note()).toBe('weighed on Lunar');
			step('Increase');
			step('Increase');
			expect(t.onSaveEdits).not.toHaveBeenCalled();
			expect(note()).toBe('typed (weighed 18.1 g) · ratio 1:2.0');
			expect(t.onUnsavedChange).toHaveBeenLastCalledWith(true, 'shot:a', true);
			save(t, phone);
			expect(t.onSaveEdits).toHaveBeenCalledTimes(1);
			const [id, draft] = t.onSaveEdits.mock.calls[0];
			expect(id).toBe('shot:a');
			expect(draft.dose).toBeCloseTo(18.3, 5);
			expect(t.onUnsavedChange).toHaveBeenLastCalledWith(false, 'shot:a', false);
		});

		it('"Discard changes" is greyed with nothing pending, and puts the edits back', () => {
			layout.current = phone;
			const t = show(scaleShot());
			expect(discardRow(phone).disabled).toBe(true);
			step('Decrease');
			star(5);
			expect(discardRow(phone).disabled).toBe(false);
			discard(phone);
			expect(t.onSaveEdits).not.toHaveBeenCalled();
			expect(note()).toBe('weighed on Lunar');
			expect(document.querySelectorAll('[role="radio"][aria-checked="true"]').length).toBeLessThanOrEqual(1);
			expect(t.onUnsavedChange).toHaveBeenLastCalledWith(false, 'shot:a', false);
			// A sheet row closes the phone sheet; the wide menu stays to be read.
			if (!phone) expect(discardRow(phone).disabled).toBe(true);
		});

		it('stepping up and back leaves nothing to save', () => {
			layout.current = phone;
			const t = show(scaleShot());
			step('Increase');
			step('Decrease');
			expect(note()).toBe('weighed on Lunar');
			if (!phone) expect(headerSave()!.disabled).toBe(true);
			save(t, phone);
			expect(t.onSaveEdits).not.toHaveBeenCalled();
			expect(t.onUnsavedChange).toHaveBeenLastCalledWith(false, 'shot:a', false);
		});

		it('the ratio shows the pending dose', () => {
			layout.current = phone;
			show(shotOf({ metadata: { dose: 18, doseSource: DoseSource.Profile, yieldOut: 36 } }));
			expect(ratio()).toBe('1:2.0');
			expect(note()).toBe('from profile');
			for (let i = 0; i < 20; i++) step('Increase');
			expect(ratio()).toBe('1:1.8');
			expect(note()).toBe('typed · ratio 1:1.8');
			discard(phone);
			expect(ratio()).toBe('1:2.0');
		});

		it('every field joins one Save; "Discard changes" puts every one back', () => {
			layout.current = phone;
			const t = show(shotOf({ metadata: { dose: 18, rating: 2, notes: '', yieldOut: 36 } }));
			const edit = () => {
				star(5);
				step('Increase');
				document.querySelectorAll<HTMLButtonElement>('.hi-privacy-chip')[2].click();
				const notes = document.querySelector<HTMLTextAreaElement>('textarea')!;
				notes.value = 'Sweet, short finish.';
				notes.dispatchEvent(new Event('input', { bubbles: true }));
				flushSync();
			};
			edit();
			discard(phone);
			expect(t.onSaveEdits).not.toHaveBeenCalled();
			expect(document.querySelector<HTMLTextAreaElement>('textarea')!.value).toBe('');
			expect(t.onUnsavedChange).toHaveBeenLastCalledWith(false, 'shot:a', false);
			edit();
			save(t, phone);
			expect(t.onSaveEdits).toHaveBeenCalledOnce();
			const [, draft] = t.onSaveEdits.mock.calls[0];
			expect(draft).toMatchObject({ rating: 5, privacy: 'private', notes: 'Sweet, short finish.' });
			expect(draft.dose).toBeCloseTo(18.1, 5);
		});

		it('notes and next plan are plain inputs, always there', () => {
			layout.current = phone;
			show(shotOf({ metadata: { dose: 18, notes: 'Bright.' } }));
			const areas = document.querySelectorAll<HTMLTextAreaElement>('textarea');
			expect(areas).toHaveLength(2);
			expect(areas[0].value).toBe('Bright.');
			expect(byText('Edit')).toBeUndefined();
		});

		it('a star set and set back leaves nothing to save', () => {
			layout.current = phone;
			const t = show(shotOf({ metadata: { dose: 18, rating: 3 } }));
			star(5);
			expect(t.onUnsavedChange).toHaveBeenLastCalledWith(true, 'shot:a', true);
			star(3);
			expect(t.onUnsavedChange).toHaveBeenLastCalledWith(false, 'shot:a', false);
			expect(discardRow(phone).disabled).toBe(true);
			save(t, phone);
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
			const t = show(shotOf({ metadata: { dose: 18 } }), { onPinnedChange, phoneMenuOpen: false });
			star(4);
			if (!phone) {
				byText('Pin')!.click();
				flushSync();
				expect(onPinnedChange).toHaveBeenCalledOnce();
			}
			expect(t.onUnsavedChange).toHaveBeenLastCalledWith(true, 'shot:a', true);
			save(t, phone);
			expect(t.onSaveEdits.mock.calls[0][1]).toMatchObject({ rating: 4 });
		});
	});
}

describe('PR #1014 review fixes', () => {
	it('review 6: a field stepped away and back is not in the Save\'s draft', () => {
		layout.current = false;
		const t = show(scaleShot());
		step('Increase');
		step('Decrease');
		star(5);
		save(t, false);
		expect(t.onSaveEdits).toHaveBeenCalledOnce();
		const [, draft, base] = t.onSaveEdits.mock.calls[0];
		expect(draft).toEqual({ rating: 5 });
		expect(base.id).toBe('shot:a');
	});

	it('review 6: a Save refused over a newer value keeps the draft for a second Save', () => {
		layout.current = false;
		const t = show(scaleShot());
		const onSaveEdits = t.onSaveEdits;
		step('Increase');
		const newer = scaleShot();
		newer.metadata = { ...newer.metadata, dose: 19 };
		onSaveEdits.mockReturnValueOnce({ kind: 'conflict', fields: ['dose'], row: newer, message: 'Not saved' });
		save(t, false);
		expect(onSaveEdits).toHaveBeenCalledOnce();
		expect(t.onUnsavedChange).toHaveBeenLastCalledWith(true, 'shot:a', true);
		save(t, false);
		expect(onSaveEdits).toHaveBeenCalledTimes(2);
		const [, draft, base] = onSaveEdits.mock.calls[1];
		expect(draft.dose).toBeCloseTo(18.2, 5);
		expect(base.metadata.dose).toBe(19);
	});

	it('review 11: a refused Save keeps the draft', () => {
		layout.current = true;
		const t = show(scaleShot());
		star(4);
		t.onSaveEdits.mockReturnValueOnce({ kind: 'refused', message: 'Fix the date before saving.' });
		save(t, true);
		expect(t.onUnsavedChange).toHaveBeenLastCalledWith(true, 'shot:a', true);
		save(t, true);
		expect(t.onSaveEdits).toHaveBeenCalledTimes(2);
		expect(t.onSaveEdits.mock.calls[1][1]).toMatchObject({ rating: 4 });
	});

	for (const phone of [true, false]) {
		it(`review 11: a refused brew date turns Save off and keeps the draft (${phone ? 'phone' : 'wide'})`, () => {
			layout.current = phone;
			const t = show(
				shotOf({ brewMethod: 'v60', metadata: { dose: 15, waterG: 250, rating: 0 } } as Partial<StoredShot>)
			);
			const date = document.querySelector<HTMLInputElement>('input[type="datetime-local"]')!;
			// A good earlier date, then a refused one in the field.
			date.value = '2026-09-01T08:00';
			date.dispatchEvent(new Event('change', { bubbles: true }));
			flushSync();
			star(4);
			expect(t.onUnsavedChange).toHaveBeenLastCalledWith(true, 'shot:a', true);
			date.value = '2099-01-01T08:00';
			date.dispatchEvent(new Event('change', { bubbles: true }));
			flushSync();
			expect(t.onUnsavedChange).toHaveBeenLastCalledWith(true, 'shot:a', false);
			if (!phone) expect(headerSave()!.disabled).toBe(true);
			t.detail.saveEdits();
			flushSync();
			expect(t.onSaveEdits).not.toHaveBeenCalled();
			expect(t.onUnsavedChange).toHaveBeenLastCalledWith(true, 'shot:a', false);
			// Corrected: Save is back, with the edits kept.
			date.value = '2026-09-02T08:00';
			date.dispatchEvent(new Event('change', { bubbles: true }));
			flushSync();
			expect(t.onUnsavedChange).toHaveBeenLastCalledWith(true, 'shot:a', true);
			save(t, phone);
			expect(t.onSaveEdits.mock.calls[0][1]).toMatchObject({ rating: 4 });
		});
	}
});

/** Delete from this device: the ⋮ sheet on the phone, the Delete button wide. */
async function deleteFromMenu(phone: boolean): Promise<void> {
	if (phone) {
		[...document.querySelectorAll<HTMLButtonElement>('button')]
			.find((b) => b.textContent?.includes('Delete shot'))!
			.click();
	} else {
		byText('Delete')!.click();
	}
	await new Promise((r) => setTimeout(r, 0));
	flushSync();
}

async function startFromShot(phone: boolean): Promise<void> {
	byText(phone ? 'Start from shot' : 'Start from this shot')!.click();
	await new Promise((r) => setTimeout(r, 0));
	flushSync();
}
