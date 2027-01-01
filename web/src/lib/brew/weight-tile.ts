/**
 * `#lib/brew/weight-tile.js` — Brew's weight tile, for a profile and a recipe
 * alike (Android's `WeightTile.kt`): one place for its scale, label, value,
 * note and tap. The phone's tiles and the wide page's readouts only draw it.
 */
import {
	ScaleRole,
	WeightTileAct,
	WeightTileRecipe,
	type VesselReadout,
	type WeightTileInput,
	type WeightTileTap
} from '#lib/core/crema-core.js';
import type { WeightChipDisplay } from '#lib/brew/dose-brew.js';
import { convertWeight, type WeightUnit } from '#lib/settings/index.js';
import { milkText } from '#lib/steam/copy.js';
import { weightTileTapJson } from '#lib/wasm/de1_wasm.js';

/** What a tap on a scale's weight does now: the core's rule (`weight_tile_tap`). */
export function weightTileTap(input: WeightTileInput): WeightTileTap {
	return JSON.parse(weightTileTapJson(JSON.stringify(input))) as WeightTileTap;
}

/** One scale now. */
export interface TileScale {
	readonly connected: boolean;
	readonly g: number | null;
	readonly flow: number | null;
	readonly vessel: VesselReadout | null;
	/** `vessel` without "tap to tare", for a tile that doesn't. */
	readonly quiet: VesselReadout | null;
}

type Reading = { readonly value: string; readonly unit: string };

export interface WeightTileState {
	/** Which scale Brew follows, and its words. */
	readonly chip: WeightChipDisplay;
	readonly unit: WeightUnit;
	/** What a tap depends on, besides the scale. */
	readonly now: Omit<WeightTileInput, 'scale' | 'connected'>;
	readonly cup: TileScale;
	readonly dose: TileScale;
	/** The cup's weight and flow as the page reads them: a pinned moment of the chart, or the estimate. */
	readonly page: { readonly weight: Reading; readonly flow: string; readonly pinned: boolean };
	/** The shot's own weight shows, not what the cup held before it. */
	readonly ownWeight: boolean;
	/** The shot's yield target; null with no shot to come. */
	readonly target: string | null;
	/** A live run's own scale; null for a profile, before Start and in its shot. */
	readonly run: {
		readonly onDose: boolean;
		/** On a Steam step: the milk weighed for it. */
		readonly steam: { readonly milkG: number | null } | null;
		/** What the step fills this scale to, grams: a total, or the milk asked for. Not an Add step's, which counts from where it began. */
		readonly targetG: number | null;
	} | null;
}

/** What the tile shows, and what its gestures do. */
export interface WeightTile {
	readonly role: ScaleRole;
	readonly label: string;
	readonly phoneLabel: string;
	readonly value: string;
	readonly unit: string;
	/** The phone's value with its unit, or "—". */
	readonly phoneValue: string;
	/** The phone tile's glyph is green. */
	readonly ok: boolean;
	/** The scale's flow beside it, or null for none. */
	readonly flow: string | null;
	readonly note: string | null;
	readonly phoneNote: string | null;
	readonly target: string | null;
	/** What's on the scale: the chip. */
	readonly vessel: VesselReadout | null;
	/** The vessel's line in the note's place, and what it says first. */
	readonly line: VesselReadout | null;
	readonly lead: string | null;
	readonly weighed: boolean;
	/** Not a live value: greyed. */
	readonly dimmed: boolean;
	readonly tap: WeightTileTap;
	/** Its container can be picked and its contents opened: not in a live recipe. */
	readonly picks: boolean;
	/** The dose scale's weight as this tile reads it, for the ready card's row too. */
	readonly dose: Reading;
}

const held = (v: VesselReadout | null): boolean => v?.muted === true && v.unit.endsWith('held');

export function weightTile(s: WeightTileState): WeightTile {
	const { chip, unit } = s;
	const onDose = s.run ? s.run.onDose : chip.scale === 'dose';
	const role = onDose ? ScaleRole.Dose : ScaleRole.Cup;
	const scale = onDose ? s.dose : s.cup;
	const tap = weightTileTap({ ...s.now, scale: role, connected: scale.connected });
	const live = s.now.recipe === WeightTileRecipe.Live;
	const bare = convertWeight(0, unit).unit;
	// A step's own measure, else the dose as ever. While the tile is the cup's: net of what's on the dose scale.
	const onDoseScale = s.dose.vessel;
	const doseStep = !s.page.pinned && onDoseScale?.progress != null ? onDoseScale : null;
	const plainDose = convertWeight(chip.scale === 'dose' ? chip.doseG : s.dose.g, unit);
	const doseShown = { value: (doseStep ?? (chip.scale === 'dose' ? null : onDoseScale))?.number ?? plainDose.value, unit: plainDose.unit };
	const base = { dose: doseShown, role, tap, picks: !live, vessel: live ? scale.quiet : scale.vessel, line: null, lead: null };
	if (s.run) {
		const { steam } = s.run;
		// On a Steam step the milk in the jug. Else what the run itself weighs, container and all.
		const jug = steam ? scale.vessel : null;
		// With the jug off for the steam, the scale's minus says nothing: the wide tile keeps its milk.
		const off = steam !== null && parseFloat(jug?.number ?? String(scale.g ?? 0)) < 0;
		const milk = off && steam?.milkG != null ? milkText(steam.milkG, unit).split(' ') : null;
		const m = convertWeight(scale.connected && !off ? scale.g : null, unit);
		const value = off ? '—' : (jug?.number ?? m.value);
		const flow = scale.connected && scale.flow != null && Number.isFinite(scale.flow) ? scale.flow.toFixed(1) : '—';
		return {
			...base,
			label: milk ? 'Milk' : onDose ? 'Dose' : jug ? 'Milk' : 'Weight',
			phoneLabel: onDose ? 'Dose' : 'Scale',
			value: milk?.[0] ?? value,
			unit: milk?.[1] ?? m.unit,
			phoneValue: value === '—' ? value : `${value}${bare}`,
			ok: scale.connected,
			flow: jug || milk ? null : flow,
			note: jug?.muted ? jug.line : null,
			phoneNote: null,
			target: s.run.targetG === null ? null : convertWeight(s.run.targetG, unit).value,
			weighed: false,
			dimmed: jug?.muted ?? false
		};
	}
	// Words without "tap to tare", where a tap doesn't.
	const words = tap.act === WeightTileAct.Tare && !live ? scale.vessel : (scale.quiet ?? (held(scale.vessel) ? scale.vessel : null));
	const shown = onDose ? doseStep : s.ownWeight ? null : scale.vessel;
	const plain = onDose ? doseShown : s.page.weight;
	const value = shown?.number ?? plain.value;
	return {
		...base,
		label: chip.label,
		phoneLabel: chip.phoneLabel,
		value,
		unit: shown?.unit ?? plain.unit,
		phoneValue: !onDose && !scale.connected ? '—' : `${value}${shown && !onDose ? bare : (shown?.unit ?? plain.unit)}`,
		ok: scale.connected,
		flow: onDose ? null : s.page.flow,
		note: chip.note,
		phoneNote: chip.phoneNote,
		target: s.target,
		// The dose tile's note already says "no tare needed".
		line: words && (!onDose || words.progress != null || words.warns || words.muted) ? words : null,
		lead: chip.note ?? (s.now.shot && s.target !== null ? `target ${s.target} ${s.page.weight.unit}` : null),
		weighed: chip.weighed,
		dimmed: !onDose && held(shown)
	};
}
