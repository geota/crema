/**
 * Shot detail says a shot was stopped from the scale's button (#700), as the
 * live Last shot card does: the reloaded shot's `stopByScaleButton`.
 */
import '#lib/testing/dom-stubs.js';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import type { StoredShot } from '#lib/history/index.js';
import ShotDetail from './ShotDetail.svelte';
import WithAppContext from '#lib/testing/WithAppContext.svelte';

const { phoneLayout } = vi.hoisted(() => ({ phoneLayout: { current: false } }));
vi.mock('#lib/shell/phone.svelte.js', () => ({ phoneLayout }));
Element.prototype.animate = vi.fn(
	() => ({ cancel: vi.fn(), finish: vi.fn() }) as unknown as Animation
);

const shot = (over: Partial<StoredShot> = {}): StoredShot =>
	({
		formatVersion: 3,
		id: 'shot:stop',
		completedAt: 1_790_000_000_000,
		profileName: 'Profile',
		metadata: { notes: '', rating: 0 },
		record: { duration: 30_000, samples: [] },
		bean: null,
		tags: [],
		...over
	}) as unknown as StoredShot;

describe('a scale-button stop in shot detail', () => {
	let host: ReturnType<typeof mount> | null = null;

	afterEach(() => {
		if (host) unmount(host);
		host = null;
		document.body.innerHTML = '';
	});

	function line(s: StoredShot): string | undefined {
		if (host) unmount(host);
		document.body.innerHTML = '';
		host = mount(WithAppContext, {
			target: document.body,
			props: { app: null, component: ShotDetail, props: { shot: s } }
		});
		flushSync();
		return document.querySelector('[data-testid="scale-stop"]')?.textContent?.trim();
	}

	it.each([false, true])('says so, and nothing for another stop (phone: %s)', (phone) => {
		phoneLayout.current = phone;
		expect(line(shot({ stopByScaleButton: true }))).toBe('Stopped with the scale button');
		expect(line(shot())).toBeUndefined();
	});
});
