/**
 * Settings › Display shows no Screensaver row until the web saver ships
 * (#616, D3); the stored key stays for backups and restores.
 */
import { afterEach, describe, expect, it } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { getSettingsStore } from '#lib/settings/index.js';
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
		expect(target.textContent).toContain('Screen off after');
		expect(target.textContent).not.toContain('Screensaver');
		expect(getSettingsStore().current).toHaveProperty('screensaver');
	});
});
