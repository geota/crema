import { describe, expect, it } from 'vitest';

import type { Event } from '#lib/core/crema-core.js';
import { applyEvent, INITIAL_SNAPSHOT, NO_DOSE_SCALE_SETTINGS } from './ui-state.svelte';

/**
 * A `ScaleConfig` event exactly as the core serialises it: every absent
 * `Option` is `null`, not missing, although the generated type says `?:`.
 */
function scaleConfig(content: Record<string, unknown>): Event {
	return {
		type: 'ScaleConfig',
		content: {
			role: 'cup',
			anti_mistouch: null,
			active_mode: null,
			enabled_modes: null,
			serial: null,
			firmware: null,
			...content
		}
	} as unknown as Event;
}

describe('scale config log (round-3 clean check C1 P3-2)', () => {
	it('logs the active mode for a settings frame, not "anti-mistouch=null"', () => {
		const s = applyEvent(INITIAL_SNAPSHOT, scaleConfig({ active_mode: 2, enabled_modes: 7 }));
		expect(s.eventLog[0]?.text).toBe('Scale config: active mode=2, enabled modes=7');
		expect(s.scaleActiveMode).toBe(2);
	});

	it('logs anti-mistouch with only the fields the serial frame carried', () => {
		const s = applyEvent(INITIAL_SNAPSHOT, scaleConfig({ anti_mistouch: true, firmware: '1.4.1' }));
		expect(s.eventLog[0]?.text).toBe('Scale config: anti-mistouch=true, fw=1.4.1');
		expect(s.scaleAntiMistouch).toBe(true);
	});

	it('takes the settings newer firmware reports, and keeps them for other frames', () => {
		let s = applyEvent(INITIAL_SNAPSHOT, scaleConfig({ active_mode: 0, enabled_modes: 5, offered_modes: [0, 2] }));
		expect(s.scaleOfferedModes).toEqual([0, 2]);
		s = applyEvent(s, scaleConfig({ auto_stop_for: [{ target: 1, mode: 1 }, { target: 2, mode: 2 }] }));
		expect(s.eventLog[0]?.text).toBe('Scale config: auto-stop=1:1, 2:2');
		// A frame with one of them leaves the other.
		s = applyEvent(s, scaleConfig({ auto_stop_for: [{ target: 2, mode: 0 }] }));
		expect(s.scaleAutoStopFor).toEqual({ 1: 1, 2: 0 });
		s = applyEvent(s, scaleConfig({ power_on: 0 }));
		expect(s.eventLog[0]?.text).toBe('Scale config: power on=0');
		expect(s.scalePowerOn).toBe(0);
		expect(s.scaleOfferedModes).toEqual([0, 2]);
		expect(s.scaleActiveMode).toBe(0);
	});

	it("keeps the dose scale's settings apart from the cup scale's", () => {
		const before = applyEvent(INITIAL_SNAPSHOT, scaleConfig({ active_mode: 1, enabled_modes: 7 }));
		expect(before.doseScale.settings).toEqual(NO_DOSE_SCALE_SETTINGS);
		let s = applyEvent(before, scaleConfig({ role: 'dose', anti_mistouch: true, serial: 'SN1', firmware: '1.5.1' }));
		expect(s.eventLog[0]?.text, 'no serial number in the log').toBe('Dose scale config: anti-mistouch=true, fw=1.5.1');
		s = applyEvent(s, scaleConfig({ role: 'dose', active_mode: 2, enabled_modes: 15, offered_modes: [2] }));
		s = applyEvent(s, scaleConfig({ role: 'dose', power_on: 1 }));
		const reading = { weight: 18, steady: true, device_volume: 2, device_standby: 10 };
		s = applyEvent(s, { type: 'DoseScaleReading', content: reading } as unknown as Event);
		s = applyEvent(s, { type: 'DoseScaleReading', content: { weight: 18, steady: true } } as unknown as Event);
		expect(s.doseScale.settings).toEqual({
			volume: 2,
			standby: 10,
			antiMistouch: true,
			activeMode: 2,
			powerOn: 1,
			offeredModes: [2],
			firmware: '1.5.1'
		});
		const cup = ({ doseScale: _d, eventLog: _l, ...rest }: typeof s) => rest;
		expect(cup(s)).toEqual(cup(before));
	});

	it('logs nothing and keeps earlier values for an all-null frame', () => {
		const before = applyEvent(INITIAL_SNAPSHOT, scaleConfig({ active_mode: 1, enabled_modes: 3 }));
		const after = applyEvent(before, scaleConfig({}));
		expect(after.eventLog.length).toBe(before.eventLog.length);
		expect(after.scaleActiveMode).toBe(1);
	});
});
