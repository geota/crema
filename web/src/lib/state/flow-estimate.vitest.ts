import { describe, expect, it } from 'vitest';

import { applyEvent, INITIAL_SNAPSHOT } from './ui-state.svelte';

/** A Telemetry event carrying `estimated_weight`. */
function telemetry(estimated: number | undefined) {
	return {
		type: 'Telemetry',
		content: {
			elapsed: 1000,
			group_pressure: 9,
			group_flow: 2,
			head_temp: 93,
			mix_temp: 92,
			steam_temp: 150,
			dispensed_volume: 40,
			set_head_temp: 93,
			set_group_pressure: 9,
			set_group_flow: 0,
			estimated_weight: estimated
		}
	} as Parameters<typeof applyEvent>[1];
}

/**
 * The core's flow estimate (no scale) reaches the dashboard during a shot,
 * holds after it, and the completed shot keeps it apart from the yield.
 */
describe('flow-estimated weight', () => {
	it('follows the shot and clears on the next', () => {
		let s = applyEvent(INITIAL_SNAPSHOT, { type: 'ShotStarted' } as Parameters<typeof applyEvent>[1]);
		s = applyEvent(s, telemetry(12.5));
		expect(s.estimatedWeight).toBe(12.5);
		expect(s.scaleWeight).toBeNull();
		s = applyEvent(s, {
			type: 'ShotCompleted',
			content: { duration: 30000, sample_count: 150, estimated_weight: 36.2 }
		} as Parameters<typeof applyEvent>[1]);
		expect(s.completedShot?.yieldOut).toBeNull();
		expect(s.completedShot?.estimatedYield).toBe(36.2);
		// Idle telemetry after the shot doesn't clear the last estimate.
		s = applyEvent(s, telemetry(undefined));
		expect(s.estimatedWeight).toBe(12.5);
		s = applyEvent(s, { type: 'ShotStarted' } as Parameters<typeof applyEvent>[1]);
		expect(s.estimatedWeight).toBeNull();
	});
});
