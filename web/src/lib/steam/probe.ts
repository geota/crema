/**
 * The words of the milk probe's steam stop (#857), as drawn in
 * `planning/designs/milk-probe/milk-probe.html`. The probe is alpha; the
 * steam timer is always behind it.
 */
import { MilkProbeStatus, MilkStopCause, MilkStopPath, ProbeSource, type MilkProbeRecord, type MilkProbeView } from '#lib/core/crema-core.js';
import type { ThermometerProblem } from '#lib/ble/thermometer.js';
import { convertTemp, type TempUnit } from '#lib/settings/index.js';
import { secondsText, tempText } from './copy.js';

const NAMES: Record<ProbeSource, string> = {
	[ProbeSource.BengleWired]: 'Bengle’s own probe',
	[ProbeSource.DecentTemp]: 'Decent Temp',
	[ProbeSource.Meater]: 'MEATER'
};
/** The core's model ids, for a thermometer that is connected but hasn't read yet. */
const MODELS: Record<string, ProbeSource> = { 'decent-temp': ProbeSource.DecentTemp, meater: ProbeSource.Meater };

/** "Decent Temp"; "Milk probe" while nobody has said which. */
export function probeName(source: ProbeSource | null | undefined, model: string | null = null): string {
	const known = source ?? (model === null ? undefined : MODELS[model]);
	return known === undefined ? 'Milk probe' : NAMES[known];
}

/** "5 °C", or a dash while there is no fresh reading. */
export const milkTemp = (c: number | null | undefined, unit: TempUnit): string => (c == null ? '—' : tempText(c, unit));

/** A running steam with a probe in charge, or meant to be. */
export interface ProbeRun {
	/** The milk's temperature leads the card; else the seconds do, as with no probe. */
	leads: boolean;
	/** The target is reached and Crema can't stop this machine. */
	stopNow: boolean;
	reading: string;
	to: string;
	/** The bar, 0 to 100. */
	pct: number;
	/** "5 s sooner than 60 °C, this steam only". */
	sooner: string | null;
	note: string | null;
	/** The note is a problem with the probe. */
	warn: boolean;
	/** The Bengle stops it by itself. */
	firmware: boolean;
}

/** Milk from the fridge: where the bar starts, °C. */
const COLD_C = 5;

/** What the steaming card shows of the probe; null when it has no part in this steam. */
export function probeRun(view: MilkProbeView | null, stopsAtS: number | null, unit: TempUnit): ProbeRun | null {
	if (!view || view.status === MilkProbeStatus.NoProbe || view.status === MilkProbeStatus.Off || view.path === MilkStopPath.Off || view.targetC == null) return null;
	const { status, milkC, targetC } = view;
	const at = stopsAtS === null ? null : secondsText(stopsAtS);
	const stops = at === null ? 'Stops on the timer.' : `Stops at ${at}.`;
	const run: ProbeRun = {
		leads: true,
		stopNow: status === MilkProbeStatus.StopNow,
		reading: milkTemp(milkC, unit),
		to: tempText(targetC, unit),
		pct: milkC == null ? 0 : Math.max(0, Math.min(100, ((milkC - COLD_C) / (targetC - COLD_C)) * 100)),
		sooner: view.soonerS == null || view.soonerThanC == null ? null : `${secondsText(view.soonerS)} sooner than ${tempText(view.soonerThanC, unit)}, this steam only`,
		note: view.firmwarePending ? 'The Bengle takes over from the next steam.' : null,
		warn: false,
		firmware: view.path === MilkStopPath.Firmware
	};
	const onTimer = (note: string): ProbeRun => ({ ...run, leads: false, note, warn: true });
	switch (status) {
		case MilkProbeStatus.ProbeLost:
			return onTimer(at === null ? 'Probe lost. The timer stops it.' : `Probe lost. The timer stops it at ${at}.`);
		case MilkProbeStatus.ReadingDropped:
			return onTimer(`Is the probe out of the milk? ${stops}`);
		case MilkProbeStatus.ProbeHot:
			return onTimer(`Probe already at ${milkTemp(milkC, unit)}. ${stops}`);
		case MilkProbeStatus.Stale:
		case MilkProbeStatus.NoReading:
			return { ...run, note: `No new reading · timer backstop${at === null ? '' : ` at ${at}`}`, warn: true };
		default:
			return run;
	}
}

/** After a steam the probe was to stop: "Stopped at 60 °C · peaked 63 °C". Null for any other. */
export function probeDone(record: MilkProbeRecord | null, steamingS: number | null, unit: TempUnit): { title: string; sub: string | null } | null {
	const { target_c: target, reading_at_stop_c: at, peak_after_stop_c: peak, stop } = record ?? {};
	if (target == null || at == null) return null;
	const shown = (c: number): number => Math.round(Number(convertTemp(c, unit).value));
	if (stop === MilkStopCause.Timer && shown(at) < shown(target)) {
		return {
			title: `The timer stopped it${steamingS === null ? '' : ` at ${secondsText(steamingS)}`}`,
			sub: `The milk was at ${tempText(at, unit)}, not ${tempText(target, unit)}.`
		};
	}
	return { title: `Stopped at ${tempText(at, unit)}${peak == null ? '' : ` · peaked ${tempText(peak, unit)}`}`, sub: null };
}

/** "Timer backstop at 44 s". */
export const backstopText = (view: MilkProbeView): string => (view.timerS == null ? 'Timer backstop' : `Timer backstop at ${secondsText(view.timerS)}`);

/** Why the probe's link ended with no retry; null when it didn't. */
export function probeProblemText(problem: ThermometerProblem | null): string | null {
	switch (problem?.kind) {
		case undefined:
			return null;
		case 'not-found':
			return 'No probe picked. Make sure it’s on and not connected to its maker’s app, then try again.';
		case 'no-answer':
			return 'The probe didn’t answer. Close its maker’s app, turn the probe off and on, and try again.';
		case 'no-data':
			return 'The probe stopped sending. Check it’s on and not connected to another app, then connect again.';
		case 'failed':
			return `Couldn’t connect (${problem.step}): ${problem.message}`;
	}
}
