/**
 * History › a shot › "Load profile only" during a shot is refused with the
 * lock's note, as Brew's picker is (#650); with nothing running it loads.
 */
import '#lib/testing/dom-stubs.js';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import type { StoredShot } from '#lib/history/index.js';
import type { CremaApp } from '#lib/state/index.js';
import { getProfileStore } from '#lib/profiles/index.js';
import { getCremaUiState } from '#lib/state/ui-state.svelte.js';
import { dismissToast, getToasts } from '#lib/components/shared/toast.svelte.js';
import ShotDetail from './ShotDetail.svelte';
import WithAppContext from '#lib/testing/WithAppContext.svelte';

vi.mock('#lib/shell/phone.svelte.js', () => ({ phoneLayout: { current: true } }));
Element.prototype.animate = vi.fn(() => ({ cancel: vi.fn(), finish: vi.fn() }) as unknown as Animation);

describe('ShotDetail › Load profile only under the pick lock (#650)', () => {
	let host: ReturnType<typeof mount> | null = null;
	let before: string;
	let target: { id: string; name: string };
	const app = { setDesiredProfile: vi.fn(async () => {}) };

	beforeEach(async () => {
		const store = getProfileStore();
		await store.ensureLoaded();
		const builtins = store.all.filter((p) => p.source === 'builtin');
		before = builtins[0].id;
		target = builtins[1];
		store.setActive(before);
		app.setDesiredProfile.mockClear();
	});

	afterEach(() => {
		if (host) unmount(host);
		host = null;
		document.body.innerHTML = '';
		getCremaUiState().patch({ shotInProgress: false });
		for (const t of getToasts()) dismissToast(t.id);
	});

	function tapLoadProfileOnly(): void {
		const shot = {
			id: 'shot:a',
			profileName: target.name,
			completedAt: 1_790_000_000_000,
			metadata: { notes: '', rating: 0 },
			record: { duration: 30_000, samples: [] },
			bean: null,
			tags: []
		} as unknown as StoredShot;
		host = mount(WithAppContext, {
			target: document.body,
			props: {
				app: app as unknown as CremaApp,
				component: ShotDetail,
				props: { shot, phoneMenuOpen: true }
			}
		});
		flushSync();
		const item = [...document.querySelectorAll('button')].find((b) => b.textContent?.includes('Load profile only'));
		expect(item, 'the Load profile only action').toBeDefined();
		item!.click();
		flushSync();
	}

	it('mid-shot: refused with the lock\'s note, nothing loaded or sent', () => {
		getCremaUiState().patch({ shotInProgress: true });
		tapLoadProfileOnly();
		expect(getProfileStore().activeId).toBe(before);
		expect(app.setDesiredProfile).not.toHaveBeenCalled();
		expect(getToasts().map((t) => t.message)).toContain('Finish the current shot first');
	});

	it('with nothing running: loads the shot\'s profile', () => {
		tapLoadProfileOnly();
		expect(getProfileStore().activeId).toBe(target.id);
		expect(app.setDesiredProfile).toHaveBeenCalledOnce();
	});
});
