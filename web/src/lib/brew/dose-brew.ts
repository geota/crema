/**
 * `#lib/brew/dose-brew.js` — Brew's words for the dose scale (#666): the one
 * weight tile (the owner's Option A, "one dynamic chip") and the Dose
 * stepper's DoseStates line, badge and action. Display copy only: which
 * scale the tile follows is the core's `weight_chip`, and what the dose
 * follow is doing is its `DoseFollowView` (the one-scale offer included).
 */

import { DoseFollowStatus, WeightChipShows, type DoseFollowView } from '#lib/core/crema-core.js';
import { convertWeight, type WeightUnit } from '#lib/settings/index.js';

/** The wall clock's "7:38" for a Unix ms time. */
function clock(ms: number): string {
	const d = new Date(ms);
	return `${d.getHours()}:${String(d.getMinutes()).padStart(2, '0')}`;
}

/** "18.3 g" in the weight unit. */
function grams(g: number, unit: WeightUnit): string {
	const m = convertWeight(g, unit);
	return `${m.value} ${m.unit}`;
}

/** What Brew's weight tile shows. */
export interface WeightChipDisplay {
	/** The wide tile's label ("Weight", "Dose", "Cup"). */
	readonly label: string;
	/** The phone stats tile's label. */
	readonly phoneLabel: string;
	/** Which scale's weight it shows: `cup` (the shell's usual weight) or `dose`. */
	readonly scale: 'cup' | 'dose';
	/** With `scale: 'dose'`: the grams to show (the weighed dose, or the live weight). */
	readonly doseG: number | null;
	/** "weighed" beside the label, for a captured dose. */
	readonly weighed: boolean;
	/** The wide tile's line under the value, or null. */
	readonly note: string | null;
	/** The phone tile's line, or null. */
	readonly phoneNote: string | null;
}

export interface WeightChipInput {
	readonly follow: DoseFollowView | null;
	/** The dose scale's name ("Skale II"). */
	readonly doseName: string;
	/** The yield target over the weighed dose, "1:2.2", or null. */
	readonly ratio: string | null;
	/** A container is on the dose scale untared (#670): nothing to tare. */
	readonly noTare?: boolean;
}

/** Brew's one weight tile for the core's `shows` (the brew-chip mock's Option A). */
export function weightChipDisplay(shows: WeightChipShows, input: WeightChipInput): WeightChipDisplay {
	const cup = (label: string, phoneLabel: string, note: string | null, phoneNote = note) => ({
		label,
		phoneLabel,
		scale: 'cup' as const,
		doseG: null,
		weighed: false,
		note,
		phoneNote
	});
	switch (shows) {
		case WeightChipShows.Scale:
			return cup('Weight', 'Scale', null);
		case WeightChipShows.Cup:
			return cup('Cup', 'Cup', '↻ now the cup');
		case WeightChipShows.CupAfterShot:
			return cup('Cup', 'Cup', 'shot · then the dose', 'shot done');
		case WeightChipShows.DoseGone:
			return cup('Cup', 'Scale', 'dose scale gone');
		case WeightChipShows.Dose:
			return doseTile(input);
	}
}

function doseTile({ follow, doseName, ratio, noTare = false }: WeightChipInput): WeightChipDisplay {
	const live = follow?.liveG ?? null;
	const base = { label: 'Dose', phoneLabel: 'Dose', scale: 'dose' as const, weighed: false };
	switch (follow?.status) {
		case DoseFollowStatus.Captured: {
			const at = follow.capturedAtMs != null ? clock(follow.capturedAtMs) : null;
			return {
				...base,
				doseG: follow.doseG ?? live,
				weighed: true,
				note: [doseName, at, ratio].filter((p) => p != null).join(' · '),
				phoneNote: at != null ? `weighed ${at}` : 'weighed'
			};
		}
		case DoseFollowStatus.Weighing:
			return { ...base, doseG: live, note: `${doseName} · weighing…${noTare ? ' · no tare needed' : ''}`, phoneNote: 'weighing…' };
		case DoseFollowStatus.Paused:
			return { ...base, doseG: live, note: `${doseName} · following paused`, phoneNote: 'paused' };
		case DoseFollowStatus.Used:
			return {
				...base,
				doseG: live,
				note: `${doseName} · used · weigh again`,
				phoneNote: 'weigh again'
			};
		default:
			return { ...base, doseG: live, note: `${doseName} · ${noTare ? 'no tare needed' : 'tare, then weigh'}`, phoneNote: doseName };
	}
}

