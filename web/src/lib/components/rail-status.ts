/**
 * The rail's DE1 / scale / dose scale / grinder / milk probe status buttons — state → look
 * → tap action. With a dose scale (#666) the scale's dot becomes two: Cup and
 * Dose, each with its own state.
 *
 * Pure so the policy is unit-testable without mounting the rail:
 * - **disconnected** (idle / disconnected / failed): dot off, tap connects;
 * - **connecting** (connecting / subscribing): dot amber, tap does nothing;
 * - **reconnecting**: dot amber, tap = Retry now (never ends the attempts);
 * - **connected** (ready): dot green, tap opens a small menu whose
 *   Disconnect item is the only way to disconnect from the rail.
 */

import type { BleConnectionState } from '#lib/ble/connection-state.js';

export type RailDevice = 'de1' | 'scale' | 'dose-scale' | 'grinder' | 'thermometer';

/**
 * The device's short name: the button's label and a sentence's start. With a
 * dose scale (`dual`) the cup scale reads "Cup", beside "Dose".
 */
export function railShortName(device: RailDevice, dual = false): string {
	switch (device) {
		case 'de1':
			return 'DE1';
		case 'scale':
			return dual ? 'Cup' : 'Scale';
		case 'dose-scale':
			return 'Dose';
		case 'grinder':
			return 'Grinder';
		case 'thermometer':
			return 'Probe';
	}
}

/** Whether the rail shows the dose scale's dot: one is remembered, or its link is up or coming up. */
export function railShowsDoseScale(remembered: boolean, state: BleConnectionState): boolean {
	return remembered || railStatus(state) !== 'disconnected';
}

export type RailStatus = 'disconnected' | 'connecting' | 'reconnecting' | 'connected';

export type RailAction = 'connect' | 'none' | 'retry' | 'menu';

/** Collapse the seven link states to the rail's four. */
export function railStatus(state: BleConnectionState): RailStatus {
	switch (state) {
		case 'ready':
			return 'connected';
		case 'connecting':
		case 'subscribing':
			return 'connecting';
		case 'reconnecting':
			return 'reconnecting';
		case 'idle':
		case 'disconnected':
		case 'failed':
			return 'disconnected';
	}
}

/** What a tap on the status button does. */
export function railAction(status: RailStatus): RailAction {
	switch (status) {
		case 'disconnected':
			return 'connect';
		case 'connecting':
			return 'none';
		case 'reconnecting':
			return 'retry';
		case 'connected':
			return 'menu';
	}
}

/** The status dot's modifier class: green, amber or off. */
export function railDotClass(status: RailStatus): 'is-on' | 'is-busy' | 'off' {
	if (status === 'connected') return 'is-on';
	if (status === 'disconnected') return 'off';
	return 'is-busy';
}

/** Phosphor name of the small corner badge. */
export function railCtaIcon(status: RailStatus): string {
	switch (status) {
		case 'connected':
			return 'check';
		case 'connecting':
			return 'spinner-gap';
		case 'reconnecting':
			return 'arrows-clockwise';
		case 'disconnected':
			return 'bluetooth';
	}
}

/** The device in a sentence: "cup scale", "dose scale", "DE1". */
function sentenceName(device: RailDevice, dual: boolean): string {
	if (device === 'de1') return 'DE1';
	if (device === 'dose-scale') return 'dose scale';
	if (device === 'thermometer') return 'milk probe';
	if (device === 'scale' && dual) return 'cup scale';
	return railShortName(device).toLowerCase();
}

/** Tooltip + accessible name for the status button. */
export function railLabel(device: RailDevice, status: RailStatus, dual = false): string {
	const name = sentenceName(device, dual);
	const Name = name.charAt(0).toUpperCase() + name.slice(1);
	switch (status) {
		case 'disconnected':
			return `Click to connect ${name}`;
		case 'connecting':
			return `${Name} connecting…`;
		case 'reconnecting':
			return `${Name} reconnecting — click to retry now`;
		case 'connected':
			return `${Name} connected — click for options`;
	}
}
