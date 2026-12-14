/**
 * `#lib/scale/dose-scale.js` — the dose scale's words (#666). The row's
 * status line is `doseRowStatus` in `scale-rows.ts`. Pure, so the wording is
 * unit-testable.
 */

import { ButtonKind } from '#lib/core/crema-core.js';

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

/**
 * The Dose card's Buttons row: the core's dose-role defaults, with the
 * button named as the scale names it.
 */
export function doseButtonsSub(kind: ButtonKind): string {
	const first = kind === ButtonKind.OSquare ? 'O button' : 'Circle';
	return `${first} tares this scale. Start / stop shot isn't offered here.`;
}