/** What the Dose stepper's action button does. */
export type DoseAction = 'pause' | 'resume' | 'offer';

/** The Dose stepper's dose-scale extras (the DoseStates board). */
export interface DoseStepperView {
	/** "Weighed" / "Typed" beside the label, or null. */
	readonly badge: 'Weighed' | 'Typed' | null;
	/**
	 * The line under the stepper, or null (today's card). While weighing it
	 * carries the live weight; the stepper keeps its own value, so ± steps
	 * from a stable number (owner, 2026-12-06, as Android).
	 */
	readonly line: string | null;
	/** The action button and its label, or null. */
	readonly action: { readonly kind: DoseAction; readonly label: string } | null;
}

export interface DoseStepperInput {
	readonly follow: DoseFollowView | null;
	readonly doseName: string;
	readonly unit: WeightUnit;
	/** The yield target over the weighed dose, "1:2.2", or null. */
	readonly ratio: string | null;
	/** "in Dosing cup (42.6 g) · no tare needed" (#670), or null. */
	readonly vesselLine?: string | null;
}

/** No dose scale and no offer: today's card. */
const TODAY: DoseStepperView = { badge: null, line: null, action: null };

/** The badge beside the Dose label for a follow status. */
function badgeOf(status: DoseFollowStatus | undefined): DoseStepperView['badge'] {
	if (status === DoseFollowStatus.Captured || status === DoseFollowStatus.Held) return 'Weighed';
	if (status === DoseFollowStatus.Typed) return 'Typed';
	return null;
}

/** The Dose stepper's badge, line and action for the dose follow. */
export function doseStepperView(input: DoseStepperInput): DoseStepperView {
	const { follow, doseName, unit, ratio, vesselLine = null } = input;
	if (follow === null) return TODAY;
	switch (follow.status) {
		case DoseFollowStatus.Off:
			return follow.cupOfferG != null
				? {
						badge: null,
						line: `cup scale reads a steady ${grams(follow.cupOfferG, unit)}`,
						action: { kind: 'offer', label: `Use ${grams(follow.cupOfferG, unit)} as dose` }
					}
				: TODAY;
		case DoseFollowStatus.Waiting:
			return {
				badge: null,
				line:
					follow.aboveRange === true && follow.liveG != null
						? `${grams(follow.liveG, unit)} on the scale · tare with the cup on`
						: `${doseName} · ${vesselLine ?? 'tare, then weigh'}`,
				action: null
			};
		case DoseFollowStatus.Weighing: {
			const live = follow.liveG != null ? grams(follow.liveG, unit) : null;
			return {
				badge: null,
				line: ['weighing…', live, 'holds when steady'].filter((p) => p != null).join(' · '),
				action: null
			};
		}
		case DoseFollowStatus.Captured: {
			const at = follow.capturedAtMs != null ? clock(follow.capturedAtMs) : null;
			const parts = vesselLine != null ? [doseName, vesselLine] : [doseName, at, ratio != null ? `ratio ${ratio}` : null];
			return {
				badge: 'Weighed',
				line: parts.filter((p) => p != null).join(' · '),
				action: { kind: 'pause', label: 'Pause following' }
			};
		}
		case DoseFollowStatus.Typed:
			return { badge: 'Typed', line: 'the next steady weigh replaces it', action: null };
		case DoseFollowStatus.Held:
			return {
				badge: 'Weighed',
				line: follow.doseG != null ? `next shot: ${grams(follow.doseG, unit)} weighed` : 'held for the next shot',
				action: null
			};
		case DoseFollowStatus.Used:
			return {
				badge: null,
				line:
					follow.usedAtMs != null
						? `used by the ${clock(follow.usedAtMs)} shot · weigh again`
						: 'used · weigh again',
				action: null
			};
		case DoseFollowStatus.Paused:
			return {
				badge: null,
				line: 'following paused for today',
				action: { kind: 'resume', label: 'Resume following' }
			};
		case DoseFollowStatus.Stale:
			return {
				badge: null,
				line:
					follow.capturedAtMs != null
						? `${doseName} disconnected · last weigh ${clock(follow.capturedAtMs)}`
						: `${doseName} disconnected`,
				action: null
			};
	}
}
