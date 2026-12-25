/**
 * `#lib/mqtt/broker-url.js` — which broker addresses this browser may open
 * (spec "Web: reaching the broker", #828).
 *
 * A browser speaks MQTT over WebSocket only, and an https page may open:
 *  - `wss://` to any host (the certificate has to be one the browser trusts);
 *  - `ws://` only to an address on this network: a private, link-local or
 *    loopback IP, or a `.local` name. Chrome allows those after its
 *    local-network prompt; plain `ws://` to any other host is mixed content
 *    and is blocked.
 *
 * `mqtt://` and the other TCP schemes can't work in a browser, so they're
 * refused with the reason, as is an address with a username or password in
 * it (those belong in Sign-in, where the password is kept apart).
 */

/** The address to open, or why not. */
export type BrokerUrlVerdict =
	| { readonly ok: true; readonly url: string; readonly host: string; readonly secure: boolean }
	| { readonly ok: false; readonly reason: string };

/** The schemes of a TCP broker, which a browser can't open. */
const TCP_SCHEMES = new Set(['mqtt', 'mqtts', 'tcp', 'ssl', 'tls']);

const WS_EXAMPLE = 'ws://192.168.1.10:1884';

/** The reason a `ws://` host is refused. */
export const WS_NEEDS_LOCAL =
	'ws:// only reaches an address on your network, like 192.168.1.10 or homeassistant.local. For any other host, use wss://.';

function ipv4(host: string): number[] | null {
	const parts = host.split('.');
	if (parts.length !== 4) return null;
	const out: number[] = [];
	for (const p of parts) {
		if (!/^\d{1,3}$/.test(p)) return null;
		const n = Number(p);
		if (n > 255) return null;
		out.push(n);
	}
	return out;
}

/** A private (RFC 1918, RFC 6598), link-local or loopback IPv4 address. */
function localIpv4([a, b]: number[]): boolean {
	return (
		a === 10 ||
		a === 127 ||
		(a === 172 && b >= 16 && b <= 31) ||
		(a === 192 && b === 168) ||
		(a === 169 && b === 254) ||
		(a === 100 && b >= 64 && b <= 127)
	);
}

/** A unique-local, link-local or loopback IPv6 address, as `URL` writes it (`[…]`). */
function localIpv6(bracketed: string): boolean {
	const h = bracketed.slice(1, -1);
	if (h === '::1') return true;
	const first = h.split(':')[0];
	if (first.length === 0) return false;
	const word = parseInt(first, 16);
	if (Number.isNaN(word)) return false;
	// fc00::/7 (unique local) and fe80::/10 (link-local).
	return (word & 0xfe00) === 0xfc00 || (word & 0xffc0) === 0xfe80;
}

/** Whether `host` (as `URL.hostname` gives it) is on this network. */
export function isLocalHost(host: string): boolean {
	if (host === 'localhost' || host.endsWith('.local')) return true;
	if (host.startsWith('[') && host.endsWith(']')) return localIpv6(host);
	const v4 = ipv4(host);
	return v4 !== null && localIpv4(v4);
}

/** The verdict on a typed or pasted broker address. */
export function brokerUrlVerdict(raw: string): BrokerUrlVerdict {
	const text = raw.trim();
	if (text.length === 0) return { ok: false, reason: `Enter the broker's address, like ${WS_EXAMPLE}.` };
	if (/[\s\u0000-\u001f\u007f]/.test(text)) return { ok: false, reason: 'The address has a space or a hidden character in it.' };
	const scheme = /^([a-z][a-z0-9+.-]*):\/\//i.exec(text)?.[1]?.toLowerCase();
	if (scheme === undefined) return { ok: false, reason: `Start the address with ws:// or wss://, like ${WS_EXAMPLE}.` };
	if (TCP_SCHEMES.has(scheme)) {
		return {
			ok: false,
			reason: `${scheme}:// can't work in a browser. Use the broker's WebSocket port, like ${WS_EXAMPLE}.`
		};
	}
	if (scheme !== 'ws' && scheme !== 'wss') {
		return { ok: false, reason: `Use ws:// or wss://, not ${scheme}://.` };
	}
	let url: URL;
	try {
		url = new URL(text);
	} catch {
		return { ok: false, reason: "That isn't an address." };
	}
	if (url.username !== '' || url.password !== '') {
		return { ok: false, reason: 'Put the username and password in Sign-in, not in the address.' };
	}
	const host = url.hostname;
	if (host.length === 0) return { ok: false, reason: "That isn't an address." };
	const secure = scheme === 'wss';
	if (!secure && !isLocalHost(host)) return { ok: false, reason: WS_NEEDS_LOCAL };
	// The fragment never reaches the server; drop it rather than send a surprise.
	url.hash = '';
	return { ok: true, url: url.href, host: url.host, secure };
}
