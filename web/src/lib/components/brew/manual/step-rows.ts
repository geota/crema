/**
 * A recipe's steps as Brew lists them (recipe-brew-page.md §3): before Start,
 * beside the shot, under the lead card and on the Done card. A step to come
 * shows what it asks for; a finished one what was recorded, never its target.
 */
import { RunLead, StepKindName, StepStatus, TargetMode, WaterFollowKind, WaterMode, type RecipeRunView, type RecipeShotView, type SteamStepView, type StepResult, type StepView } from '#lib/core/crema-core.js';
import type { FinishedRun } from '#lib/brew/recipe-run.svelte.js';
import { mss, readingText, stepTitle, targetText } from '#lib/brew/lead-card.js';
import { convertWeight, getSettingsStore } from '#lib/settings/index.js';
import { milkName, milkText, secondsText, tempText } from '#lib/steam/copy.js';
import { jugName } from '#lib/steam/jug.js';
import { getSteamMilkStore } from '#lib/steam/store.svelte.js';

/** One row as drawn. */
export interface StepRow {
	kind: StepKindName | undefined;
	label: string;
	/** At the row's end: "36 g", "3:00". */
	amount: string;
	/** Under the label: "Classic 9 bar", "3 × the shot · 90 °C". */
	note: string;
	/** It is finished: a tick in place of its icon. */
	done: boolean;
	/** "Next" on a step that waits for its start, "Skipped", "Follows"; null for the usual. */
	status: string | null;
	/** Its amount is this cup's own, not the recipe's: drawn as changed. */
	changed?: boolean;
	/** The whole row opens the editor of its amount; `label` names it for a screen reader. */
	edit?: { label: string; open: () => void };
}

const OUTCOME: Partial<Record<StepStatus, string>> = {
	[StepStatus.Skipped]: 'Skipped',
	[StepStatus.Redone]: 'Redone',
	[StepStatus.Unconfirmed]: 'Not confirmed',
	[StepStatus.NotRun]: 'Not run'
};

/** The steps to list: a run's, or a recipe's own with none current. `steam`: its Steam step in this cup before a run is armed. */
export type StepList = Pick<RecipeRunView, 'steps' | 'current' | 'waterFollow'> & Partial<Pick<RecipeRunView, 'lead' | 'flowRunning' | 'starting' | 'shot'>> & { steam?: SteamStepView | null };

const isDone = (s: StepView): boolean => s.status === StepStatus.Done || s.status === StepStatus.Redone;
const joined = (...parts: (string | null | undefined | false)[]): string => parts.filter(Boolean).join(' · ');

/** What a step asks for: its amount, and the line under its name. `shot`, `steam`: the recipe's one shot and its Steam step in this cup. */
function asked(s: StepView, shot?: RecipeShotView, steam?: SteamStepView | null): Pick<StepRow, 'amount' | 'note' | 'changed'> {
	const { weightUnit: weight, tempUnit: temp } = getSettingsStore().current;
	const d = s.detail;
	if (d?.type === 'shot') return { amount: s.primary?.split('→').at(-1)?.trim() ?? '', note: s.secondary ?? '', changed: shot?.stepId === s.id && shot.yieldChanged };
	if (d?.type === 'water') {
		const { mode, value, tempC } = d.content;
		const times = mode === WaterMode.TimesShot ? `${Number(value.toFixed(1))} × the shot` : null;
		const amount = s.waterG != null ? targetText(Math.round(s.waterG), weight) : times ? '' : (s.primary ?? '');
		return { amount, note: joined(times, tempC != null && tempText(tempC, temp)), changed: times !== null && shot?.yieldChanged === true };
	}
	if (d?.type === 'steam') {
		const { milkG, steamS, milk, finishC, vesselId, texture } = d.content;
		// This cup's own: what was weighed for it, else what the person set, else the recipe's.
		const own = steam ?? getSteamMilkStore().view?.step;
		const cup = own?.stepId === s.id ? own : null;
		const forMilk = cup?.setS == null && (cup?.setMilkG ?? milkG) != null;
		const seconds = cup?.setS ?? steamS;
		return {
			amount: forMilk ? milkText(cup?.milkG ?? cup?.setMilkG ?? milkG, weight) : seconds != null ? secondsText(seconds) : '',
			// A plain milk goes without saying.
			note: joined(finishC != null && `to about ${tempText(finishC, temp)}`, milk != null && milkName(milk), jugName(vesselId), texture),
			changed: cup?.setMilkG != null || cup?.setS != null
		};
	}
	const timeS = d?.type === 'hand' ? d.content.durationS : undefined;
	const time = timeS ? `${s.ends.expectedS != null ? 'about ' : ''}${mss(timeS)}` : null;
	const grams = s.target && `${s.target.mode === TargetMode.Total ? 'to ' : ''}${targetText(s.target.g, weight)}`;
	return grams ? { amount: grams, note: time ?? '' } : { amount: time ?? '', note: s.secondary ?? '' };
}

