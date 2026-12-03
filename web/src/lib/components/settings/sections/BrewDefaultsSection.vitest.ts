/**
 * The "Steam eco mode" row says what eco mode does (#655): after the core's
 * eco delay without steaming the idle steam heater drops to the core's eco
 * temperature, in the user's unit. The old text described a lower-flow steam
 * profile eco mode never ran.
 */

import { afterEach, beforeAll, describe, expect, it } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { initTestWasm } from '#lib/testing/test-init.js';
import { getSettingsStore } from '#lib/settings/index.js';
import BrewDefaultsSection from './BrewDefaultsSection.svelte';

describe('BrewDefaultsSection steam eco text', () => {
	let component: ReturnType<typeof mount> | null = null;

	beforeAll(async () => {
		await initTestWasm();
	});

	afterEach(() => {
		if (component) unmount(component);
		component = null;
		document.body.innerHTML = '';
	});

	function ecoSub(): string {
		const target = document.body.appendChild(document.createElement('div'));
		component = mount(BrewDefaultsSection, { target });
		flushSync();
		const row = [...target.querySelectorAll('.st-row')].find(
			(r) => r.querySelector('.st-row-title')?.textContent?.trim() === 'Steam eco mode'
		);
		const sub = row?.querySelector('.st-row-sub')?.textContent?.trim() ?? '';
		unmount(component);
		component = null;
		document.body.innerHTML = '';
		return sub;
	}

	it('describes the idle heater drop in °C and in °F', () => {
		getSettingsStore().set('tempUnit', 'C');
		expect(ecoSub()).toBe(
			'After 10 minutes without steaming, the steam heater idles at 136 °C to save power. ' +
				'Steaming or using Crema brings it back to your steam temperature.'
		);
		getSettingsStore().set('tempUnit', 'F');
		expect(ecoSub()).toContain('idles at 277 °F to save power');
	});
});
