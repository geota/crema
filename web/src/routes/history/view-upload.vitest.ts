/** An uploaded shot's links (#601): "View on X" opens the copy, and only a public page is shared. */
import { vi } from 'vitest';
const layout = vi.hoisted(() => ({ current: false }));
vi.mock('#lib/shell/phone.svelte.js', () => ({ phoneLayout: layout }));

import '#lib/testing/dom-stubs.js';
import { afterEach, expect, it } from 'vitest';
import { flushSync, mount, tick, unmount } from 'svelte';
import { page } from '$app/state';
import { getHistoryStore, type StoredShot } from '#lib/history/index.js';
import PhoneTopBar from '#lib/shell/PhoneTopBar.svelte';
import { initTestWasm } from '#lib/testing/test-init.js';
import WithAppContext from '#lib/testing/WithAppContext.svelte';
import HistoryPage from './+page.svelte';

const SHOT = {
	id: 'shot:a',
	profileName: 'Example Profile',
	completedAt: 1_790_000_000_000,
	visualizerId: 'v-1',
	// No serial number, so its Decent copy has no public page.
	decentId: 'd-1',
	metadata: { notes: '', rating: 0, dose: 18, yieldOut: 36 },
	record: { duration: 30_000, samples: [] },
	bean: null,
	tags: []
} as unknown as StoredShot;

let mounted: ReturnType<typeof mount>[] = [];
afterEach(() => {
	for (const c of mounted) unmount(c);
	mounted = [];
	document.body.innerHTML = '';
	vi.restoreAllMocks();
});

async function settle(): Promise<void> {
	for (let i = 0; i < 5; i++) {
		flushSync();
		await tick();
		await new Promise((r) => setTimeout(r, 0));
	}
}

it.each([false, true])('views every copy and shares the public one (phone: %s)', async (phone) => {
	layout.current = phone;
	Element.prototype.animate = vi.fn(() => ({ cancel: vi.fn(), finish: vi.fn() }) as unknown as Animation);
	await initTestWasm();
	getHistoryStore().insertMany([SHOT]);
	history.replaceState(null, '', '/history?shot=shot:a');
	page.url = new URL('http://localhost/history?shot=shot:a');
	page.state = phone ? { historyShot: 'shot:a' } : {};
	const target = document.body.appendChild(document.createElement('main'));
	mounted.push(mount(WithAppContext, { target, props: { app: null, component: HistoryPage } }));
	await settle();
	if (phone) mounted.push(mount(PhoneTopBar, { target, props: { app: null } }));
	await settle();
	const opened = vi.spyOn(window, 'open').mockReturnValue(null);

	const rows = async (): Promise<HTMLElement[]> => {
		if (!document.querySelector('[role="menu"], .psheet'))
			[...document.querySelectorAll<HTMLElement>('button')].find((b) => /^(More|Shot options)/.test(b.getAttribute('aria-label') ?? ''))!.click();
		await settle();
		return [...document.querySelectorAll<HTMLElement>('button')].filter((b) => /(View on|Share.*link)/.test(b.textContent!));
	};
	const titles = (await rows()).map((b) => /View on \w+|Share link|Share \w+ link/.exec(b.textContent!)![0]);
	expect(titles).toEqual(['View on Visualizer', 'View on Decent', 'Share link']);
	(await rows())[0].click();
	expect(opened).toHaveBeenCalledWith('https://visualizer.coffee/shots/v-1', '_blank', 'noopener');
});
