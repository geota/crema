/**
 * `#lib/mqtt/link-constants` — the limits, timings and refusals both shells'
 * MQTT links keep to, from the core (#652: one copy, in `de1_mqtt`).
 */
import type { MqttLinkConstants } from '#lib/core/crema-core.js';
import { mqttAfterDrop, mqttLinkConstants, mqttRetryDelayS } from '#lib/wasm/de1_wasm.js';

let cached: MqttLinkConstants | null = null;

/** The core's `MqttLinkConstants`, read once. */
export function mqttLink(): MqttLinkConstants {
	cached ??= JSON.parse(mqttLinkConstants()) as MqttLinkConstants;
	return cached;
}

/** Seconds before the next connect after `attempt` failed tries in a row (0: the first retry). */
export function retryDelayS(attempt: number): number {
	return mqttRetryDelayS(Math.max(0, Math.min(attempt, 0xffff_ffff)));
}

/**
 * Seconds before the next connect once a session dropped, or `null` to stay
 * off the broker until this tab has the DE1: another Crema publishes it
 * (#1351). `reason`: the broker's DISCONNECT code, `null` when it sent none.
 */
export function afterDropS(reason: number | null, hasDe1: boolean, attempt: number): number | null {
	return mqttAfterDrop(reason ?? undefined, hasDe1, attempt) ?? null;
}
