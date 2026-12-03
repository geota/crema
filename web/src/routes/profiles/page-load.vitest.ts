/**
 * Profiles › "Load on Brew" during a shot is refused with the lock's note,
 * as Brew's picker is (#650); with nothing running it loads.
 */
import '#lib/testing/dom-stubs.js';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { flushSync, mount, tick, unmount } from 'svelte';
import { initTestWasm } from '#lib/testing/test-init.js';
import WithAppContext from '#lib/testing/WithAppContext.svelte';
import { getProfileStore } from '#lib/profiles/index.js';
import { getCremaUiState } from '#lib/state/ui-state.svelte.js';
import { dismissToast, getToasts } from '#lib/components/shared/toast.svelte.js';
import ProfilesPage from './+page.svelte';

describe('Profiles › Load on Brew under the pick lock (#650)', () => {
	let component: ReturnType<typeof mount> | null = null;
	let before: string;

	beforeEach(async () => {
		await initTestWasm();
		localStorage.clear();
		const store = getProfileStore();
		await store.ensureLoaded();
		store.clearAllCustom();
		before = store.all[0].id;
		store.setActive(before);
	});

	afterEach(() => {
		if (component) unmount(component);
		component = null;
		document.body.innerHTML = '';
		getCremaUiState().patch({ shotInProgress: false });
		for (const t of getToasts()) dismissToast(t.id);
	});

	/** Tap "Load on Brew" on the first card that offers it. */
	async function tapLoad(): Promise<void> {
		const target = document.createElement('div');
		document.body.appendChild(target);
		component = mount(WithAppContext, { target, props: { app: null, component: ProfilesPage } });
		flushSync();
		await tick();
		const load = [...target.querySelectorAll('button')].find((b) => b.textContent?.trim() === 'Load on Brew');
		expect(load, 'a Load on Brew button').toBeDefined();
		load!.click();
		flushSync();
		await tick();
	}

	it('mid-shot: refused with the lock\'s note, the active profile unchanged', async () => {
		getCremaUiState().patch({ shotInProgress: true });
		await tapLoad();
		expect(getProfileStore().activeId).toBe(before);
		expect(getToasts().map((t) => t.message)).toContain('Finish the current shot first');
	});

	it('with nothing running: loads', async () => {
		await tapLoad();
		expect(getProfileStore().activeId).not.toBe(before);
		expect(getToasts().map((t) => t.message)).not.toContain('Finish the current shot first');
	});
});
