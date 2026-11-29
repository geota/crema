import { describe, expect, it } from 'vitest';
import { decentUploadAppLog, type FetchLike } from './api';
import { appLogBody, appLogResultText, logText } from './applog';

const creds = { email: 'me@example.com', token: 't' };

/** de1app's `applog_upload` body, sent on demand (`plugin.tcl:188-194`). */
describe('Send logs to Decent support', () => {
	it('lays the event log out oldest first, stamped the plugin way', () => {
		const at = new Date(2026, 10, 28, 9, 5, 7, 42).getTime();
		const { text, fromMs } = logText([
			{ id: 2, time: '09:05:08', at: at + 1000, text: 'second' },
			{ id: 1, time: '09:05:07', at, text: 'first' }
		]);
		expect(text).toBe('2026-11-28 09:05:07.042 first\n2026-11-28 09:05:08.042 second\n');
		expect(fromMs).toBe(at);
	});

	it("builds the plugin's body through the core", () => {
		const at = 1_790_000_000_000;
		const body = appLogBody(
			[{ id: 1, time: '09:05:07', at, text: 'Connected' }],
			{ serial: 'SN1', firmware: '1352' },
			'0.13.0',
			at + 60_000
		);
		const v = JSON.parse(body.json);
		expect(Object.keys(v)).toEqual(['app', 'appVersion', 'sn', 'firmwareVersion', 'uploadedAt', 'fromTs', 'toTs', 'log']);
		expect(v).toMatchObject({ app: 'crema', appVersion: '0.13.0', sn: 'SN1', firmwareVersion: '1352', fromTs: 1_790_000_000, toTs: 1_790_000_060 });
		expect(body.lines).toBe(1);
	});

	it('posts plain JSON with Basic auth to applog_upload and reads the reply', async () => {
		let seen: { url: string; init: RequestInit } | null = null;
		const fetchFn: FetchLike = async (url, init) => {
			seen = { url, init };
			return new Response('{"ok":true}', { status: 200 });
		};
		const reply = await decentUploadAppLog(creds, '{"app":"crema"}', fetchFn);
		expect(reply).toEqual({ type: 'Sent' });
		expect(seen!.url).toBe('https://decentespresso.com/support/api/applog_upload');
		const headers = seen!.init.headers as Record<string, string>;
		expect(headers.Authorization).toBe(`Basic ${btoa('me@example.com:t')}`);
		expect(headers['Content-Type']).toBe('application/json; charset=utf-8');
		expect(seen!.init.body).toBe('{"app":"crema"}');
		const refused = await decentUploadAppLog(creds, '{}', async () => new Response('', { status: 401 }));
		expect(appLogResultText(refused, 3)).toContain('Sign in again');
		expect(appLogResultText({ type: 'Sent' }, 3)).toBe('Sent 3 log lines to Decent support.');
	});
});
