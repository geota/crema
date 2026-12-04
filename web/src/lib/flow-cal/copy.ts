/**
 * `#lib/flow-cal/copy` — the words flow calibration shows (#674, spec
 * `auto-flow-calibration-v2.md` §9.2–9.6), from the core's
 * {@link FlowCalView}. Pure: the Settings rows, the profile sheet, the Brew
 * chip, the cards and the toasts all read their text here, so each state
 * reads the same everywhere. The Android UI uses the same strings.
 */
import {
	FlowCalMachine,
	FlowCalMode,
	FlowCalRejection,
	FlowCalSource,
	type FlowCalHistoryEntry,
	type FlowCalProfileView,
	type FlowCalStatus,
	type FlowCalView,
	type ShotNote
} from '#lib/core/crema-core.js';

/** Thousandths as `×1.12` (two decimals, as the spec writes them). */
export function times(milli: number | null | undefined): string {
	if (milli == null || !Number.isFinite(milli) || milli <= 0) return '× —';
	return `×${(milli / 1000).toFixed(2)}`;
}

/** Thousandths as `1.12`, for the stepper and the chip's arrow form. */
export function plain(milli: number): string {
	return (milli / 1000).toFixed(2);
}

/** A change as a signed whole percent: `+12 %`, `−4 %`. */
export function percent(from: number, to: number): string {
	const p = Math.round(((to - from) / from) * 100);
	return `${p >= 0 ? '+' : '−'}${Math.abs(p)} %`;
}

/** §9.5: the full reason a shot or profile couldn't be measured. */
export function rejectionCopy(reason: FlowCalRejection): string {
	switch (reason) {
		case FlowCalRejection.NoScale:
			return 'No scale connected';
		case FlowCalRejection.ScaleDisturbed:
			return 'Scale was touched or re-zeroed';
		case FlowCalRejection.ScaleStale:
			return 'Scale stopped reporting';
		case FlowCalRejection.CupMoved:
			return 'Cup moved before the weight settled';
		case FlowCalRejection.NoSteadyWindow:
			return 'No steady stretch long enough to measure';
		case FlowCalRejection.OffTarget:
			return 'Flow held back by the pressure limit';
		case FlowCalRejection.MixedFrames:
			return 'Measured stretch mixed flow and pressure steps';
		case FlowCalRejection.RatioOutsideGuard:
			return 'Scale and machine disagreed too much';
		case FlowCalRejection.MultiplierUnknown:
			return 'Multiplier not confirmed when the shot started';
		case FlowCalRejection.NotFullyRecorded:
			return 'Shot not fully recorded on this device';
	}
}

/** §9.5: the short form after "Can't learn yet · ". */
export function rejectionShort(reason: FlowCalRejection): string {
	switch (reason) {
		case FlowCalRejection.OffTarget:
			return 'pressure limit';
		case FlowCalRejection.MixedFrames:
			return 'mixed steps';
		case FlowCalRejection.NoSteadyWindow:
			return 'no steady stretch';
		case FlowCalRejection.RatioOutsideGuard:
			return 'scale disagrees';
		default:
			return rejectionCopy(reason).toLowerCase();
	}
}

/** A day as "21 Nov". */
function day(ms: number): string {
	return new Date(ms).toLocaleDateString('en-GB', { day: 'numeric', month: 'short' });
}

/** The tone of a row's dot (§9.3): `●` copper, `●` green, `○`, `▲` amber. */
export type FlowCalTone = 'copper' | 'green' | 'plain' | 'amber';

/** A profile's row status (§9.3): its text and tone. */
export function statusLine(status: FlowCalStatus): { text: string; tone: FlowCalTone } {
	switch (status.type) {
		case 'machineDefault':
			return { text: 'Machine default', tone: 'plain' };
		case 'suggests':
			return { text: `Suggests ${times(status.content.value)}`, tone: 'copper' };
		case 'learning':
			return { text: `Learning · ${status.content.shots} of 5 shots`, tone: 'copper' };
		case 'settled':
			return { text: 'Auto · settled', tone: 'green' };
		case 'changed': {
			const { old, new: now, at_ms } = status.content;
			const arrow = old != null && now < old ? '↓' : '↑';
			const pct = old != null ? `${Math.abs(Math.round(((now - old) / old) * 100))} %` : times(now);
			const when = at_ms != null ? ` on ${day(at_ms)}` : '';
			return { text: `Auto · ${arrow} ${pct}${when}`, tone: 'copper' };
		}
		case 'applying':
			return { text: `Applies ${times(status.content.to)} when the machine is idle`, tone: 'copper' };
		case 'fixed':
			return { text: 'Fixed', tone: 'plain' };
		case 'cantLearn':
			return { text: `Can't learn yet · ${rejectionShort(status.content.reason)}`, tone: 'plain' };
		case 'pausedNoScale':
			return { text: 'Paused · no scale', tone: 'plain' };
		case 'measuringAgain':
			return { text: 'Measuring again · profile changed', tone: 'plain' };
		case 'notApplied':
			return { text: "Didn't take: the machine kept its value", tone: 'amber' };
		case 'attention':
			return { text: 'Check: changed outside Crema', tone: 'amber' };
		case 'unavailable':
			return { text: 'Not calibrated (cleaning or calibration profile)', tone: 'plain' };
	}
}

