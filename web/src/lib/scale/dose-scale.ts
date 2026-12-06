/**
 * `#lib/scale/dose-scale.js` — the dose scale's words (#666), as the
 * owner-approved dual-scale design's Main and DoseStates boards word them.
 * Display copy only: what the follow is doing is the core's `DoseFollowView`.
 * Pure, so the wording is unit-testable.
 */

import { ButtonKind, DoseFollowStatus, type DoseFollowView } from '#lib/core/crema-core.js';
import { convertWeight, type WeightUnit } from '#lib/settings/index.js';

/**
 * A scale's short id: the Bookoo serial's last four when known, else the last
 * four of the browser's device id ("…4F21"), so two scales of one model can
 * be told apart.
 */
export function shortScaleId(serial: string | null, deviceId: string | null): string | null {
	const source = serial ?? deviceId;
	if (source == null) return null;
	const tail = [...source].filter((c) => /[a-z0-9]/i.test(c)).slice(-4).join('').toUpperCase();
	return tail.length > 0 ? `…${tail}` : null;
}

/** "Skale II · …4F21": a scale's name and short id. */
export function scaleLabel(
	name: string | null,
	serial: string | null,
	deviceId: string | null
): string {
	const shown = name != null && name.trim() !== '' ? name : 'Scale';
	const id = shortScaleId(serial, deviceId);
	return id === null ? shown : `${shown} · ${id}`;
}

/** The wall clock's "7:38" for a Unix ms time. */
function clockTime(ms: number): string {
	const d = new Date(ms);
	return `${d.getHours()}:${String(d.getMinutes()).padStart(2, '0')}`;
}

/**
 * The Dose card's status line: what the dose follow is doing, in words.
 * Brew's badge and stepper read the same view (part 3).
 */
export function doseStatusLine(
	view: DoseFollowView | null,
	scale: string,
	unit: WeightUnit
): string {
	const g = (v: number): string => {
		const m = convertWeight(v, unit);
		return `${m.value} ${m.unit}`;
	};
	if (view === null) return `Waiting for ${scale}`;
	switch (view.status) {
		case DoseFollowStatus.Off:
			return 'Not connected';
		case DoseFollowStatus.Waiting:
			return view.aboveRange === true && view.liveG != null
				? `${g(view.liveG)} on the scale · tare with the cup on`
				: `${scale} · tare, then weigh`;
		case DoseFollowStatus.Weighing:
			return 'weighing… holds when steady';
		case DoseFollowStatus.Captured:
			return view.doseG != null ? `Steady · Brew's dose is ${g(view.doseG)}` : 'Steady';
		case DoseFollowStatus.Used:
			return view.usedAtMs != null
				? `used by the ${clockTime(view.usedAtMs)} shot · weigh again`
				: 'used · weigh again';
		case DoseFollowStatus.Typed:
			return 'the next steady weigh replaces it';
		case DoseFollowStatus.Held:
			return view.doseG != null ? `next shot: ${g(view.doseG)} weighed` : 'held for the next shot';
		case DoseFollowStatus.Paused:
			return 'following paused for today';
		case DoseFollowStatus.Stale:
			return view.capturedAtMs != null
				? `${scale} disconnected · last weigh ${clockTime(view.capturedAtMs)}`
				: `${scale} disconnected`;
	}
}

/**
 * The Dose card's Buttons row: the core's dose-role defaults, with the
 * button named as the scale names it.
 */
export function doseButtonsSub(kind: ButtonKind): string {
	const first = kind === ButtonKind.OSquare ? 'O button' : 'Circle';
	return `${first} tares this scale. Start / stop shot isn't offered here.`;
}

/** A weight change that says "something went on this one", grams. */
export const ROLE_MOVED_G = 1;

/** Whether a scale's weight moved by {@link ROLE_MOVED_G} since the role sheet opened. */
export function roleMoved(now: number | null, atOpen: number | null): boolean {
	return now != null && atOpen != null && Math.abs(now - atOpen) >= ROLE_MOVED_G;
}
