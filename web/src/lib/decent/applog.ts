/**
 * `#lib/decent/applog.js` — "Send logs to Decent support": the event log,
 * as de1app's `applog_upload` plugin sends its app log
 * (`de1plus/plugins/applog_upload/plugin.tcl`), to the linked Decent
 * account. User-initiated only: no hourly upload. The body and the reply's
 * meaning are the core's (`de1_domain::decent_applog`), shared with Android.
 */
import type { DecentAppLogBody, DecentAppLogReply } from '#lib/core/crema-core.js';
import type { LogLine } from '#lib/state/ui-state.svelte.js';
import { decentAppLogBodyJson } from '#lib/wasm/de1_wasm.js';
import { decentKnownSerial, decentUploadAppLog, DecentNetworkError, type FetchLike } from './api.js';
import { getDecentCredentials, readDecentAccount } from './account.js';
import { liveMachineIdentity } from './upload.js';

/** `YYYY-MM-DD HH:MM:SS.mmm`, local time: de1app's log-line stamp (`plugin.tcl:120`). */
export function logStamp(ms: number): string {
	const d = new Date(ms);
	const p = (n: number, w = 2) => String(n).padStart(w, '0');
	return (
		`${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())} ` +
		`${p(d.getHours())}:${p(d.getMinutes())}:${p(d.getSeconds())}.${p(d.getMilliseconds(), 3)}`
	);
}

/** The event log as text, oldest line first, each line stamped de1app's way. */
export function logText(log: readonly LogLine[]): { text: string; fromMs: number | null } {
	const lines = [...log].reverse();
	const text = lines.map((l) => `${l.at != null ? logStamp(l.at) : l.time} ${l.text}`).join('\n');
	const first = lines.find((l) => l.at != null)?.at ?? null;
	return { text: text ? `${text}\n` : '', fromMs: first };
}

/** Who the logs would go to, or why they can't go. */
export type AppLogTarget =
	| { ok: true; email: string; serial: string; firmware: string }
	| { ok: false; reason: string };

/**
 * The account and machine the upload would name: the connected DE1, else
 * the account's one registered machine (the plugin needs a serial).
 */
export function appLogTarget(): AppLogTarget {
	const account = readDecentAccount();
	if (!account.email || !account.token) return { ok: false, reason: 'Link your Decent account first.' };
	if (account.needsReauth) return { ok: false, reason: 'Sign in to your Decent account again first.' };
	const live = liveMachineIdentity();
	const known = account.serials.map((s) => decentKnownSerial(s)).filter((s): s is string => s != null);
	const serial = live?.serialNumber ?? (known.length === 1 ? known[0] : null);
	if (!serial) return { ok: false, reason: 'Connect your DE1 first, so the logs name its serial.' };
	return { ok: true, email: account.email, serial, firmware: live?.firmwareVersion ?? '' };
}

/** The body for `log` and `target`, now. */
export function appLogBody(
	log: readonly LogLine[],
	target: { serial: string; firmware: string },
	appVersion: string = __APP_VERSION__,
	nowMs: number = Date.now()
): DecentAppLogBody {
	const { text, fromMs } = logText(log);
	const input = {
		appVersion,
		serial: target.serial,
		firmwareVersion: target.firmware,
		log: text,
		fromTs: fromMs != null ? Math.floor(fromMs / 1000) : undefined,
		nowS: Math.floor(nowMs / 1000)
	};
	return JSON.parse(decentAppLogBodyJson(JSON.stringify(input))) as DecentAppLogBody;
}

/** The result line the Diagnostics row shows. */
export function appLogResultText(reply: DecentAppLogReply, lines: number): string {
	switch (reply.type) {
		case 'Sent':
			return `Sent ${lines} log line${lines === 1 ? '' : 's'} to Decent support.`;
		case 'Rejected':
			return `Decent refused the account (HTTP ${reply.content.status}). Sign in again and retry.`;
		case 'Failed':
			return `Decent couldn't take the logs (HTTP ${reply.content.status}). Try again later.`;
	}
}

/** Send `body` with the linked account's credentials; the result line. */
export async function sendAppLog(body: DecentAppLogBody, fetchFn: FetchLike = fetch): Promise<string> {
	const creds = await getDecentCredentials();
	if (!creds) return 'Link your Decent account first.';
	try {
		return appLogResultText(await decentUploadAppLog(creds, body.json, fetchFn), body.lines);
	} catch (e) {
		if (e instanceof DecentNetworkError) return e.message;
		throw e;
	}
}