/** What a finished step recorded. */
function recorded(s: StepView, r: StepResult | undefined): Pick<StepRow, 'amount' | 'note'> {
	const { weightUnit: weight, tempUnit: temp } = getSettingsStore().current;
	const d = s.detail;
	const machine = d != null && d.type !== 'hand';
	const grams = r?.weightG == null ? '' : d?.type === 'steam' ? milkText(r.weightG, weight) : `${readingText(r.weightG, weight)} ${convertWeight(r.weightG, weight).unit}`;
	// A tap's time says nothing; a timed step's and a flow's do.
	const timed = machine || (d?.type === 'hand' && !!d.content.durationS);
	const time = r?.seconds == null || !timed ? '' : machine ? secondsText(r.seconds) : mss(Math.round(r.seconds));
	const at = d?.type === 'water' && d.content.tempC != null ? tempText(d.content.tempC, temp) : '';
	return grams || machine ? { amount: grams, note: joined(time, at) } : { amount: time, note: '' };
}

export function stepRows(view: StepList | null | undefined): StepRow[] {
	// The water that comes by itself after this shot (#864).
	const follows = view?.waterFollow?.kind === WaterFollowKind.Follows ? view.waterFollow.stepId : null;
	return (view?.steps ?? []).map((s) => {
		const done = isDone(s);
		// A shot or water whose turn it is, but which hasn't begun.
		const waits = s.id === view?.current && !view.flowRunning && view.starting == null && (view.lead === RunLead.Water || view.lead === RunLead.Shot) && s.status === StepStatus.Current;
		const status = OUTCOME[s.status] ?? (s.id === follows ? 'Follows' : waits ? 'Next' : null);
		const over = done || s.status === StepStatus.Skipped || s.status === StepStatus.NotRun;
		return { kind: s.kind, label: stepTitle(s, true), done, status, ...(over ? recorded(s, done ? s.result : undefined) : asked(s, view?.shot, view?.steam)) };
	});
}

/** The current step's row, -1 with none. */
export function currentRow(view: StepList | null | undefined): number {
	return view?.steps.findIndex((s) => s.id === view.current) ?? -1;
}

/**
 * A finished run's rows. `lines` are the core's, one for each step done or
 * skipped ("Steam · 201 g · 0:34"): they close the last step, whose result
 * came with the end, and stand alone for a run this page never saw move.
 */
export function doneRows(finished: FinishedRun): StepRow[] {
	const lines = [...finished.card.lines];
	const parsed = (line: string, label: string): Pick<StepRow, 'amount' | 'note'> => {
		const parts = line.slice(label.length).split(' · ').filter(Boolean);
		const time = parts.find((p) => /^\d+:\d\d$/.test(p));
		const grams = parts.find((p) => p !== time);
		return { amount: grams ?? time ?? '', note: grams && time ? time : '' };
	};
	if (!finished.steps) {
		return lines.map((line) => {
			const label = line.replace(/ skipped$/, '').split(' · ')[0];
			const skipped = line === `${label} skipped`;
			return { kind: undefined, label, done: !skipped, status: skipped ? 'Skipped' : null, ...(skipped ? { amount: '', note: '' } : parsed(line, label)) };
		});
	}
	const rows = stepRows({ steps: finished.steps });
	return finished.steps.map((s, i) => {
		const at = lines.findIndex((l) => l === s.label || l === `${s.label} skipped` || l.startsWith(`${s.label} · `));
		const line = at < 0 ? null : lines.splice(0, at + 1)[at];
		if (rows[i].done || rows[i].status === 'Skipped') return rows[i];
		if (line === null) return { ...rows[i], status: null, amount: '', note: '' };
		if (line === `${s.label} skipped`) return { ...rows[i], status: 'Skipped', amount: '', note: '' };
		const p = parsed(line, s.label);
		const flow = s.detail != null && s.detail.type !== 'hand';
		const timed = flow || (s.detail?.type === 'hand' && !!s.detail.content.durationS);
		const [m, sec] = (p.note || (/^\d+:\d\d$/.test(p.amount) ? p.amount : '')).split(':').map(Number);
		const time = sec === undefined || !timed ? '' : flow ? secondsText(m * 60 + sec) : mss(m * 60 + sec);
		const grams = /^\d+:\d\d$/.test(p.amount) ? '' : p.amount;
		return { ...rows[i], done: true, status: null, amount: grams || (flow ? '' : time), note: grams || flow ? time : '' };
	});
}

/** "36.2 g shot · 201 g milk": what the machine made, beside the Done card's time. */
export function madeText(finished: FinishedRun): string {
	const words: Partial<Record<StepKindName, string>> = { [StepKindName.Shot]: 'shot', [StepKindName.Steam]: 'milk', [StepKindName.Water]: 'water' };
	return doneRows(finished)
		.flatMap((r) => (r.kind && words[r.kind] && r.done && r.amount ? [`${r.amount} ${words[r.kind]}`] : []))
		.join(' · ');
}
