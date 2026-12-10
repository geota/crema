/**
 * Settings › Display shows no Screensaver row until the web saver ships
 * (#616, D3); the stored key stays for backups and restores. "Keep screen
 * awake" (X41, amended) replaces "Screen off after".
 */
import { afterEach, describe, expect, it } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { getSettingsStore } from '#lib/settings/index.js';
import { KeepAwakeMode } from '#lib/core/crema-core.js';
import { wakeLockSupported } from '#lib/shell/wake-lock.js';
import DisplaySection from './DisplaySection.svelte';

describe('DisplaySection (#616)', () => {
	let component: ReturnType<typeof mount> | null = null;

	afterEach(() => {
		if (component) unmount(component);
		component = null;
		document.body.innerHTML = '';
	});

	it('renders no Screensaver row, and keeps the stored key', () => {
		const target = document.createElement('div');
		document.body.appendChild(target);
		component = mount(DisplaySection, { target, props: {} });
		flushSync();
		expect(target.textContent).toContain('Keep screen on during brewing');
		expect(target.textContent).toContain('Keep screen awake');
		expect(target.textContent).not.toContain('Screen off');
		expect(target.textContent).not.toContain('Screensaver');
		expect(getSettingsStore().current).toHaveProperty('screensaver');
	});

	it('offers the Keep screen awake choices without the saver one, and says what follows', () => {
		const settings = getSettingsStore();
		const before = settings.current.keepScreenAwake;
		const target = document.createElement('div');
		document.body.appendChild(target);
		try {
			settings.set('keepScreenAwake', { mode: KeepAwakeMode.Minutes, minutes: 45 });
			component = mount(DisplaySection, { target, props: {} });
			flushSync();
			const row = [...target.querySelectorAll('select')].find((s) => [...s.options].some((o) => o.text === 'Always'));
			expect([...row!.options].map((o) => o.text)).toEqual([
				'For 5 min', 'For 10 min', 'For 30 min', 'For 45 min', 'Always', 'No, use device setting'
			]);
			expect(row!.value).toBe('min:45');
			expect(target.textContent).not.toContain('Until the screensaver starts');
			if (wakeLockSupported) {
				expect(target.textContent).toContain('for 45 min after you last use it, while this tab is open');
			}
			row!.value = 'always';
			row!.dispatchEvent(new Event('change', { bubbles: true }));
			flushSync();
			// A custom time survives switching away.
			expect(settings.current.keepScreenAwake).toEqual({ mode: 'always', minutes: 45 });
		} finally {
			settings.set('keepScreenAwake', before);
		}
	});
});
