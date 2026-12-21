/**
 * `#lib/mqtt/settings.vitest` — settings writes are field-level (#1295
 * review): a tab that saves one field never puts back a field another tab
 * changed, so commands turned off anywhere stay off.
 */
import { beforeEach, describe, expect, it } from 'vitest';
import { MQTT_SETTINGS_KEY, MqttSettingsStore } from './settings.svelte.ts';

describe('MqttSettingsStore', () => {
	beforeEach(() => localStorage.clear());

	it("never writes back a field another tab changed", () => {
		const a = new MqttSettingsStore();
		a.update({ enabled: true, url: 'ws://192.168.1.10:1884', publish: { commands: true } });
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
});
