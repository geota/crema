/**
 * The scale's own settings rows: a Bookoo Mini's Display mode, with single
 * weight (id 5) from firmware 1.5.1, and an Ultra's auto-stop per mode.
 */
import '#lib/testing/dom-stubs.js';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import type { ModeInfo, ScaleCapabilities } from '#lib/core/crema-core.js';
import { INITIAL_SNAPSHOT, type UiSnapshot } from '#lib/state/ui-state.svelte.js';
import type { CremaApp } from '#lib/state/index.js';
import ScaleCapabilityRows from './ScaleCapabilityRows.svelte';

let cmp: ReturnType<typeof mount> | null = null;

afterEach(() => {
	if (cmp) unmount(cmp);
	cmp = null;
	document.body.innerHTML = '';
});

const OLDER: ModeInfo[] = [
	{ id: 0, name: 'Flow Rate' },
	{ id: 1, name: 'Timer' },
	{ id: 2, name: 'Auto' }
];

function render(caps: Partial<ScaleCapabilities>, snap: Partial<UiSnapshot> = {}) {
	const current = {
		...INITIAL_SNAPSHOT,
		scaleState: 'ready',
		scaleCapabilities: { modes: [], auto_stop_targets: [], auto_stop_modes: [], ...caps },
		...snap
	} as UiSnapshot;
	const setScaleMode = vi.fn();
	const app = { state: { current }, setScaleMode } as unknown as CremaApp;
	const target = document.body.appendChild(document.createElement('div'));
	cmp = mount(ScaleCapabilityRows, { target, props: { app } });
	flushSync();
	return { target, setScaleMode };
}

describe('ScaleCapabilityRows', () => {
	it('shows single weight as the mode a Mini reports, under the title, and picks another', () => {
		const { target, setScaleMode } = render(
			{ modes: [...OLDER, { id: 5, name: 'Single weight' }] },
			{ scaleActiveMode: 5 }
		);
		const buttons = [...target.querySelectorAll('button')];
		expect(buttons.map((b) => b.textContent)).toEqual(['Flow Rate', 'Timer', 'Auto', 'Single weight']);
		expect(buttons.map((b) => b.getAttribute('aria-pressed'))).toEqual(['false', 'false', 'false', 'true']);
		expect(target.querySelector('.sc-set-row')?.classList.contains('is-stacked')).toBe(true);
		buttons[1].click();
		expect(setScaleMode).toHaveBeenCalledExactlyOnceWith(1);
	});

	it('keeps three modes beside the title', () => {
		const { target } = render({ modes: OLDER }, { scaleActiveMode: 0 });
		expect(target.querySelectorAll('button')).toHaveLength(3);
		expect(target.querySelector('.sc-set-row')?.classList.contains('is-stacked')).toBe(false);
	});

	it("names an Ultra's auto-stop rows as the scale does", () => {
		const { target } = render({
			auto_stop: true,
			auto_stop_targets: [
				{ id: 1, name: 'Flow rate' },
				{ id: 2, name: 'Ratio' }
			],
			auto_stop_modes: [{ id: 0, name: 'Flow stops' }]
		});
		const titles = [...target.querySelectorAll('.sc-set-title')].map((t) => t.textContent);
		expect(titles).toEqual(['Auto-stop · Flow rate mode', 'Auto-stop · Ratio mode']);
	});
});
