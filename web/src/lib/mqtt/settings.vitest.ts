/**
 * `#lib/mqtt/settings.vitest` — settings writes are field-level (#1295
 * review): a tab that saves one field never puts back a field another tab
 * changed, so commands turned off anywhere stay off. And they fail closed:
 * what was turned off stays off when the save fails.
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

	/** Another tab saved `record`. */
	function otherTabSaved(record: unknown): void {
		localStorage.setItem(MQTT_SETTINGS_KEY, JSON.stringify(record));
		window.dispatchEvent(new StorageEvent('storage', { key: MQTT_SETTINGS_KEY }));
	}

	it("never writes back a field another tab changed", () => {
		const a = new MqttSettingsStore();
		a.update({ enabled: true, url: 'ws://192.168.1.10:1884' });
		a.update({ publish: { commands: true } });
		// Tab B loaded the record with commands on.
		const b = new MqttSettingsStore();
		expect(b.current.publish.commands).toBe(true);
		// Tab A turns commands off; B hasn't heard yet and saves another field.
		a.update({ publish: { commands: false } });
		b.update({ publish: { live: false } });
		const stored = JSON.parse(localStorage.getItem(MQTT_SETTINGS_KEY)!) as { publish: { commands: boolean; live: boolean } };
		expect(stored.publish).toMatchObject({ commands: false, live: false });
		expect(b.current.publish.commands).toBe(false);
	});

	it('keeps MQTT and commands off after a failed save, until turned on again (#1295 review)', () => {
		const s = new MqttSettingsStore();
		s.update({ enabled: true, url: 'ws://192.168.1.10:1884' });
		s.update({ publish: { commands: true } });
		const old = JSON.parse(localStorage.getItem(MQTT_SETTINGS_KEY)!) as unknown;
		const disk = fullDisk();
		s.update({ publish: { commands: false } });
		s.update({ enabled: false });
		expect(s.current).toMatchObject({ enabled: false, publish: { commands: false } });
		// The record still says on: another failed edit reads it again.
		s.update({ publish: { live: true } });
		expect(s.current).toMatchObject({ enabled: false, publish: { commands: false } });
		disk.mockRestore();
		// Another tab saves a field over the old record.
		otherTabSaved(old);
		expect(s.current).toMatchObject({ enabled: false, publish: { commands: false } });
		// The next save that lands writes the off down.
		s.update({ publish: { live: false } });
		expect(JSON.parse(localStorage.getItem(MQTT_SETTINGS_KEY)!)).toMatchObject({ enabled: false, publish: { commands: false } });
		// Saved, so another tab's later choice counts again.
		otherTabSaved(old);
		expect(s.current).toMatchObject({ enabled: true, publish: { commands: true } });
	});

	it('turns commands off for another broker, and holds that through a failed save (#827)', () => {
		const s = new MqttSettingsStore();
		s.update({ url: 'ws://broker.local:1884' });
		s.update({ publish: { commands: true } });
		const old = JSON.parse(localStorage.getItem(MQTT_SETTINGS_KEY)!) as unknown;
		// The same broker, encrypted from now on: still allowed.
		s.update({ url: 'wss://broker.local:8884' });
		expect(s.current.publish.commands).toBe(true);
		const disk = fullDisk();
		s.update({ url: 'ws://other.local:1884' });
		expect(s.current.publish.commands).toBe(false);
		disk.mockRestore();
		otherTabSaved(old);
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
		const old = JSON.parse(localStorage.getItem(MQTT_SETTINGS_KEY)!) as unknown;
		const disk = fullDisk();
		s.update({ enabled: false, publish: { commands: false } });
		s.update({ enabled: true });
		expect(s.current).toMatchObject({ enabled: true, publish: { commands: false } });
		disk.mockRestore();
		otherTabSaved(old);
		expect(s.current).toMatchObject({ enabled: true, publish: { commands: false } });
		s.update({ publish: { commands: true } });
		expect(s.current.publish.commands).toBe(true);
	});
});
