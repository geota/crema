/**
 * The words of steam from milk weight (#848), as drawn in
 * `planning/designs/steam/steam.html` and shared with Android
 * (`SteamMilkCopy.kt`). "Not set" always means the user's own time stays on
 * the DE1.
 */
import { CalibrationSource, SteamMilkStatus, SteamNotSet, SteamTimeSource, type CalibrationPoint, type StepDetail, type SteamMilkNote, type SteamMilkView, type SteamRunView, type SteamStepTime, type SteamStepView } from '#lib/core/crema-core.js';
import { settingCopy } from '#lib/core/setting-copy.js';
import { convertTemp, formatWeight, type TempUnit, type WeightUnit } from '#lib/settings/index.js';
import { steamStepOptions } from './step-options.js';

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

/** A recipe's Steam step as it is stored (#856). */
export type SteamStepDetail = Extract<StepDetail, { type: 'steam' }>['content'];

/** A milk's name: one this Crema doesn't know reads as it is stored. */
export function milkName(milk: string | null | undefined): string {
	const { milks } = steamStepOptions();
	return milk == null ? milks[0].name : (milks.find((m) => m.id === milk)?.name ?? milk);
}

/** Whether the calibration gives a step its time, for its milk. */
export const timedByMilk = (time: SteamStepTime): boolean => time.source === SteamTimeSource.Weighed || time.source === SteamTimeSource.Planned;

/** "Oat · Small jug": the second line of a Steam step by milk. */
export const stepMilkLine = (d: SteamStepDetail, jug: string | null): string | null =>
	d.milkG == null ? null : [milkName(d.milk), jug].filter(Boolean).join(' · ');

/** The editor's line under a Steam step: its milk, finish and jug, and where its time comes from. */
export function stepEditLine(d: SteamStepDetail, time: SteamStepTime | null, jug: string | null, unit: TempUnit): string {
	const seconds = time?.seconds == null ? null : secondsText(time.seconds);
	const from =
		!time || seconds === null ? null
			: timedByMilk(time) ? `≈ ${seconds} from your calibration`
			: time.source === SteamTimeSource.Machine ? `${seconds}, the machine’s`
			: d.milkG == null ? null : seconds;
	return [
		d.milkG == null ? null : milkName(d.milk),
		d.milkG == null || d.finishC == null ? null : `finish ${finishText(d.finishC, unit)}`,
		d.milkG == null ? null : jug,
		from,
		d.steamTempC == null ? null : `heater ${tempText(d.steamTempC, unit)}`
	]
		.filter(Boolean)
		.join(' · ');
}

/** Why a step's milk sets no time, for the editor; null when it does or that isn't known. */
export function stepReason(d: SteamStepDetail, time: SteamStepTime, jug: string | null, flowMlS: number | null | undefined, unit: WeightUnit): SteamLine | null {
	const milk = milkText(d.milkG, unit);
	const instead = 'It steams for this time instead.';
	switch (time.notSet) {
		case undefined:
		case null:
		case SteamNotSet.SteamOff:
			return time.neededS == null ? null : { text: `${milk} milk needs ${secondsText(time.neededS)}. 120 s is the most.`, tone: 'warn' };
		case SteamNotSet.TooLittle:
			return { text: `${milk} milk is too little to set a time. ${instead}`, tone: 'quiet' };
		case SteamNotSet.OverCapacity:
			return { text: `${milk} is more than ${jug ?? 'the jug'} holds, so the milk won’t set a time. ${instead}`, tone: 'warn' };
		case SteamNotSet.NotCalibrated:
			return { text: `Not calibrated, so the milk can’t set the time yet. ${instead}`, tone: 'quiet', calibrate: true };
		case SteamNotSet.FlowNotCalibrated:
			return { text: `${flowText(flowMlS)} isn’t calibrated. ${instead}`, tone: 'quiet', calibrate: true };
	}
}

/** The runner's card for the Steam step that is current, before it steams. */
export interface StepCard {
	/** Pouring the milk, its time set, none set from the milk, or a step for a time. */
	kind: 'weigh' | 'set' | 'notSet' | 'time';
	title: string;
	sub: string;
	/** "Calibrate" follows the line. */
	calibrate: boolean;
	/** The milk is in: the wand next. */
	ready: boolean;
}