/** "Suggests ×1.12 (+12 %)" for the Settings row, with the value it moves from. */
export function suggestsLine(value: number, from: number | null | undefined): string {
	return from != null && from > 0 ? `Suggests ${times(value)} (${percent(from, value)})` : `Suggests ${times(value)}`;
}

/** The extra amber line a row adds (§9.3 P-high, P-capped), if any. */
export function flagLine(p: FlowCalProfileView, cap: number): string | null {
	if (p.aboveCap) return `Machine limit ${times(cap)}`;
	if (p.unusuallyHigh) return 'Unusually high, check your scale';
	return null;
}

/** §9.2: the line under the Auto switch. */
export function machineLine(view: FlowCalView, scaleConnected: boolean): string {
	switch (view.machine) {
		case FlowCalMachine.Bengle:
			return 'Not available for this machine yet.';
		case FlowCalMachine.NoSerial:
			return "Crema can't identify this machine, so it won't calibrate it.";
		case FlowCalMachine.NoLedger:
			return "Flow calibration couldn't load its data, so it changes nothing.";
		default:
			break;
	}
	if (!view.switchOn) {
		return "Adjust each profile's flow from what your scale measures. Needs a Bluetooth scale. Never changes during a shot.";
	}
	return scaleConnected
		? 'Learning from your scale. Profiles with a fixed value keep it.'
		: 'Connect a scale to keep learning. Learned values stay in use.';
}

/** §9.2 M-off-suggest's second line, or `null`. */
export function suggestionsLine(view: FlowCalView): string | null {
	if (view.switchOn) return null;
	const n = view.profiles.filter((p) => p.suggestion != null).length;
	if (n === 0) return null;
	return `Your scale suggests changes for ${n} profile${n === 1 ? '' : 's'}.`;
}

/** The Brew chip (§9.6.2): its label, or `null` when hidden. */
export interface ChipLabel {
	readonly full: string;
	readonly compact: string;
	readonly amber: boolean;
	/** The accessible name ("Flow calibration ×1.12, auto, settled. Open."). */
	readonly label: string;
}

/**
 * The Brew chip for the active profile. Hidden only for "Machine default"
 * (and for a machine Crema doesn't calibrate). During a shot it shows the
 * shot's multiplier and is inert.
 */
export function chip(view: FlowCalView | null): ChipLabel | null {
	if (view == null || view.machine !== FlowCalMachine.Ready) return null;
	const p = activeProfile(view);
	if (p == null) return null;
	if (view.inShot) {
		const v = times(view.shotMultiplier);
		return { full: v, compact: v, amber: false, label: `Flow calibration ${v} for this shot.` };
	}
	const read = times(view.readBack);
	const state = statusLine(p.status).text;
	const make = (full: string, compact: string, amber = false): ChipLabel => ({
		full,
		compact,
		amber,
		label: `Flow calibration ${full}, ${state}. Open.`
	});
	switch (p.status.type) {
		case 'machineDefault':
		case 'unavailable':
			return null;
		case 'suggests':
			return make(`${read} · suggestion`, `${read} •`);
		case 'learning':
			return make(`${read} · ${p.status.content.shots}/5`, `${read} ${p.status.content.shots}/5`);
		case 'applying': {
			const to = plain(p.status.content.to);
			return make(`${read} → ${to}`, `${read} → ${to}`);
		}
		case 'attention':
		case 'notApplied':
			return make(`▲ ${read} check`, `▲ ${read}`, true);
		case 'fixed':
			return make(`${read} fixed`, `${read} F`);
		default:
			return make(`${read} auto`, `${read} A`);
	}
}

/** The active profile's entry in the view. */
export function activeProfile(view: FlowCalView): FlowCalProfileView | null {
	const id = view.activeProfileId;
	return id == null ? null : (view.profiles.find((p) => p.profileId === id) ?? null);
}

