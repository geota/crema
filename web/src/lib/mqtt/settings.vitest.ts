/**
 * `#lib/mqtt/settings.vitest` — settings fail closed (#1295 review): what
 * was turned off stays off when the save fails.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { MQTT_SETTINGS_KEY, MqttSettingsStore } from './settings.svelte.ts';

describe('MqttSettingsStore', () => {
	beforeEach(() => localStorage.clear());
	afterEach(() => vi.restoreAllMocks());

	/** Saves fail from now on (a full disk), until restored. */
	function fullDisk() {
		return vi.spyOn(localStorage, 'setItem').mockImplementation(() => {
			throw new DOMException('full', 'QuotaExceededError');
		});
	}

	it('keeps MQTT and commands off after a failed save, until turned on again (#1295 review)', () => {
		const s = new MqttSettingsStore();
		s.update({ enabled: true, url: 'ws://192.168.1.10:1884' });
		s.update({ publish: { commands: true } });
		const disk = fullDisk();
		s.update({ publish: { commands: false } });
		s.update({ enabled: false });
		expect(s.current).toMatchObject({ enabled: false, publish: { commands: false } });
		// The record still says on: another failed edit reads it again.
		s.update({ publish: { live: true } });
		expect(s.current).toMatchObject({ enabled: false, publish: { commands: false } });
		disk.mockRestore();
		// The next save that lands writes the off down.
		s.update({ publish: { live: false } });
		expect(JSON.parse(localStorage.getItem(MQTT_SETTINGS_KEY)!)).toMatchObject({ enabled: false, publish: { commands: false } });
	});

	it('turns commands off for another broker, and holds that through a failed save (#827)', () => {
		const s = new MqttSettingsStore();
		s.update({ url: 'ws://broker.local:1884' });
		s.update({ publish: { commands: true } });
		// The same broker, encrypted from now on: still allowed.
		s.update({ url: 'wss://broker.local:8884' });
		expect(s.current.publish.commands).toBe(true);
		const disk = fullDisk();
		s.update({ url: 'ws://other.local:1884' });
		expect(s.current.publish.commands).toBe(false);
		disk.mockRestore();
		// Another field's save reads the old record again.
		s.update({ publish: { live: false } });
		expect(s.current.publish.commands).toBe(false);
	});

	it('takes another path for another broker, also from ws to wss (#827)', () => {
		const s = new MqttSettingsStore();
		s.update({ url: 'ws://broker.local:1884/one' });
		s.update({ publish: { commands: true } });
		s.update({ url: 'wss://broker.local:8884/two' });
		expect(s.current.publish.commands).toBe(false);
	});

	it('turns each back on only when the user does (#1295 review)', () => {
		const s = new MqttSettingsStore();
		s.update({ enabled: true, publish: { commands: true } });
		const disk = fullDisk();
		s.update({ enabled: false, publish: { commands: false } });
		s.update({ enabled: true });
		expect(s.current).toMatchObject({ enabled: true, publish: { commands: false } });
		disk.mockRestore();
		// Another field's save reads the old record again.
		s.update({ publish: { live: false } });
		expect(s.current).toMatchObject({ enabled: true, publish: { commands: false } });
		s.update({ publish: { commands: true } });
		expect(s.current.publish.commands).toBe(true);
	});
});
