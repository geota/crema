import { beforeAll, describe, expect, it } from 'vitest';
import { initTestWasm } from '#lib/testing/test-init.js';
import { CalTarget, MachineState, type CoreOutput } from '#lib/core/index.js';
import {
	CALIBRATION_BANDS,
	CalibrationRefusedError,
	calibrationRefusalIn,
	calibrationRefusalMessage
} from './refusal';

beforeAll(async () => {
	await initTestWasm();
});

describe('calibration refusal copy (cohort review 02 P1-2, P3-6)', () => {
	it('finds the refusal in a core output', () => {
		const out = {
			commands: [],
			events: [
				{
					type: 'CalibrationRefused',
					content: { target: CalTarget.Pressure, reason: { kind: 'ZeroReported' } }
				}
			]
		} as unknown as CoreOutput;
		expect(calibrationRefusalIn(out)).toEqual({ kind: 'ZeroReported' });
		expect(calibrationRefusalIn({ commands: [], events: [] } as unknown as CoreOutput)).toBeNull();
	});

	it('names the state and the range', () => {
		expect(
			calibrationRefusalMessage({
				kind: 'MachineNotIdle',
				details: { state: MachineState.Espresso }
			})
		).toContain('Espresso');
		expect(
			calibrationRefusalMessage({ kind: 'OutOfRange', details: { value: 130, min: 2, max: 10 } })
		).toContain('2–10');
		// S11: a state request still outstanding says so.
		expect(calibrationRefusalMessage({ kind: 'MachineBusy' })).toBe(
			'Wait for the DE1 to finish what it is starting, then try again.'
		);
		expect(new CalibrationRefusedError({ kind: 'FirmwareRejected' }).message).toBe(
			'The DE1 rejected the calibration request.'
		);
	});

	it('mirrors the core bands', () => {
		expect(CALIBRATION_BANDS[CalTarget.Pressure]).toEqual([2, 10]);
		expect(CALIBRATION_BANDS[CalTarget.Temperature]).toEqual([80, 100]);
		expect(CALIBRATION_BANDS[CalTarget.Flow]).toEqual([0.1, 8]);
	});
});
