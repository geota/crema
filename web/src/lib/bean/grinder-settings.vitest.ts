/**
 * The bag editor's grinder settings cross to the core (`bag_grind_settings`,
 * whose tests hold the rules): the shapes go both ways.
 */
import { beforeAll, describe, expect, it } from 'vitest';
import { initTestWasm } from '#lib/testing/test-init.js';
import type { GrinderPreset } from '#lib/core/crema-core.js';
import { bagGrindSettingsView, editBagGrindSettings } from './grinder-settings';

beforeAll(async () => {
	await initTestWasm();
});

const U = 'u'.repeat(32);
const presets = [
	{ uid: U, name: 'Espresso', index: 2, blade_gap: 300, grind_rpm: 1200, feed_rpm: 30, total_grinds: 3 }
] as unknown as GrinderPreset[];

describe('the bridge to the core', () => {
	it('shows the fields and the export as choices', () => {
		const v = bagGrindSettingsView({ grindRpm: 1200, preset: { index: 2, uid: U } }, presets);
		expect(v.grindRpm).toBe(1200);
		expect(v.selected).toBe(U);
		expect(v.choices.map((c) => c.label)).toEqual(['No preset', 'Manual mode', 'Espresso']);
		expect(bagGrindSettingsView(undefined, null).choices).toHaveLength(2);
	});

	it('an edit keeps the other keys, clamps, and leaves nothing when the last part goes', () => {
		const motto = 'bookoo-motto-80';
		expect(editBagGrindSettings({ burrTemp: 1 }, { type: 'GrindRpm', content: { text: '2000' } }, motto, null)).toEqual({
			settings: { burrTemp: 1, grindRpm: 1500 },
			changed: true
		});
		expect(editBagGrindSettings({ feedRpm: 30 }, { type: 'FeedRpm', content: { text: '' } }, motto, null)).toEqual({
			settings: undefined,
			changed: true
		});
		expect(
			editBagGrindSettings(undefined, { type: 'GrindRpm', content: { text: '1200' } }, 'niche-zero', null).changed
		).toBe(false);
	});
});