/** What {@link stepCard} needs beside the step. */
export interface StepCardFacts {
	/** The jug the milk was weighed in, else the step's. */
	jug: string | null;
	/** A scale is connected: milk is weighed on either. */
	scale: boolean;
	/** "Steam from milk weight": off, no milk is weighed. */
	fromMilk: boolean;
	/** The steam heater while it is still warming, °C. */
	heater: { c: number; targetC: number } | null;
	flowMlS: number | null | undefined;
	weight: WeightUnit;
	temp: TempUnit;
}

/** The milk a step asks for in this cup, grams: what was set, else the recipe's. */
export const stepMilkG = (step: SteamStepView, d: SteamStepDetail): number | undefined => step.setMilkG ?? d.milkG;

/** The Steam card's line while a recipe's Steam step sets it (#1207, settings-layering §4.1). */
export interface CupSteamLine {
	text: string;
	/** What ↺ goes back to, while something is set for this cup. */
	backTo: string | null;
}

/** "150 g milk for this cup · Flat white’s 130 g milk", or whose value it is and its time. */
export function cupSteamLine(step: SteamStepView, d: SteamStepDetail, recipe: string, unit: WeightUnit): CupSteamLine {
	const own =
		d.milkG != null ? `${recipe}’s ${milkText(d.milkG, unit)} milk`
			: d.steamS != null ? `${recipe}’s ${secondsText(d.steamS)}`
			: 'the machine’s time';
	const set = step.setMilkG != null ? `${milkText(step.setMilkG, unit)} milk` : step.setS != null ? secondsText(step.setS) : null;
	if (set !== null) return { text: `${set} for this cup · ${own}`, backTo: own };
	const from = step.milkG == null ? own : `${milkText(step.milkG, unit)} milk`;
	const time = step.time.seconds == null || (d.milkG == null && d.steamS != null) ? null : secondsText(step.time.seconds);
	const text = [from, time].filter(Boolean).join(' · ');
	return { text: text[0].toUpperCase() + text.slice(1), backTo: null };
}

export function stepCard(step: SteamStepView, d: SteamStepDetail, f: StepCardFacts): StepCard {
	const { time } = step;
	const planned = milkText(stepMilkG(step, d), f.weight);
	const seconds = time.seconds == null ? null : secondsText(time.seconds);
	const typed = time.source === SteamTimeSource.Typed;
	const whose = typed ? 'the time set for this cup' : time.source === SteamTimeSource.Machine ? 'the machine’s time' : 'this recipe’s time';
	if (!typed && time.notSet !== SteamNotSet.SteamOff && d.milkG != null && step.milkG == null && f.scale && f.fromMilk) {
		const heater = f.heater ? `steam heater at ${degrees(f.heater.c, f.temp)} of ${tempText(f.heater.targetC, f.temp)}` : null;
		return { kind: 'weigh', title: `Add ${planned} milk`, sub: [f.jug, heater].filter(Boolean).join(' · '), calibrate: false, ready: false };
	}
	if (time.notSet != null) {
		const milkG = step.milkG ?? stepMilkG(step, d) ?? 0;
		const note = noteText({ milkG, containerId: '', notSet: time.notSet }, f.jug, f.flowMlS, f.weight);
		const stops = time.notSet === SteamNotSet.SteamOff || seconds === null ? null : `It stops at ${seconds}, ${whose}.`;
		return { kind: 'notSet', title: note.title, sub: [note.reason, stops].filter(Boolean).join(' '), calibrate: note.calibrate, ready: note.calibrate };
	}
	if (!timedByMilk(time)) {
		const sub = typed ? 'Set for this cup.' : d.milkG == null && time.source === SteamTimeSource.Step ? 'The recipe’s time.' : `${whose[0].toUpperCase()}${whose.slice(1)}.`;
		return { kind: 'time', title: seconds === null ? 'Steam' : `Steam for ${seconds}`, sub, calibrate: false, ready: true };
	}
	const milk = `${milkText(step.milkG ?? stepMilkG(step, d), f.weight)} milk`;
	const its = step.setMilkG == null ? 'the recipe’s' : 'this cup’s';
	const sub =
		time.neededS != null ? `${milk} needs ${secondsText(time.neededS)}. 120 s is the most.`
			: step.milkG != null ? (f.jug ? `${milk} in ${f.jug}` : milk)
			: `${f.scale ? 'Steam from milk weight is off' : 'No scale'}, so ${step.onDe1 ? 'it’s set' : 'this is'} for ${its} ${planned} milk.`;
	// "Set" only once the DE1 holds it.
	return { kind: step.onDe1 ? 'set' : 'time', title: step.onDe1 ? `Steam set · ${seconds}` : `Steam for ${seconds}`, sub, calibrate: false, ready: true };
}

