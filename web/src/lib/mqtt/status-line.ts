/**
 * `#lib/mqtt/status-line` — the Home automation page's status hero (#828,
 * board 1's hero with the spec's failure lines): one title, one detail line
 * and a tone, from the link's status and what the runtime waits for.
 */
import { brokerUrlVerdict } from './broker-url.ts';
import { mqttLink } from './link-constants.ts';
import type { MqttLastCommand, MqttLinkStatus } from './link.svelte.ts';
import type { MqttWaiting } from './runtime.svelte.ts';

export type MqttStatusTone = 'ok' | 'idle' | 'bad';

export interface MqttStatusLine {
	readonly title: string;
	readonly detail: string | null;
	readonly tone: MqttStatusTone;
}

/** The broker's host and port as typed, `· TLS` for `wss://`; `null` when the address isn't usable. */
export function brokerLabel(url: string): string | null {
	const v = brokerUrlVerdict(url);
	if (!v.ok) return null;
	return v.secure ? `${v.host} · TLS` : v.host;
}

function clock(atMs: number): string {
	return new Date(atMs).toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' });
}

/** The hero for `status`, given what the runtime waits for and the last hub command. */
export function mqttStatusLine(
	status: MqttLinkStatus,
	waiting: MqttWaiting,
	url: string,
	lastCommand: MqttLastCommand | null,
	enabled: boolean,
	nowMs: number
): MqttStatusLine {
	const host = brokerLabel(url) ?? 'your broker';
	if (!enabled) return { title: 'Not connected', detail: null, tone: 'idle' };
	switch (waiting) {
		case 'address':
			return { title: 'Not connected', detail: 'Enter the broker’s ws:// or wss:// address below.', tone: 'bad' };
		case 'password':
			return { title: 'Not connected', detail: 'Choose how Crema signs in to the broker below.', tone: 'bad' };
		case 'de1':
			return { title: `Waiting for the DE1`, detail: 'Crema connects to the broker once the DE1 is connected.', tone: 'idle' };
		case 'takenOver':
			return { title: mqttLink().anotherPublishes, detail: mqttLink().anotherPublishesHint, tone: 'idle' };
	}
	switch (status.kind) {
		case 'off':
		case 'connecting':
			return { title: `Connecting to ${host}…`, detail: null, tone: 'idle' };
		case 'connected': {
			const parts = [status.entities > 0 ? `${status.entities} entities in Home Assistant` : 'plain topics, no discovery'];
			if (lastCommand) parts.push(`last command ${clock(lastCommand.atMs)} ${lastCommand.text}${lastCommand.refused ? ' (refused)' : ''}`);
			return { title: `Connected to ${host}`, detail: parts.join(' · '), tone: 'ok' };
		}
		case 'retrying': {
			const inS = Math.max(0, Math.ceil((status.atMs - nowMs) / 1000));
			switch (status.reason) {
				case 'wrongPassword':
					return { title: 'Wrong username or password: check it was pasted into the broker', detail: `Trying again in ${inS} s.`, tone: 'bad' };
				case 'blocked':
					return {
						title: 'Local network access was blocked',
						detail: 'Allow it from the site settings next to the address bar.',
						tone: 'bad'
					};
				case 'unreachable':
					return { title: `Can’t reach ${host} · retrying in ${inS} s`, detail: null, tone: 'bad' };
			}
		}
	}
}
