/**
 * `#lib/mqtt/broker-carry` — what another broker keeps of the password and
 * the commands switch (#827): the core's rule, for this browser's addresses.
 */
import type { MqttBrokerAddress, MqttBrokerCarry, MqttBrokerChange } from '#lib/core/crema-core.js';
import { mqttBrokerCarry } from '#lib/wasm/de1_wasm.js';
import { brokerUrlVerdict } from './broker-url.ts';

function addressOf(url: string): MqttBrokerAddress | null {
	const verdict = brokerUrlVerdict(url);
	if (!verdict.ok) return null;
	const u = new URL(verdict.url);
	return {
		host: u.hostname,
		port: Number(u.port) || (verdict.secure ? 443 : 80),
		tls: verdict.secure,
		path: u.pathname + u.search
	};
}

/** What moving from the broker at `from` to the one at `to` keeps; nothing when either is no address. */
export function brokerCarry(from: string, to: string, signedIn = true, signsIn = true): MqttBrokerCarry {
	const [a, b] = [addressOf(from), addressOf(to)];
	if (a === null || b === null) return { password: false, commands: false };
	const change: MqttBrokerChange = { from: a, to: b, signedIn, signsIn };
	return JSON.parse(mqttBrokerCarry(JSON.stringify(change))) as MqttBrokerCarry;
}
