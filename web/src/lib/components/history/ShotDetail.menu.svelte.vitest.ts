/**
 * History › a shot's menu lists only actions that work (#642): no "Save as
 * profile" until a core deriver ships it on both shells.
 */
import '#lib/testing/dom-stubs.js';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import type { StoredShot } from '#lib/history/index.js';
import type { CremaApp } from '#lib/state/index.js';
import ShotDetail from './ShotDetail.svelte';
import WithAppContext from '#lib/testing/WithAppContext.svelte';

vi.mock('#lib/shell/phone.svelte.js', () => ({ phoneLayout: { current: true } }));
Element.prototype.animate = vi.fn(() => ({ cancel: vi.fn(), finish: vi.fn() }) as unknown as Animation);

describe('ShotDetail › menu (#642)', () => {
	let host: ReturnType<typeof mount> | null = null;

	afterEach(() => {
		if (host) unmount(host);
		host = null;
		document.body.innerHTML = '';
	});

	it('offers no "Save as profile"', () => {
		const shot = {
			id: 'shot:a',
			profileName: 'Default',
			completedAt: 1_790_000_000_000,
			metadata: { notes: '', rating: 0 },
			record: { duration: 30_000, samples: [] },
			bean: null,
			tags: []
		} as unknown as StoredShot;
		host = mount(WithAppContext, {
			target: document.body,
			props: { app: {} as unknown as CremaApp, component: ShotDetail, props: { shot, phoneMenuOpen: true } }
		});
		flushSync();
		const labels = [...document.querySelectorAll('button')].map((b) => b.textContent ?? '');
		expect(labels.some((l) => l.includes('Load profile only')), 'the menu rendered').toBe(true);
		expect(labels.some((l) => l.includes('Save as profile'))).toBe(false);
	});

	it('offers Update … from this only for a row whose recipe can be updated (#863)', () => {
		const shot = { id: 'shot:a', profileName: 'Default', completedAt: 1_790_000_000_000, metadata: {}, record: { duration: 30_000, samples: [] } };
		const open = vi.fn<() => void>();
		const button = (updateRecipe: unknown): HTMLButtonElement | null => {
			if (host) unmount(host);
			host = mount(WithAppContext, {
				target: document.body,
				props: { app: {} as unknown as CremaApp, component: ShotDetail, props: { shot, updateRecipe } }
			});
			flushSync();
			return document.querySelector('[data-testid="update-recipe-btn"]');
		};
		expect(button(null)).toBeNull();
		const b = button({ name: 'Flat white', open })!;
		expect(b.getAttribute('aria-label')).toBe('Update Flat white from this');
		b.click();
		expect(open).toHaveBeenCalledOnce();
	});
});
