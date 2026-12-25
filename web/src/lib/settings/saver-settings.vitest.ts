/**
 * "Screensaver after" and "Wake machine with screensaver" (SS3, #841):
 * device-local web settings, Android's `screensaverAfterMin` and
 * `wakeMachineWithSaver`. The old `screensaver` switch carries over: off
 * stays off.
 */
import { afterEach, describe, expect, it } from 'vitest';
import { SettingsStore, settingsPlatformExtras, settingsToCommon } from './store.svelte';

afterEach(() => localStorage.clear());

describe('the saver settings', () => {
	it('default to a saver after 30 min that may wake the machine', () => {
		const s = new SettingsStore().current;
		expect(s.screensaverAfterMin).toBe(30);
		expect(s.wakeMachineWithSaver).toBe(true);
		expect(settingsToCommon(s)).not.toHaveProperty('screensaverAfterMin');
		expect(settingsPlatformExtras(s)).toMatchObject({ screensaverAfterMin: 30, wakeMachineWithSaver: true });
	});

	it('keep a choice, and read anything else as the default', () => {
		const store = new SettingsStore();
		store.set('screensaverAfterMin', 0);
		store.set('wakeMachineWithSaver', false);
		const again = new SettingsStore().current;
		expect(again.screensaverAfterMin).toBe(0);
		expect(again.wakeMachineWithSaver).toBe(false);
		for (const bad of [-1, 1.5, '10', null, 2147483648]) {
			localStorage.setItem('crema.settings.v1', JSON.stringify({ common: {}, screensaverAfterMin: bad, wakeMachineWithSaver: 'no' }));
			const s = new SettingsStore().current;
			expect(s.screensaverAfterMin, String(bad)).toBe(30);
			expect(s.wakeMachineWithSaver).toBe(true);
		}
	});

	it('carry the old switch over: off is Never, on is the default', () => {
		localStorage.setItem('crema.settings.v1', JSON.stringify({ common: {}, screensaver: false }));
		expect(new SettingsStore().current.screensaverAfterMin).toBe(0);
		localStorage.setItem('crema.settings.v1', JSON.stringify({ common: {}, screensaver: true }));
		expect(new SettingsStore().current.screensaverAfterMin).toBe(30);
		localStorage.setItem('crema.settings.v1', JSON.stringify({ common: {}, screensaver: false, screensaverAfterMin: 12 }));
		expect(new SettingsStore().current.screensaverAfterMin).toBe(12);
	});
});
