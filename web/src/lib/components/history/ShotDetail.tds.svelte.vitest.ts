/** Shot detail's TDS field (#767), wide and phone: what it shows, and when Save runs. */
import '#lib/testing/dom-stubs.js';
import { afterEach, beforeAll, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { initTestWasm } from '#lib/testing/test-init.js';
import type { StoredShot } from '#lib/history/index.js';
import ShotDetail from './ShotDetail.svelte';
import WithAppContext from '#lib/testing/WithAppContext.svelte';

const layout = vi.hoisted(() => ({ current: true }));
vi.mock('#lib/shell/phone.svelte.js', () => ({ phoneLayout: layout }));
vi.mock('#lib/beans/unsaved-guard.js', () => ({
	confirmDiscardChanges: async () => true,
	guardUnsavedChanges: () => ({ release: () => {} })
}));
vi.mock('$app/navigation', () => ({ goto: vi.fn(), beforeNavigate: () => {} }));
Element.prototype.animate = vi.fn(() => ({ cancel: vi.fn(), finish: vi.fn() }) as unknown as Animation);

beforeAll(async () => {
	await initTestWasm();
});

let host: ReturnType<typeof mount> | null = null;
afterEach(() => {
	if (host) unmount(host);
	host = null;
	document.body.innerHTML = '';
});

function show(metadata: Record<string, unknown>, extra: Partial<StoredShot> = {}) {
	const shot = {
		id: 'shot:a',
		profileName: 'Profile',
		completedAt: 1_790_000_000_000,
		metadata: { notes: '', rating: 0, ...metadata },
		record: { duration: 30_000, samples: [] },
		bean: null,
		tags: [],
		...extra
	} as unknown as StoredShot;
	const onUnsavedChange = vi.fn();
	const onSaveEdits = vi.fn();
	let detail: { saveEdits(): void; discardEdits(): void } | undefined;
	host = mount(WithAppContext, {
		target: document.body,
		props: {
			app: null,
			component: ShotDetail,
			props: { shot, onSaveEdits, onUnsavedChange },
			onRef: (r: Record<string, unknown>) => (detail = r as unknown as typeof detail)
		}
	});
	flushSync();
	return { onUnsavedChange, onSaveEdits, detail: detail! };
}

const field = (): HTMLElement => document.querySelector('[data-testid="tds-field"]')!;
const input = (): HTMLInputElement => field().querySelector('input')!;
const says = (): string => field().querySelector('.hi-tds-says')!.textContent!.trim().replace(/\s+/g, ' ');
const type = (text: string): void => {
	input().value = text;
	input().dispatchEvent(new Event('input', { bubbles: true }));
	flushSync();
};

describe.each([
	['phone', true],
	['wide', false]
])('the TDS field, %s', (_name, phone) => {
	it('is empty and says nothing until typed; then the extraction, and Save', () => {
		layout.current = phone;
		const t = show({ dose: 18, yieldOut: 38.2 });
		expect([input().value, says()]).toEqual(['', '']);
		type('9,35');
		expect(input().value).toBe('9,35');
		expect(says()).toBe('19.8% extracted');
		expect(t.onUnsavedChange).toHaveBeenLastCalledWith(true, 'shot:a', true);
		t.detail.saveEdits();
		expect(t.onSaveEdits.mock.calls[0][1]).toEqual({ tds: '9,35' });
	});

	it('out of range: says so, Save off, and Discard puts the stored one back', () => {
		layout.current = phone;
		const t = show({ dose: 18, yieldOut: 38.2, tds: 9.35, extractionYield: 19.84 });
		expect(input().value).toBe('9.35');
		type('93.5');
		expect(says()).toBe('TDS goes from 0 to 35%.');
		expect(input().getAttribute('aria-invalid')).toBe('true');
		expect(t.onUnsavedChange).toHaveBeenLastCalledWith(true, 'shot:a', false);
		t.detail.saveEdits();
		expect(t.onSaveEdits).not.toHaveBeenCalled();
		t.detail.discardEdits();
		flushSync();
		expect([input().value, says()]).toEqual(['9.35', '19.8% extracted']);
	});

	it('an unlikely extraction warns, and still saves', () => {
		layout.current = phone;
		const t = show({ dose: 18, yieldOut: 38.2 });
		type('0.94');
		expect(says()).toBe('2.0% extracted Very little for a shot. Check the TDS, dose and yield.');
		expect(t.onUnsavedChange).toHaveBeenLastCalledWith(true, 'shot:a', true);
	});

	it('an estimated yield is no yield; a logged brew has the field too', () => {
		layout.current = phone;
		show({ dose: 18 }, { estimatedYield: 37 } as Partial<StoredShot>);
		type('9.35');
		expect(says()).toBe('No extraction: no scale weighed this shot.');
		unmount(host!);
		show({ dose: 15, waterG: 250, tds: 1.35 }, { brewMethod: 'v60' } as Partial<StoredShot>);
		expect(says()).toContain('only the water');
	});
});
