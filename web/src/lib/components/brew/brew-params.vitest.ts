/**
 * The Quick Sheet's brew overrides and their lifecycle (AC-F6.5, web half):
 * kept apart from the saved profile, cleared when the profile changes, and
 * cleared when dialled back to the profile's own value — with the core's rule
 * (`normalizeCupChanges`) agreeing with the sheet.
 */

import { describe, expect, it } from 'vitest';
import { flushSync } from 'svelte';
import { ReactiveBox } from '#lib/testing/reactive-box.svelte.js';
import {
	blankProfile,
	brewTempRange,
	normalizeCupChanges,
	preinfusionSeconds,
	type CremaProfile
} from '#lib/profiles/index.js';
import { BrewParamState, type BrewParamSeed } from './brew-params.svelte';

function profileAt(brewTemp: number, name: string): CremaProfile {
	const p = blankProfile();
	return { ...p, name, brewTemp, segments: p.segments.map((s) => ({ ...s, temp: brewTemp })) };
}

/** The dashboard's seed: the core's anchor and pre-infusion total. */
function seedOf(p: CremaProfile): BrewParamSeed {
	return {
		dose: p.dose,
		yield: p.yieldOut,
		brewTemp: brewTempRange(p).anchor,
		preinf: preinfusionSeconds(p)
	};
}

function sheet(active: ReactiveBox<CremaProfile>): BrewParamState {
	return new BrewParamState(
		() => seedOf(active.value),
		undefined,
		undefined,
		() => brewTempRange(active.value)
	);
}

describe('brew overrides (AC-F6.5)', () => {
	it('f6_5 a profile change clears the override', () => {
		const active = new ReactiveBox(profileAt(92, 'A'));
		const params = sheet(active);
		params.set('brewTemp', 94.5);
		expect(params.qcOverrides()).toEqual({ brewTemp: 94.5 });
		expect(params.brewTempOffset()).toBeCloseTo(2.5);

		active.value = profileAt(90, 'B');
		flushSync();
		expect(params.current.brewTemp).toBe(90);
		expect(params.qcOverrides()).toEqual({});
		expect(params.isOverridden('brewTemp')).toBe(false);
	});

	it('f6_5 dialling back to the profile clears the override, in the sheet and in the core', () => {
		const active = new ReactiveBox(profileAt(93, 'A'));
		const params = sheet(active);
		params.set('brewTemp', 95);
		params.set('brewTemp', 93);
		expect(params.qcOverrides()).toEqual({});
		expect(normalizeCupChanges(active.value, { brewTemp: 93 })).toEqual({});
		// The dial's Reset puts it back too.
		params.set('brewTemp', 96);
		params.resetKey('brewTemp');
		expect(params.isOverridden('brewTemp')).toBe(false);
	});

	it('the dial is bounded by the core range for the active profile', () => {
		const active = new ReactiveBox(profileAt(95, 'Hot'));
		const params = sheet(active);
		// Every step at 95 °C: the dial can reach 100 and no further; a value
		// beyond the core's bounds is refused.
		expect(params.brewTempBounds().max).toBe(100);
		expect(normalizeCupChanges(active.value, { brewTemp: 104 })).toEqual({});
		// A later step at 98 °C leaves 2 °C of room: 99 is clamped to 97.
		const hotter = profileAt(95, 'Hotter');
		hotter.segments = hotter.segments.map((s, i) => (i === 1 ? { ...s, temp: 98 } : s));
		active.value = hotter;
		expect(params.brewTempBounds().max).toBe(97);
		expect(normalizeCupChanges(hotter, { brewTemp: 99 })).toEqual({ brewTemp: 97 });
	});
});

describe('this cup lives in the core (F7, #662)', () => {
	it('a dial mounted again shows the core\'s cup, and an edit goes to its setter', () => {
		const active = new ReactiveBox(profileAt(92, 'A'));
		const idA = active.value.id;
		// The core's cup for the active profile: what its setters write.
		const cup = new ReactiveBox<{ profileId: string; brewTemp?: number }>({ profileId: idA });
		const writes: Array<[string, number | null]> = [];
		const resolvedSeed = (): BrewParamSeed => {
			const below = seedOf(active.value);
			const c = cup.value.profileId === active.value.id ? cup.value : { profileId: '' };
			return { ...below, ...(c.brewTemp !== undefined ? { brewTemp: c.brewTemp } : {}) };
		};
		const mount = () =>
			new BrewParamState(
				resolvedSeed,
				undefined,
				undefined,
				() => brewTempRange(active.value),
				undefined,
				{
					fromCup: (k) =>
						k === 'brewTemp' &&
						cup.value.profileId === active.value.id &&
						cup.value.brewTemp !== undefined,
					write: (k, v) => {
						writes.push([k, v]);
						if (k === 'brewTemp')
							cup.value = { profileId: active.value.id, brewTemp: v ?? undefined };
					},
					reset: () => (cup.value = { profileId: active.value.id }),
					below: () => seedOf(active.value),
					changes: () =>
						cup.value.profileId === active.value.id && cup.value.brewTemp !== undefined
							? { brewTemp: cup.value.brewTemp }
							: {},
					yieldTarget: () => null,
					setYieldMode: () => {},
					writeRatio: () => {}
				}
			);

		// The dial moves: the edit goes to the core's cup setter.
		const first = mount();
		first.set('brewTemp', 94.5);
		expect(writes).toEqual([['brewTemp', 94.5]]);

		// Leaving Brew drops the component; coming back mounts a new dial.
		const again = mount();
		expect(again.current.brewTemp).toBe(94.5);
		expect(again.qcOverrides()).toEqual({ brewTemp: 94.5 });
		expect(again.isOverridden('brewTemp')).toBe(true);
		// ↺ clears it in the core.
		again.resetKey('brewTemp');
		expect(writes.at(-1)).toEqual(['brewTemp', null]);
		flushSync();
		expect(again.current.brewTemp).toBe(92);

		// Another profile: the core's cup was on the old one — none.
		cup.value = { profileId: idA, brewTemp: 94.5 };
		active.value = profileAt(90, 'B');
		flushSync();
		expect(again.current.brewTemp).toBe(90);
		expect(again.qcOverrides()).toEqual({});
	});
});
