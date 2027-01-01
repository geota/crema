/**
 * Settings › Display: the Screensaver group (SS3, #841) and "Keep screen
 * awake" (X41, amended), which replaces "Screen off after".
 */
import { afterEach, describe, expect, it } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { getSettingsStore } from '#lib/settings/index.js';
import { GraphBehind, KeepAwakeMode } from '#lib/core/crema-core.js';
import { wakeLockSupported } from '#lib/shell/wake-lock.js';
import DisplaySection from './DisplaySection.svelte';

describe('DisplaySection (#616, #841)', () => {
	let component: ReturnType<typeof mount> | null = null;

	afterEach(() => {
		if (component) unmount(component);
		component = null;
		document.body.innerHTML = '';
	});

	it('renders the Screensaver group with its rows (#841)', () => {
		const target = document.createElement('div');
		document.body.appendChild(target);
		component = mount(DisplaySection, { target, props: {} });
		flushSync();
		for (const title of ['Keep screen on during brewing', 'Keep screen awake', 'Screensaver after', 'Wake machine with screensaver', 'Background', 'Night hours', 'Clock', 'Machine', 'Beans', 'Last shot']) {
			expect(target.textContent, title).toContain(title);
		}
		expect(target.textContent).not.toContain('Screen off');
		expect(getSettingsStore().current).not.toHaveProperty('screensaver');
		expect(getSettingsStore().current.screensaverAfterMin).toBe(30);
	});

	it('sets what is behind the graph, Nothing at first', () => {
		const target = document.body.appendChild(document.createElement('div'));
		component = mount(DisplaySection, { target, props: {} });
		flushSync();
		expect(getSettingsStore().current.graphBehind).toBe(GraphBehind.Off);
		for (const [label, value] of [['Shot to match', GraphBehind.Marked], ['Last shot', GraphBehind.Last], ['Nothing', GraphBehind.Off]] as const) {
			[...target.querySelectorAll('button')].find((b) => b.textContent?.trim() === label)!.click();
			expect(getSettingsStore().current.graphBehind).toBe(value);
		}
	});

	it('offers the Keep screen awake choices, none ending before the saver, and says what follows', () => {
		const settings = getSettingsStore();
		const before = settings.current.keepScreenAwake;
		const saverBefore = settings.current.screensaverAfterMin;
		const target = document.createElement('div');
		document.body.appendChild(target);
		try {
			settings.set('screensaverAfterMin', 0);
			settings.set('keepScreenAwake', { mode: KeepAwakeMode.Minutes, minutes: 45 });
			component = mount(DisplaySection, { target, props: {} });
			flushSync();
			const row = () => [...target.querySelectorAll('select')].find((s) => [...s.options].some((o) => o.text === 'Always'))!;
			expect([...row().options].map((o) => o.text)).toEqual([
				'Until the screensaver starts', 'For 5 min', 'For 10 min', 'For 30 min', 'For 45 min', 'Always', 'No, use device setting'
			]);
			expect(row().value).toBe('min:45');
			if (wakeLockSupported) {
				expect(target.textContent).toContain('for 45 min after you last use it, while this tab is open');
			}
			// A saver after 10 min: the shorter presets go.
			settings.set('screensaverAfterMin', 10);
			flushSync();
			expect([...row().options].map((o) => o.text)).toEqual([
				'Until the screensaver starts', 'For 10 min', 'For 30 min', 'For 45 min', 'Always', 'No, use device setting'
			]);
			row().value = 'always';
			row().dispatchEvent(new Event('change', { bubbles: true }));
			flushSync();
			// A custom time survives switching away.
			expect(settings.current.keepScreenAwake).toEqual({ mode: 'always', minutes: 45 });
			row().value = 'untilSaver';
			row().dispatchEvent(new Event('change', { bubbles: true }));
			flushSync();
			expect(settings.current.keepScreenAwake).toEqual({ mode: 'untilSaver', minutes: 45 });
			if (wakeLockSupported) expect(target.textContent).toContain('until the screensaver starts, while this tab is open');
		} finally {
			settings.set('keepScreenAwake', before);
			settings.set('screensaverAfterMin', saverBefore);
		}
	});
});
