/**
 * The words of steam from milk weight (#848), as drawn in
 * `planning/designs/steam/steam.html` and shared with Android
 * (`SteamMilkCopy.kt`). "Not set" always means the user's own time stays on
 * the DE1.
 */
import { CalibrationSource, SteamMilkStatus, SteamNotSet, type CalibrationPoint, type SteamMilkNote, type SteamMilkView, type SteamRunView } from '#lib/core/crema-core.js';
import { settingCopy } from '#lib/core/setting-copy.js';
import { convertTemp, formatWeight, type TempUnit, type WeightUnit } from '#lib/settings/index.js';

/** Milk as its text: whole grams, or ounces. */
export function milkText(grams: number | null | undefined, unit: WeightUnit): string {
	return unit === 'oz' ? formatWeight(grams, unit) : `${grams == null ? '—' : Math.round(grams)} g`;
}

/** A steam time as its text: whole seconds. */
export const secondsText = (seconds: number): string => `${Math.round(seconds)} s`;

/** "1.2 ml/s". */
export const flowText = (mlS: number | null | undefined): string => `${mlS == null ? '—' : mlS.toFixed(1)} ml/s`;

/** The line under the Steam card's stepper. */
export interface SteamLine {
	text: string;
	tone: 'quiet' | 'set' | 'warn';
	/** "Calibrate" follows the text and opens the sheet. */
	calibrate?: boolean;
}

/**
 * The Steam card's line, or null when there is nothing to say. `jug` is the
 * container on the scale; `steaming` tells a weigh that waits for this steam
 * to end from one whose write is on its way; `nowMs` is the core's clock.
 */
export function steamLine(view: SteamMilkView, jug: string | null, unit: WeightUnit, steaming: boolean, nowMs: number): SteamLine | null {
	const milk = milkText(view.milkG, unit);
	const quiet = (text: string): SteamLine => ({ text, tone: 'quiet' });
	const warn = (text: string): SteamLine => ({ text, tone: 'warn' });
	if (view.neededS != null && (view.status === SteamMilkStatus.Set || view.status === SteamMilkStatus.Waiting)) {
		return warn(`${milk} milk needs ${secondsText(view.neededS)}. 120 s is the most.`);
	}
	switch (view.status) {
		case SteamMilkStatus.Off:
		case SteamMilkStatus.Recipe:
			return null;
		case SteamMilkStatus.SteamOff:
			return quiet('Steam is off, so nothing is set.');
		case SteamMilkStatus.NoMilk:
			return view.appliedMilkG == null ? null : quiet(`Set for ${milkText(view.appliedMilkG, unit)} milk${agoText(view.appliedAtMs, nowMs)}`);
		case SteamMilkStatus.Weighing:
			return quiet(`${milk} milk · weighing…`);
		case SteamMilkStatus.TooLittle:
			return quiet(`${milk} milk is too little. Not set.`);
		case SteamMilkStatus.OverCapacity:
			return warn(`${milk} is more than ${jug ?? 'the jug'} holds. Not set.`);
		case SteamMilkStatus.NotCalibrated:
			return { ...quiet(`${milk} milk`), calibrate: true };
		case SteamMilkStatus.FlowNotCalibrated:
			return { ...warn(`${flowText(view.flowMlS)} isn’t calibrated`), calibrate: true };
		case SteamMilkStatus.Waiting:
			return quiet(steaming ? `${milk} milk · set after this steam` : `${milk} milk`);
		case SteamMilkStatus.Set:
			return { text: `Set for ${milkText(view.appliedMilkG ?? view.milkG, unit)} milk`, tone: 'set' };
		case SteamMilkStatus.Manual:
			return quiet('Typed. The next milk weigh sets it again.');
	}
}

/** ", 12 min ago" for a time set a minute or more before `now`; else nothing. */
export function agoText(at: number | null | undefined, now: number): string {
	const minutes = at == null ? 0 : Math.floor((now - at) / 60_000);
	if (minutes < 1) return '';
	return minutes < 60 ? `, ${minutes} min ago` : `, ${Math.floor(minutes / 60)} h ago`;
}

/** Brew's note after a milk weigh. */
export interface NoteText {
	title: string;
	/** Why no time is set; null when one is. */
	reason: string | null;
	/** "Calibrate" follows the reason and opens the sheet. */
	calibrate: boolean;
}

/** "Steam set · 34 s", or "Steam time not set" and why. */
export function noteText(note: SteamMilkNote, jug: string | null, flowMlS: number | null | undefined, unit: WeightUnit): NoteText {
	const milk = milkText(note.milkG, unit);
	const notSet = (reason: string, calibrate = false): NoteText => ({ title: 'Steam time not set', reason, calibrate });
	switch (note.notSet) {
		case undefined:
		case null:
			return { title: `Steam set · ${secondsText(note.seconds ?? 0)}`, reason: null, calibrate: false };
		case SteamNotSet.SteamOff:
			return notSet('Steam is off.');
		case SteamNotSet.TooLittle:
			return notSet(`${milk} milk is too little.`);
		case SteamNotSet.OverCapacity:
			return notSet(`${milk} is more than ${jug ?? 'the jug'} holds.`);
		case SteamNotSet.NotCalibrated:
			return notSet(settingCopy('steamNotCalibrated').sub, true);
		case SteamNotSet.FlowNotCalibrated:
			return notSet(`${flowText(flowMlS)} isn’t calibrated.`, true);
	}
}

/** "142 g milk · stops at 34 s", without what isn't known. */
export function runText(run: SteamRunView, unit: WeightUnit): string {
	const milk = run.milkG == null ? null : `${milkText(run.milkG, unit)} milk`;
	if (run.stopsAtS == null) return milk ?? '';
	const at = `at ${secondsText(run.stopsAtS)}`;
	return milk ? `${milk} · stops ${at}` : `Stops ${at}`;
}

/** "Add a flow"'s line: what Crema does between and outside the calibrated flows. */
export function addFlowSub(flows: number[]): string {
	if (flows.length === 0) return 'Steam a weighed jug once, and Crema works out the rest.';
	if (flows.length === 1) return settingCopy('steamOneFlow').sub.replace('{flow}', flows[0].toFixed(1));
	return `Crema works out flows between ${Math.min(...flows).toFixed(1)} and ${flowText(Math.max(...flows))}. Outside them it leaves your own time alone.`;
}

/** "2 points · 142 g steams for 34 s". */
export function flowSub(points: number, seconds: number | null | undefined, milkG: number | null | undefined, unit: WeightUnit): string {
	const count = points === 1 ? '1 point' : `${points} points`;
	return milkG == null || seconds == null ? count : `${count} · ${milkText(milkG, unit)} steams for ${secondsText(seconds)}`;
}

/** "≈ 60 °C": a finish is the user's guess, so it always reads as about. */
export function finishText(finishC: number, unit: TempUnit): string {
	const t = convertTemp(finishC, unit);
	return `≈ ${Math.round(Number(t.value))} ${t.unit}`;
}

/** "Steamed 19 Dec · ≈ 60 °C" under a point in the Edit list. */
export function pointSub(point: CalibrationPoint, unit: TempUnit): string {
	const how = { [CalibrationSource.Guided]: 'Steamed', [CalibrationSource.Typed]: 'Typed', [CalibrationSource.Learned]: 'Learned' }[point.source];
	const date = new Date(point.atMs).toLocaleDateString('en-GB', { day: 'numeric', month: 'short' });
	return `${point.atMs > 0 ? `${how} ${date}` : how} · ${finishText(point.finishC, unit)}`;
}
