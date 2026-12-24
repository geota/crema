/**
 * Shot detail names the learned retention behind a no-scale estimate (#675,
 * spec §9.6.8): "35.2 g est. · learned from 12 weighed shots", the suffix
 * from the core. With the standard values it is "35.2 g est." as before.
 */
import '#lib/testing/dom-stubs.js';
import { afterEach, beforeAll, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import type { StoredShot } from '#lib/history/index.js';
import { getFlowCalStore, type FlowCalCore } from '#lib/flow-cal/store.svelte.js';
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
		id: 'shot:est',
		completedAt: 1_790_000_000_000,
		profileName: 'Profile',
		metadata: { notes: '', rating: 0 },
		record: { duration: 30_000, samples: [] },
		bean: null,
		tags: [],
		estimatedYield: 35.2,
		...over
	}) as unknown as StoredShot;

const tick = () => new Promise((r) => setTimeout(r, 0));

describe('the estimate model in shot detail', () => {
	let host: ReturnType<typeof mount> | null = null;

	beforeAll(() => {
		getFlowCalStore().bind({
			core: {
				flowCalView: async () => {
					throw new Error('no view');
				},
				retentionView: async () => {
					throw new Error('no view');
				},
				retentionShotSuffix: async (n: number | null) =>
					n == null ? '' : ` · learned from ${n} weighed shots`
			} as unknown as FlowCalCore,
			apply: () => undefined,
			nameOf: (id) => id,
			replaying: () => false,
			scaleConnected: () => false
		});
	});

	afterEach(() => {
		if (host) unmount(host);
		host = null;
		document.body.innerHTML = '';
	});

	async function show(s: StoredShot): Promise<string> {
		host = mount(WithAppContext, {
			target: document.body,
			props: { app: null, component: ShotDetail, props: { shot: s } }
		});
		flushSync();
		await tick();
		flushSync();
		return document.body.textContent ?? '';
	}

	it('names the weighed shots behind a learned estimate', async () => {
		phoneLayout.current = false;
		expect(await show(shot({ estimateModelShots: 12 }))).toContain(
			'35.2 g est. · learned from 12 weighed shots'
		);
	});

	it('shows the plain estimate with the standard values', async () => {
		phoneLayout.current = false;
		const text = await show(shot());
		expect(text).toContain('35.2 g est.');
		expect(text).not.toContain('≈');
		expect(text).not.toContain('learned from');
	});

	it('says it under the phone tiles too', async () => {
		phoneLayout.current = true;
		await show(shot({ estimateModelShots: 12 }));
		expect(document.querySelector('[data-testid="estimate-model"]')?.textContent?.trim()).toBe(
			'35.2 g est. · learned from 12 weighed shots'
		);
		unmount(host!);
		host = null;
		document.body.innerHTML = '';
		await show(shot());
		expect(document.querySelector('[data-testid="estimate-model"]')).toBeNull();
	});
});
