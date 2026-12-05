/**
 * `#lib/calibration/refusal` — shell copy for the core's calibration guard
 * (`core/de1-app/src/calibration_guard.rs`, cohort review 02 P1-2 / P3-6).
 *
 * The core is authoritative: it refuses a calibration write or reset with an
 * `Event::CalibrationRefused` and sends nothing. This module turns that
 * refusal into a sentence, and mirrors the per-sensor bands so the modal's
 * inputs can carry `min` / `max` (a convenience; the core still checks).
 */

import { CalTarget, type CalibrationRefusal, type CoreOutput } from '#lib/core/index.js';
import type { CalibrationRowText } from '#lib/core/crema-core.js';
import { calibrationRefusalMessageJson, calibrationRowTextJson } from '#lib/wasm/de1_wasm.js';

/** Mirror of `calibration_guard::calibration_range`, canonical units. */
export const CALIBRATION_BANDS: Readonly<Record<CalTarget, readonly [number, number]>> = {
	[CalTarget.Flow]: [0.1, 8.0],
	[CalTarget.Pressure]: [2.0, 10.0],
	[CalTarget.Temperature]: [80.0, 100.0]
};

/** Thrown by the app's calibration actions when the core refused them. */
export class CalibrationRefusedError extends Error {
	readonly reason: CalibrationRefusal;
	constructor(reason: CalibrationRefusal) {
		super(calibrationRefusalMessage(reason));
		this.name = 'CalibrationRefusedError';
		this.reason = reason;
	}
}

/** The refusal in `output`, if the core refused the request. */
export function calibrationRefusalIn(output: CoreOutput): CalibrationRefusal | null {
	for (const event of output.events) {
		if (event.type === 'CalibrationRefused') return event.content.reason;
	}
	return null;
}

/**
 * One sentence the user can act on: the core's (`calibration_refusal_message`,
 * #631), the words Android shows too.
 */
export function calibrationRefusalMessage(reason: CalibrationRefusal): string {
	try {
		return JSON.parse(calibrationRefusalMessageJson(JSON.stringify({ reason }))) as string;
	} catch {
		return 'The calibration request was refused.';
	}
}

/** The typed-confirm word and the factory-reset flag for `target`, from the core (#631). */
export function calibrationRowText(target: CalTarget): CalibrationRowText {
	return JSON.parse(calibrationRowTextJson(JSON.stringify({ target }))) as CalibrationRowText;
}
