/**
 * `#lib/mqtt/status-line.vitest` — the Home automation hero's lines (#828):
 * connected with the entity count and last command, the spec's failure lines,
 * and a retry countdown that moves.
 */
import { describe, expect, it } from 'vitest';
import { brokerLabel, mqttStatusLine } from './status-line.ts';

const URL = 'ws://192.168.1.10:1884';

describe('mqttStatusLine', () => {
	it('names the broker, entities and last command once connected', () => {
		const at = new Date(2026, 11, 20, 6, 30).getTime();
		const line = mqttStatusLine({ kind: 'connected', entities: 25 }, null, URL, { text: 'power ON', atMs: at, refused: false }, true, at);
		expect(line.tone).toBe('ok');
		expect(line.title).toBe('Connected to 192.168.1.10:1884');
		expect(line.detail).toContain('25 entities in Home Assistant');
		expect(line.detail).toContain('power ON');
	});

	it('says TLS for wss://', () => {
		expect(brokerLabel('wss://broker.example.net:8884')).toBe('broker.example.net:8884 · TLS');
		expect(brokerLabel('mqtt://192.168.1.10')).toBeNull();
	});

	it('counts the retry down', () => {
		const status = { kind: 'retrying', reason: 'unreachable', inS: 30, atMs: 100_000 } as const;
		expect(mqttStatusLine(status, null, URL, null, true, 70_000).title).toBe('Can’t reach 192.168.1.10:1884 · retrying in 30 s');
		expect(mqttStatusLine(status, null, URL, null, true, 90_500).title).toBe('Can’t reach 192.168.1.10:1884 · retrying in 10 s');
		expect(mqttStatusLine(status, null, URL, null, true, 200_000).title).toContain('retrying in 0 s');
	});

	it('gives the spec’s sign-in and blocked lines', () => {
		const wrong = mqttStatusLine({ kind: 'retrying', reason: 'wrongPassword', inS: 2, atMs: 0 }, null, URL, null, true, 0);
		expect(wrong.title).toBe('Wrong username or password: check it was pasted into the broker');
		const blocked = mqttStatusLine({ kind: 'retrying', reason: 'blocked', inS: 2, atMs: 0 }, null, URL, null, true, 0);
		expect(blocked.detail).toBe('Allow it from the site settings next to the address bar.');
	});

	it('says what it waits for, and nothing while off', () => {
		expect(mqttStatusLine({ kind: 'off' }, null, URL, null, false, 0)).toEqual({ title: 'Not connected', detail: null, tone: 'idle' });
		expect(mqttStatusLine({ kind: 'off' }, 'de1', URL, null, true, 0).title).toBe('Waiting for the DE1');
		expect(mqttStatusLine({ kind: 'off' }, 'takenOver', URL, null, true, 0)).toEqual({
			title: 'Another Crema publishes this DE1',
			detail: 'Connect this device to the DE1 to publish from here.',
			tone: 'idle'
		});
		expect(mqttStatusLine({ kind: 'off' }, 'password', URL, null, true, 0).tone).toBe('bad');
	});
});
