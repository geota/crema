/**
 * `#lib/scale/scale-rows.js` — Devices › Scale's instrument rows (#988,
 * direction C of `scale-page-redesign.md`): which roles get a row, in what
 * order, and the one status line and link action each row shows. Display
 * copy only; the states are the core's and the BLE layer's. Pure, so the
 * wording is unit-testable.
 */

import { DoseFollowStatus, type DoseFollowView } from '#lib/core/crema-core.js';
import type { RailStatus } from '#lib/components/rail-status.js';
import { convertWeight, type WeightUnit } from '#lib/settings/index.js';

export type ScaleRole = 'scale' | 'dose-scale';

/** The role's name, as the table and the settings title show it. */
export const ROLE_LABEL: Record<ScaleRole, string> = {
	scale: 'Brew scale',
	'dose-scale': 'Dose scale'
};

/** The role's one-line job, as the Scales sheet and the empty state show it. */
export const ROLE_JOB: Record<ScaleRole, string> = {
	scale: 'Under the cup. Stops shots by weight.',
	'dose-scale': "Beside the grinder. A steady weight fills Brew's dose."
};

/**
 * The rows the table shows: one per assigned role (remembered, or its link
 * is up or coming up). Dose comes first, as in Brew's "dose → yield"
 * (owner decision 2026-12-11, answer 1).
 */
export function assignedRoles(brew: { remembered: boolean; status: RailStatus }, dose: { remembered: boolean; status: RailStatus }): ScaleRole[] {
	const roles: ScaleRole[] = [];
	if (dose.remembered || dose.status !== 'disconnected') roles.push('dose-scale');
	if (brew.remembered || brew.status !== 'disconnected') roles.push('scale');
	return roles;
}

/** What the row's head offers for the link, beside the cog. */
export type RowLinkAction = 'connecting' | 'retry' | 'reconnect' | null;

/** Connected rows show the battery instead; the rest offer the next step. */
export function rowLinkAction(status: RailStatus): RowLinkAction {
	switch (status) {
		case 'connected':
			return null;
		case 'connecting':
			return 'connecting';
		case 'reconnecting':
			return 'retry';
		case 'disconnected':
			return 'reconnect';
	}
}

/** A row's status line, and whether it reads as a warning or a success. */
export interface RowStatus {
	text: string;
	/** The leading word's tone: "Steady" in green, "Reconnecting…" in amber. */
	tone: 'ok' | 'warn' | null;
	/** The words the tone colours (the start of `text`), or null for none. */
	lead: string | null;
}

const plain = (text: string): RowStatus => ({ text, tone: null, lead: null });

/** The brew row: live, with the scale's own timer while it runs. */
export function brewRowStatus(status: RailStatus, failed: boolean, timer: string | null, flowGs: number | null): RowStatus {
	switch (status) {
		case 'connecting':
			return plain('Connecting…');
		case 'reconnecting':
			return { text: 'Reconnecting…', tone: 'warn', lead: 'Reconnecting…' };
		case 'disconnected':
			return plain(failed ? 'Connection failed' : 'Disconnected for this session.');
		case 'connected': {
			const parts = ['Live'];
			if (timer != null) parts.push(`timer ${timer}`);
			if (flowGs != null) parts.push(`${flowGs.toFixed(1)} g/s`);
			return plain(parts.join(' · '));
		}
	}
}

/** The wall clock's "7:38" for a Unix ms time. */
function clockTime(ms: number): string {
	const d = new Date(ms);
	return `${d.getHours()}:${String(d.getMinutes()).padStart(2, '0')}`;
}

/**
 * The dose row: `doseStatusLine`'s states, shortened for a row. A dropped
 * scale keeps its last weigh ("last weigh holds").
 */
