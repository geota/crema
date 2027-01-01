import { describe, expect, it } from 'vitest';
import { DeviceRole, ScaleRole, WeightChipShows, WeightTileAct, WeightTileRecipe, type VesselReadout } from '#lib/core/crema-core.js';
import { weightChipDisplay } from './dose-brew.js';
import { weightTile, type TileScale, type WeightTileState } from './weight-tile.js';

const NONE: TileScale = { connected: false, g: null, flow: null, vessel: null, quiet: null };
const now = (over: Partial<WeightTileState['now']> = {}): WeightTileState['now'] => ({
	shot: false, hotWater: false, recipe: WeightTileRecipe.Profile, weighsOn: DeviceRole.CupScale, waterCounting: false, handStep: false, ...over
});
const LIVE = now({ recipe: WeightTileRecipe.Live, handStep: true });
const tile = (over: Partial<WeightTileState>) =>
	weightTile({
		chip: weightChipDisplay(WeightChipShows.Scale, { follow: null, doseName: 'Example scale', ratio: null }),
		unit: 'g',
		now: now(),
		cup: { ...NONE, connected: true, g: 12, flow: 1.5 },
		dose: NONE,
		page: { weight: { value: '12.0', unit: 'g' }, flow: '1.5', pinned: false },
		ownWeight: false,
		target: '36.0',
		run: null,
		...over
	});
const jug = (number: string) => ({ number, unit: 'g milk', muted: false, line: '', chip: 'Example jug' }) as VesselReadout;

describe('weightTile', () => {
	it('a profile and a recipe before Start draw the same tile, on the dose scale too', () => {
		const dose = { ...NONE, connected: true, g: 18 };
		const chip = weightChipDisplay(WeightChipShows.Dose, { follow: null, doseName: 'Example scale', ratio: null });
		const profile = tile({ chip, dose });
		expect([profile.role, profile.label, profile.tap.act]).toEqual([ScaleRole.Dose, 'Dose', WeightTileAct.Tare]);
		expect(tile({ chip, dose, now: now({ recipe: WeightTileRecipe.Before }) })).toEqual(profile);
		const jugOn = { ...dose, g: 60.9, vessel: { ...jug('18.3'), progress: 0.5 } };
		const net = tile({ chip, dose: jugOn });
		expect([net.value, net.dose.value]).toEqual(['18.3', '18.3']);
		// The ready card's row has it while the tile is the cup's too.
		expect(tile({ dose: jugOn }).dose).toEqual({ value: '18.3', unit: 'g' });
	});

	it("a live run's tile is the scale it weighs on, and never the other in its place", () => {
		const onDose = { now: { ...LIVE, weighsOn: DeviceRole.DoseScale }, run: { onDose: true, steam: null, targetG: 150 } };
		const t = tile({ ...onDose, dose: { ...NONE, connected: true, g: 96, flow: 4.2 } });
		expect([t.label, t.value, t.unit, t.flow, t.phoneValue]).toEqual(['Dose', '96.0', 'g', '4.2', '96.0g']);
		expect([t.target, tile({ now: LIVE, run: { onDose: false, steam: null, targetG: null } }).target]).toEqual(['150.0', null]);
		expect([t.tap.act, t.picks]).toEqual([WeightTileAct.Recipe, false]);
		const gone = tile(onDose);
		expect([gone.label, gone.value, gone.flow, gone.tap.act]).toEqual(['Dose', '—', '—', WeightTileAct.Nothing]);
	});

	it('on a Steam step it is the milk in the jug, and with the jug off the milk weighed', () => {
		const at = (number: string, g: number, onDose = false) => {
			const scale = { ...NONE, connected: true, g, vessel: jug(number) };
			return tile({ now: { ...LIVE, handStep: false }, [onDose ? 'dose' : 'cup']: scale, run: { onDose, steam: { milkG: 128 }, targetG: 130 } });
		};
		expect([at('96.0', 322).label, at('96.0', 322).value]).toEqual(['Milk', '96.0']);
		expect(at('96.0', 322).target).toBe('130.0');
		expect([at('96.0', 322, true).label, at('96.0', 322, true).value]).toEqual(['Dose', '96.0']);
		const off = at('-226.0', -226);
		expect([off.label, off.value, off.unit, off.phoneLabel, off.phoneValue]).toEqual(['Milk', '128', 'g', 'Scale', '—']);
	});
});
