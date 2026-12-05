/**
 * `#lib/ble/device-copy.js` — words and recoveries both shells take from the
 * core, so web and Android say and do the same thing:
 *
 * - the Forget dialog (#618, `de1_domain::forget_device_text`);
 * - the recovery when "Require scale to start" refuses a start (#637,
 *   `de1_domain::scale_required_notice`).
 */
import { forgetDeviceTextJson, scaleRequiredNoticeJson } from '#lib/wasm/de1_wasm.js';
import type { ForgetDeviceText, ForgetKind, ScaleRequiredNotice } from '#lib/core/crema-core.js';

/** The Forget dialog's title, body and button for `kind`. */
export function forgetDeviceText(kind: ForgetKind): ForgetDeviceText {
	return JSON.parse(forgetDeviceTextJson(JSON.stringify({ kind }))) as ForgetDeviceText;
}

/**
 * What a "Require scale to start" refusal shows and does: reconnect the
 * remembered scale when this browser can (`getDevices()`), else offer
 * Connect.
 */
export function scaleRequiredNotice(reconnectable: boolean): ScaleRequiredNotice {
	return JSON.parse(scaleRequiredNoticeJson(JSON.stringify({ reconnectable }))) as ScaleRequiredNotice;
}
