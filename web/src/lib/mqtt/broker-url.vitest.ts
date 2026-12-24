/**
 * `#lib/mqtt/broker-url.vitest` — which broker addresses the web may open
 * (#828): `wss://` anywhere, `ws://` only on this network, and never a TCP
 * scheme or an address carrying a username or password.
 */
import { describe, expect, it } from 'vitest';
import { brokerUrlVerdict, isLocalHost, WS_NEEDS_LOCAL } from './broker-url.ts';

function ok(raw: string): { url: string; host: string; secure: boolean } {
	const v = brokerUrlVerdict(raw);
	if (!v.ok) throw new Error(`${raw}: ${v.reason}`);
	return v;
}

function reason(raw: string): string {
	const v = brokerUrlVerdict(raw);
	if (v.ok) throw new Error(`${raw} was allowed`);
	return v.reason;
}

describe('brokerUrlVerdict', () => {
	it('opens ws:// to an address on this network', () => {
		for (const raw of [
			'ws://192.168.1.10:1884',
			'ws://10.0.0.2:1884',
			'ws://172.16.0.1:1884',
			'ws://172.31.255.255:1884',
			'ws://169.254.3.4:1884',
			'ws://100.64.0.1:1884',
			'ws://127.0.0.1:1884',
			'ws://localhost:1884',
			'ws://homeassistant.local:1884',
			'ws://[::1]:1884',
			'ws://[fd12:3456::1]:1884',
			'ws://[fe80::1]:1884'
		]) {
			expect(ok(raw).secure, raw).toBe(false);
		}
	});

	it('refuses ws:// to any other host', () => {
		for (const raw of [
			'ws://example.com:1884',
			'ws://homeassistant:1884',
			'ws://8.8.8.8:1884',
			'ws://172.32.0.1:1884',
			'ws://192.169.1.1:1884',
			'ws://100.128.0.1:1884',
			'ws://[2001:db8::1]:1884',
			'ws://local.example.com:1884',
			'ws://192.168.1.10.example.com:1884'
		]) {
			expect(reason(raw), raw).toBe(WS_NEEDS_LOCAL);
		}
	});

	it('opens wss:// to any host', () => {
		const v = ok('wss://mqtt.example.com');
		expect(v.secure).toBe(true);
		expect(v.host).toBe('mqtt.example.com');
		expect(ok('  wss://box.tail1234.ts.net:8884/mqtt ').url).toBe('wss://box.tail1234.ts.net:8884/mqtt');
	});

	it('says why a TCP scheme cannot work', () => {
		expect(reason('mqtt://192.168.1.10:1883')).toMatch(/^mqtt:\/\/ can't work in a browser/);
		expect(reason('mqtts://broker.example.com:8883')).toMatch(/^mqtts:\/\/ can't work in a browser/);
		expect(reason('tcp://192.168.1.10:1883')).toMatch(/can't work in a browser/);
		expect(reason('https://homeassistant.local:8123')).toBe('Use ws:// or wss://, not https://.');
		expect(reason('192.168.1.10:1884')).toMatch(/^Start the address with ws:\/\//);
		expect(reason('')).toMatch(/^Enter the broker's address/);
	});

	it('keeps credentials out of the address', () => {
		expect(reason('ws://crema-web:secret@192.168.1.10:1884')).toMatch(/Sign-in/);
		expect(reason('wss://user@mqtt.example.com')).toMatch(/Sign-in/);
	});

	it('refuses spaces and hidden characters', () => {
		expect(reason('ws://192.168.1.10:1884/a b')).toMatch(/space or a hidden character/);
		expect(reason('ws://192.168.1.10\u0000:1884')).toMatch(/space or a hidden character/);
	});

	it('drops a fragment', () => {
		expect(ok('ws://192.168.1.10:1884/#x').url).toBe('ws://192.168.1.10:1884/');
	});
});

describe('isLocalHost', () => {
	it('reads hosts as URL writes them', () => {
		expect(isLocalHost('homeassistant.local')).toBe(true);
		expect(isLocalHost('[fc00::1]')).toBe(true);
		expect(isLocalHost('[::]')).toBe(false);
		expect(isLocalHost('1.2.3')).toBe(false);
		expect(isLocalHost('192.168.1.256')).toBe(false);
	});
});
