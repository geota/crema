/**
 * Shot detail keeps to the shot it was mounted for: the selection can move
 * on (Back, a filter, a rotation) while its edits wait in the draft, and the
 * one Save (X43) still names the first shot. Nothing is written as a field
 * leaves the page: only Save writes.
 */
import '#lib/testing/dom-stubs.js';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import type { StoredShot } from '#lib/history/index.js';
import ShotDetail from './ShotDetail.svelte';
import WithAppContext from '#lib/testing/WithAppContext.svelte';

vi.mock('#lib/shell/phone.svelte.js', () => ({ phoneLayout: { current: true } }));
Element.prototype.animate = vi.fn(
	() => ({ cancel: vi.fn(), finish: vi.fn() }) as unknown as Animation
);

const shotOf = (id: string, notes: string): StoredShot =>
	({
		id,
		profileName: `Profile ${id}`,
		completedAt: 1_790_000_000_000,
		metadata: { notes, rating: 0 },
		record: { duration: 30_000, samples: [] },
		bean: null,
		tags: []
	}) as unknown as StoredShot;

describe('ShotDetail keeps to the shot it was mounted for', () => {
	const A = shotOf('shot:a', 'A notes');
	const B = shotOf('shot:b', 'B notes');
	let host: ReturnType<typeof mount> | null = null;

	afterEach(() => {
		if (host) unmount(host);
		host = null;
		document.body.innerHTML = '';
	});

	/** The detail's exports, as the page's `bind:this` holds them: its top bar Save calls `saveEdits`. */
	let detail: { saveEdits(): void } | undefined;

	function show() {
		let shot = $state<StoredShot | null>(A);
		let menuOpen = $state(false);
		const calls = { onSaveEdits: vi.fn(), onUnsavedChange: vi.fn() };
		host = mount(WithAppContext, {
			target: document.body,
			props: {
				app: null,
				component: ShotDetail,
				props: {
					get shot() {
						return shot;
					},
					get phoneMenuOpen() {
						return menuOpen;
					},
					set phoneMenuOpen(v: boolean) {
						menuOpen = v;
					},
					...calls
				},
				onRef: (r: Record<string, unknown>) => (detail = r as unknown as { saveEdits(): void })
			}
		});
		flushSync();
		const field = (label: string): HTMLTextAreaElement => {
			const found = [...document.querySelectorAll('.pshot-field')].find((f) =>
				f.textContent?.includes(label)
			);
			return found!.querySelector('textarea')!;
		};
		return {
			calls,
			field,
			moveTo(next: StoredShot | null): void {
				shot = next;
				flushSync();
			},
			isMenuOpen: () => menuOpen,
			openMenu(): void {
				menuOpen = true;
				flushSync();
			}
		};
	}
	function type(el: HTMLTextAreaElement | HTMLInputElement, value: string): void {
		el.value = value;
		el.dispatchEvent(new Event('input', { bubbles: true }));
	}
	const change = (el: Element): boolean => el.dispatchEvent(new Event('change', { bubbles: true }));

	/** The phone's Save: the page's top bar calls the detail's `saveEdits`. */
	const save = (): void => {
		detail!.saveEdits();
		flushSync();
	};

	it.each([
		['Tasting notes', 'notes'],
		['Next time', 'nextPlan']
	] as const)('%s: typed text is unsaved at once, and Save after the selection moved names the first shot', (label, key) => {
		const { calls, field, moveTo } = show();
		type(field(label), 'typed on A');
		flushSync();
		expect(calls.onUnsavedChange).toHaveBeenLastCalledWith(true, 'shot:a', true);
		expect(calls.onSaveEdits).not.toHaveBeenCalled();
		moveTo(B);
		save();
		expect(calls.onSaveEdits).toHaveBeenCalledOnce();
		expect(calls.onSaveEdits.mock.calls[0][0]).toBe('shot:a');
		expect(calls.onSaveEdits.mock.calls[0][1]).toEqual({ [key]: 'typed on A' });
	});

	it('leaving with typed text writes nothing (only Save writes)', async () => {
		const { calls, field } = show();
		type(field('Tasting notes'), 'typed on A');
		change(field('Tasting notes'));
		unmount(host!);
		host = null;
		await Promise.resolve();
		expect(calls.onSaveEdits).not.toHaveBeenCalled();
		expect(calls.onUnsavedChange).toHaveBeenLastCalledWith(false, 'shot:a', false);
	});

	it('typed text survives a store update under it', () => {
		const { field, moveTo } = show();
		const el = field('Tasting notes');
		type(el, 'VALUE-X');
		flushSync();
		moveTo(shotOf('shot:a', 'VALUE-Y'));
		expect(el.value).toBe('VALUE-X');
	});

	it('barista, grinder model, a star and a privacy chip all go in one Save, for the first shot', () => {
		const { calls, moveTo } = show();
		const barista = document.querySelector<HTMLInputElement>('.hi-person input')!;
		const grinder = document.querySelector<HTMLInputElement>('.hi-grinder input')!;
		type(barista, 'Ada');
		type(grinder, 'Niche');
		moveTo(B);
		document.querySelector<HTMLButtonElement>('[role="radio"]')!.click();
		document.querySelector<HTMLButtonElement>('.hi-privacy-chip')!.click();
		flushSync();
		save();
		expect(calls.onSaveEdits).toHaveBeenCalledOnce();
		const [id, draft] = calls.onSaveEdits.mock.calls[0];
		expect(id).toBe('shot:a');
		expect(draft).toMatchObject({ barista: 'Ada', grinderModel: 'Niche', rating: 1, privacy: 'public' });
	});

	it('stays on the first shot on screen once the selection moved', () => {
		const { moveTo } = show();
		moveTo(B);
		expect(document.querySelector('.pshot-strip-title')?.textContent).toBe('Profile shot:a');
	});

	it('shuts the ⋮ sheet with the screen, so the next shot does not open on it', async () => {
		const { openMenu, isMenuOpen } = show();
		openMenu();
		expect(isMenuOpen()).toBe(true);
		unmount(host!);
		host = null;
		await Promise.resolve();
		flushSync();
		expect(isMenuOpen()).toBe(false);
	});
});