export function doseRowStatus(view: DoseFollowView | null, status: RailStatus, fillBrew: boolean, unit: WeightUnit): RowStatus {
	const g = (v: number): string => {
		const m = convertWeight(v, unit);
		return `${m.value} ${m.unit}`;
	};
	if (status === 'connecting') return plain('Connecting…');
	if (status === 'reconnecting') {
		const holds = view?.doseG != null;
		return { text: holds ? 'Reconnecting… · last weigh holds' : 'Reconnecting…', tone: 'warn', lead: 'Reconnecting…' };
	}
	if (status === 'disconnected') {
		return plain(view?.capturedAtMs != null ? `Disconnected · last weigh ${clockTime(view.capturedAtMs)}` : 'Disconnected for this session.');
	}
	if (view === null) return plain('Tare, then weigh');
	switch (view.status) {
		case DoseFollowStatus.Off:
			return plain(fillBrew ? 'Tare, then weigh' : "Shows a weight · doesn't fill Brew's dose");
		case DoseFollowStatus.Waiting:
			return view.aboveRange === true && view.liveG != null
				? plain(`${g(view.liveG)} on the scale · tare with the cup on`)
				: plain('Tare, then weigh');
		case DoseFollowStatus.Weighing:
			return plain('Weighing… holds when steady');
		case DoseFollowStatus.Captured:
			return { text: "Steady · fills Brew's dose", tone: 'ok', lead: 'Steady' };
		case DoseFollowStatus.Used:
			return plain(view.usedAtMs != null ? `Used by the ${clockTime(view.usedAtMs)} shot · weigh again` : 'Used · weigh again');
		case DoseFollowStatus.Typed:
			return plain('The next steady weigh replaces it');
		case DoseFollowStatus.Held:
			return plain(view.doseG != null ? `Held · next shot ${g(view.doseG)}` : 'Held for the next shot');
		case DoseFollowStatus.Paused:
			return plain('Following paused for today');
		case DoseFollowStatus.Stale:
			return plain(view.capturedAtMs != null ? `Disconnected · last weigh ${clockTime(view.capturedAtMs)}` : 'Disconnected');
	}
}

/**
 * The grams a row shows: the live weight while connected; a dropped dose
 * scale keeps its last weigh (greyed); anything else has no number.
 */
export function rowGrams(role: ScaleRole, status: RailStatus, liveG: number | null, lastDoseG: number | null): { grams: number | null; stale: boolean } {
	if (status === 'connected') return { grams: liveG, stale: false };
	if (role === 'dose-scale' && status !== 'connecting' && lastDoseG != null) return { grams: lastDoseG, stale: true };
	return { grams: null, stale: true };
}

/** The scale's built-in timer as "M:SS", or null before it reports one. */
export function timerClock(ms: number | null): string | null {
	if (ms == null) return null;
	const total = Math.floor(ms / 1000);
	return `${Math.floor(total / 60)}:${String(total % 60).padStart(2, '0')}`;
}

/** The capability flags the "On the scale" rows read. */
interface SettingCaps {
	flow_smoothing: boolean;
	anti_mistouch: boolean;
	auto_stop: boolean;
	auto_stop_targets?: readonly unknown[];
	standby?: unknown;
	volume?: unknown;
	power_on?: unknown;
	shot_timer?: unknown;
	offered_modes?: unknown;
	update_hint?: unknown;
	modes: readonly unknown[];
	can_lcd: boolean;
	can_set_unit_grams: boolean;
	can_toggle_unit: boolean;
}

/** Whether the brew scale has any "On the scale" row; a weight-only scale has none. */
export function hasCapabilityRows(caps: SettingCaps | null): boolean {
	return (
		!!caps &&
		(caps.flow_smoothing ||
			caps.anti_mistouch ||
			caps.auto_stop ||
			(caps.auto_stop_targets ?? []).length > 0 ||
			!!caps.standby ||
			!!caps.volume ||
			!!caps.power_on ||
			!!caps.shot_timer ||
			!!caps.offered_modes ||
			!!caps.update_hint ||
			caps.modes.length > 0 ||
			caps.can_lcd ||
			caps.can_set_unit_grams ||
			caps.can_toggle_unit)
	);
}
