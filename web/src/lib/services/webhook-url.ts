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

import { webhookUrlVerdictJson } from "#lib/wasm/de1_wasm.js";
import type { WebhookUrlVerdict } from "#lib/core/crema-core.js";

/** The core's verdict on `raw`: allowed, the normalized URL, or why not. */
export function webhookUrlVerdict(raw: string): WebhookUrlVerdict {
  return JSON.parse(
    webhookUrlVerdictJson(JSON.stringify({ url: raw })),
  ) as WebhookUrlVerdict;
}

export function isAllowedWebhookUrl(raw: string): boolean {
  return webhookUrlVerdict(raw).allowed;
}