/** A history entry as one line: "21 Nov · Auto ×1.06 → ×1.12 (5 shots)". */
export function historyLine(e: FlowCalHistoryEntry): string {
	const what: Record<FlowCalSource, string> = {
		[FlowCalSource.Auto]: 'Auto',
		[FlowCalSource.Fixed]: 'Fixed',
		[FlowCalSource.Undo]: 'Undo',
		[FlowCalSource.Relearn]: 'Relearn',
		[FlowCalSource.Adopted]: 'Adopted from the machine',
		[FlowCalSource.Kept]: 'Kept the machine’s value',
		[FlowCalSource.Default]: 'Machine default'
	};
	const when = e.atMs != null ? `${day(e.atMs)} · ` : '';
	const from = e.old != null ? times(e.old) : 'none';
	const to = e.new != null ? times(e.new) : 'none';
	const shots = e.shots > 0 ? ` (${e.shots} shots)` : '';
	return `${when}${what[e.source]} ${from} → ${to}${shots}`;
}

/** The sheet's two-way choice (§9.6.1): its left label. */
export function leftChoice(view: FlowCalView): string {
	return view.switchOn ? 'Auto' : `Machine default ${times(view.machineDefault)}`;
}

/** Whether a mode is the sheet's left choice (Auto, or the machine default). */
export function isLeft(mode: FlowCalMode): boolean {
	return mode === FlowCalMode.Auto || mode === FlowCalMode.Default;
}

/** §9.6.3 toast after a Fixed value is applied. */
export function fixedToast(name: string, milli: number): string {
	return `${name} fixed at ${times(milli)}`;
}

/** §9.6.3 toast after a relearn. */
export function relearnToast(name: string, milli: number | null | undefined): string {
	return `${name} will relearn from ${times(milli)}`;
}

/** §9.6.3 toast after an Auto change. */
export function autoToast(name: string, from: number | null | undefined, to: number): string {
	return `${name} flow calibration ${times(from)} → ${times(to)}`;
}

/** §9.4: the toast after the switch goes off. */
export function switchOffToast(view: FlowCalView): string {
	return `Auto flow calibration off. Profiles without a fixed value use ${times(view.machineDefault)}.`;
}

/** The toast when a change waits for the machine to go quiet. */
export const BUSY_NOTE = 'Undo will apply when the machine is idle.';

/** §9.6.1: the sheet's note during a shot. */
export const IN_SHOT_NOTE = "Can't change during a shot.";

/** §9.6.1: the sheet's footnote. */
export const FOOTNOTE = 'Belongs to this DE1. Not part of the profile.';

/** §9.6.1: the outside-change card's text. */
export function attentionText(name: string, reads: number, expects: number | null | undefined): string {
	return `The DE1 reads ${times(reads)}. ${name} expects ${times(expects)}.`;
}

/** The not-applied card's text (#739 review). */
export function notAppliedText(wanted: number, reads: number): string {
	return `Crema couldn't get ${times(wanted)} onto the machine. It still reads ${times(reads)}.`;
}

/** §9.6.1: the Keep button, which names the machine default when that is what it sets. */
export function keepLabel(reads: number, mode: FlowCalMode | null): string {
	return mode === FlowCalMode.Default || mode == null
		? `Keep ${times(reads)} as machine default`
		: `Keep ${times(reads)}`;
}

/**
 * §9.6.6: what the shot line adds after "Flow ×1.06": " auto · Counted
 * toward calibration (3 of 5)", " auto · 5th of 5. Set ‹profile› to ×1.12",
 * " auto · Not counted: ‹reason›", or " fixed". Only the profile's current
 * mode is known, so a profile now in Auto describes its shots as Auto.
 */
export function shotLineSuffix(note: ShotNote | null, mode: FlowCalMode | null, name: string): string {
	if (mode === FlowCalMode.Fixed) return ' fixed';
	if (mode !== FlowCalMode.Auto || note == null) return '';
	if (!note.counted) {
		return note.reason ? ` auto · Not counted: ${rejectionCopy(note.reason).toLowerCase()}` : ' auto';
	}
	if (note.position === 5 && note.check) {
		const v = Math.round(note.check.value * 1000);
		return note.check.change
			? ` auto · 5th of 5. Set ${name} to ${times(v)}`
			: ' auto · 5th of 5. No change needed.';
	}
	return note.position != null ? ` auto · Counted toward calibration (${note.position} of 5)` : ' auto';
}