/** A recipe's Steam step as Brew's lead card shows it before it steams (recipe-brew-page.md §3). */
export interface StepLead {
	/** The milk is being weighed: its figure is the jug's, against `of`. */
	weigh: boolean;
	/** What to do; null for the usual "Wand in the milk, then start steam". */
	title: string | null;
	/** The time set, whole seconds; null when it isn't known, or while the milk is weighed. */
	seconds: number | null;
	/** Beside the figure: "of 200 g milk", "for 201 g milk", "the machine’s time". */
	of: string;
	line: string;
	/** The line says why the milk set no time. */
	warn: boolean;
	/** Why it isn't ready to steam, to lead with ("Steam is off"); null when it is, or while the milk is weighed. */
	why: string | null;
	/** What that leaves undone: "Steam time not set". */
	unset: string;
	calibrate: boolean;
}

/** {@link stepCard}'s facts as the lead card draws them. */
export function stepLead(step: SteamStepView, d: SteamStepDetail, f: StepCardFacts): StepLead {
	const card = stepCard(step, d, f);
	const { time } = step;
	const seconds = time.seconds == null ? null : Math.round(time.seconds);
	const milk = `${milkText(step.milkG ?? stepMilkG(step, d), f.weight)} milk`;
	const whose = time.source === SteamTimeSource.Typed ? 'the time set for this cup' : time.source === SteamTimeSource.Machine ? 'the machine’s time' : 'this recipe’s time';
	const lead: StepLead = { weigh: false, title: null, seconds, of: '', line: card.sub, warn: false, why: null, unset: '', calibrate: card.calibrate };
	switch (card.kind) {
		case 'weigh':
			return { ...lead, weigh: true, title: 'Add milk to the jug', seconds: null, of: `of ${milk}` };
		case 'notSet': {
			const off = time.notSet === SteamNotSet.SteamOff;
			const { reason } = noteText({ milkG: step.milkG ?? stepMilkG(step, d) ?? 0, containerId: '', notSet: time.notSet! }, f.jug, f.flowMlS, f.weight);
			const line = card.calibrate && time.notSet === SteamNotSet.NotCalibrated ? 'Not set from the milk: steam isn’t calibrated yet.' : `${card.title}. ${reason}`;
			const why = card.ready ? null : (reason?.replace(/\.$/, '') ?? card.title);
			return { ...lead, seconds: off ? null : seconds, of: off || seconds === null ? '' : whose, line, warn: true, why, unset: card.title };
		}
		case 'set':
		case 'time':
			if (!timedByMilk(time)) return { ...lead, of: seconds === null ? '' : whose, line: '' };
			return { ...lead, of: `for ${milk}`, line: step.milkG != null && step.onDe1 && time.neededS == null ? 'Set on the DE1 from the milk weight.' : card.sub };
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

/** Whole degrees, without the unit. */
const degrees = (c: number, unit: TempUnit): number => Math.round(Number(convertTemp(c, unit).value));
/** "148 °C". */
export const tempText = (c: number, unit: TempUnit): string => `${degrees(c, unit)} ${convertTemp(c, unit).unit}`;

/** "≈ 60 °C": a finish is the user's guess, so it always reads as about. */
export function finishText(finishC: number, unit: TempUnit): string {
	return `≈ ${tempText(finishC, unit)}`;
}

/** "Steamed 19 Dec · ≈ 60 °C" under a point in the Edit list. */
export function pointSub(point: CalibrationPoint, unit: TempUnit): string {
	const how = { [CalibrationSource.Guided]: 'Steamed', [CalibrationSource.Typed]: 'Typed', [CalibrationSource.Learned]: 'Learned' }[point.source];
	const date = new Date(point.atMs).toLocaleDateString('en-GB', { day: 'numeric', month: 'short' });
	return `${point.atMs > 0 ? `${how} ${date}` : how} · ${finishText(point.finishC, unit)}`;
}
