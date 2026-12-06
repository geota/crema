/**
 * `#lib/services/webhook-url.js` — which webhook URLs the shell will POST to:
 * the core's rule (`webhook_url_verdict`, #661), shared with Android.
 *
 * `https://` anywhere, or plain `http://` only to this machine
 * (`localhost`, `127.0.0.1`, `[::1]`) for development. The host is parsed
 * and compared, so `http://localhost.evil.com` and `http://localhost@evil.com`
 * are refused, as is a URL with user info, whitespace, a hidden character or
 * a non-ASCII host (a possible lookalike; its `xn--` form is fine). Used by
 * the Settings field and the send path (`./webhooks`), so a URL that arrives
 * some other way (an import, a hand-edited localStorage row) is re-checked
 * before anything is sent.
 */

import { webhookUrlVerdictJson } from '#lib/wasm/de1_wasm.js';
import type { WebhookUrlVerdict } from '#lib/core/crema-core.js';

/** The core's verdict on `raw`: allowed, the normalized URL, or why not. */
export function webhookUrlVerdict(raw: string): WebhookUrlVerdict {
	return JSON.parse(webhookUrlVerdictJson(JSON.stringify({ url: raw }))) as WebhookUrlVerdict;
}

export function isAllowedWebhookUrl(raw: string): boolean {
	return webhookUrlVerdict(raw).allowed;
}

/** Anything URL-shaped in a message: a scheme, then up to whitespace or a quote. */
const URL_IN_MESSAGE = /[A-Za-z][A-Za-z0-9+.-]*:\/\/[^\s"'<>[\],]+/g;

/** `url`'s origin, `scheme://host[:port]`: no path, query, fragment or user info. */
export function webhookOrigin(url: string): string {
	const at = url.indexOf('://');
	const scheme = at >= 0 ? url.slice(0, at) : '';
	const rest = at >= 0 ? url.slice(at + 3) : url;
	const end = rest.search(/[/?#]/);
	const authority = end >= 0 ? rest.slice(0, end) : rest;
	const host = authority.slice(authority.lastIndexOf('@') + 1);
	return scheme ? `${scheme}://${host}` : host;
}

/**
 * `message` with every URL cut to its origin, and `url`'s path and query
 * (should the message quote them bare) replaced by `…`. A webhook URL often
 * carries a secret (a Home Assistant webhook id, a token), and logs leave the
 * device: no log or result line prints a URL past its origin.
 */
export function scrubWebhookUrls(message: string, url: string): string {
	// `url`'s own tail first (whole, then the path, then the query), before the
	// URL pattern, which stops at a comma: a tail with a comma in it would
	// otherwise leave its end behind (review-759).
	let m = message;
	const at = url.indexOf('://');
	const rest = at >= 0 ? url.slice(at + 3) : url;
	const end = rest.search(/[/?#]/);
	const tail = end >= 0 ? rest.slice(end) : '';
	const parts = [tail, tail.split(/[?#]/)[0], tail.includes('?') ? tail.slice(tail.indexOf('?') + 1).split('#')[0] : ''];
	for (const part of parts.filter((p) => p.length > 1).sort((a, b) => b.length - a.length)) {
		m = m.split(part).join('…');
	}
	return m.replace(URL_IN_MESSAGE, (u) => webhookOrigin(u));
}
