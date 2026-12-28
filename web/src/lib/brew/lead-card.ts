/**
 * What a recipe's lead card says (`planning/specs/recipe-brew-page.md` §3):
 * what to do now, how far along it is, and what makes it move on. The core
 * says what leads (`RecipeRunView.lead`) and gives every fact; this puts them
 * into the words and units of the mocks (`designs/recipe-brew/`), for Android's
 * card to match.
 */
import { ClockCounts, MachineSession, RunLead, RunPhase, RunScaleNoteKind, StepGroup, StepKindName, StepStatus, TargetMode, type MilkProbeView, type RecipeRunView, type SteamRunView, type SteamStepView, type StepView, type WaterPourView } from '#lib/core/crema-core.js';
import { convertWeight, type TempUnit, type WeightUnit } from '#lib/settings/index.js';
import { milkText, secondsText, stepLead, stepMilkG, tempText, type StepCardFacts, type SteamStepDetail } from '#lib/steam/copy.js';
import { backstopText, milkTemp, probeRun } from '#lib/steam/probe.js';
import { pourWords } from './water-pour.js';

export interface LeadLine {
	text: string;
	/** Something is wrong: in the warning colour. */
	warn?: boolean;
	/** "Calibrate" follows it. */
	calibrate?: boolean;
	/** An "Alpha" chip follows it (the milk probe). */
	alpha?: boolean;
}

export interface LeadCardView {
	/** Its colours: a hand step's accent, or the mode's. */
	tone: 'accent' | 'weight' | 'water' | 'steam' | 'paused';
	eyebrow: string;
	/** What to do; none while a flow says it all. */
	title: string | null;
	/** Said aloud in place of a title that ticks. */
	say?: string;
	/** One measure; `null` for a step without one. */
	figure: { about: boolean; value: string; unit: string; of: string } | null;
	/** At the eyebrow's end: "12 s · 90 °C". */
	side: string;
	/** The bar, 0 to 100; `null` for none. */
	pct: number | null;
	lines: LeadLine[];
	/** Said aloud after the title when it changes; the ticking figure never is. */
	status: string;
}

/** What the card is made from, beside the run's view. */
export interface LeadFacts {
	weight: WeightUnit;
	temp: TempUnit;
	/** What the run's scale reads now, grams; null without a reading. */
	scaleG: number | null;
	flowGs: number | null;
	/** That scale is connected. */
	scaleConnected: boolean;
	/** The step's clock, ms ({@link RecipeRunView.stepClock}'s, as it runs). */
	stepClockMs: number | null;
	/** This DE1 starts flows only at its group head. */
	groupHead: boolean;
	/** …but for about 5 s after a shot it starts hot water at once (firmware 1359 or newer). */
	waterAfterShot: boolean;
	/** Seconds the flow on the DE1 has run. */
	flowS: number;
	pour: WaterPourView | null;
	/** Seconds of a shot that runs where no Shot step shows it. */
	shotS: number | null;
	/** The temperature the water runs at, °C. */
	waterC: number | null;
	steam: { run: SteamRunView | null; step: SteamStepView | null; milkG: number | null; jug: string | null; facts: StepCardFacts; probe: MilkProbeView | null; probeStops: boolean } | null;
	/** "Water in 4 s", while the water after the shot counts down. */
	countdown: string | null;
}

/** "m:ss". */
export const mss = (s: number): string => `${Math.floor(s / 60)}:${String(Math.floor(s) % 60).padStart(2, '0')}`;

/** A small amount to a tenth, a larger one whole: a dose of tea and a jug of water read as people say them. */
const WHOLE_FROM_G = 50;

/** Grams as measured; `of` is the target it is read against. */
export function readingText(g: number, unit: WeightUnit, of: number = g): string {
	return unit === 'oz' ? convertWeight(g, unit).value : of > WHOLE_FROM_G ? String(Math.round(g)) : g.toFixed(1);
}

/** Grams as asked for: "100 g", "18.5 g". */
export function targetText(g: number, unit: WeightUnit): string {
	const m = convertWeight(g, unit);
	return `${unit === 'oz' ? m.value : m.value.replace(/\.0$/, '')} ${m.unit}`;
}

const share = (now: number, of: number): number => (of > 0 ? Math.max(0, Math.min(100, (now / of) * 100)) : 0);
const isOne = <T>(x: T, ...of: T[]): boolean => of.includes(x);

/** What ends a step that waits for Next. */
function nextWords(step: StepView): string {
	switch (step.kind) {
		case StepKindName.Add:
		case StepKindName.Pour:
		case StepKindName.Bloom:
			return 'Tap Next when it’s in.';
		case StepKindName.Stir:
			return step.target ? 'Tap Next when it’s mixed in.' : 'Tap Next when you’ve done it.';
		case StepKindName.Press:
			return 'Tap Next when you’ve finished.';
		case StepKindName.Drawdown:
			return 'Tap Next when it has drained.';
		case StepKindName.Wait:
		case StepKindName.Steep:
			return 'Tap Next when you’re ready.';
		default:
			return 'Tap Next when you’ve done it.';
	}
}

/** "Pour 2 of 3", "Bloom", "Step 2 of 4". */
function place(view: RecipeRunView, step: StepView): string {
	if (step.kind === StepKindName.Bloom) return 'Bloom';
	if (step.kind === StepKindName.Drawdown) return 'Drawdown';
	const pours = view.steps.filter((s) => s.kind === StepKindName.Pour);
	if (step.kind === StepKindName.Pour && pours.length > 1) return `Pour ${pours.indexOf(step) + 1} of ${pours.length}`;
	return `Step ${step.number} of ${view.steps.length}`;
}

/** What a step says to do: a step with no name of its own says it with its words. */
export function stepTitle(step: StepView, pouring = false): string {
	if (step.labelIsDefault) {
		if (step.kind === StepKindName.Bloom) return pouring ? 'Pour' : 'Wait';
		if (step.kind === StepKindName.Drawdown) return 'Let it drain';
		if (step.kind === StepKindName.Instruction && step.body) return step.body;
	}
	return step.label;
}

/** The step after the current one, while it is still to come. */
function thenLine(view: RecipeRunView, step: StepView): LeadLine[] {
	const next = view.steps[view.steps.indexOf(step) + 1];
	return next?.status === StepStatus.Pending ? [{ text: `Then: ${stepTitle(next, true)}` }] : [];
}

/** The seconds a step's clock runs to. */
const lengthS = (step: StepView): number | null => (step.ends.rule.type === 'timer' ? step.ends.rule.content.s : (step.ends.expectedS ?? null));

function handCard(view: RecipeRunView, step: StepView, lead: RunLead, f: LeadFacts): LeadCardView {
	const card: LeadCardView = { tone: 'accent', eyebrow: place(view, step), title: stepTitle(step), figure: null, side: '', pct: null, lines: [], status: '' };
	const target = step.target;
	const byItself = !step.ends.holdsForTap && step.ends.rule.type !== 'tap';
	if (lead === RunLead.Weight && target && f.scaleG !== null) {
		const g = Math.max(0, f.scaleG - (step.weighsFromG ?? 0));
		const pouring = isOne(step.kind, StepKindName.Pour, StepKindName.Bloom);
		const timed = step.ends.rule.type === 'timer' && f.stepClockMs !== null ? `${mss(Math.ceil(f.stepClockMs / 1000))} left` : null;
		// The core's word that it waits comes before the clock's: at 0:00 only Next moves it on.
		const ends = view.waitsForNext ? null : (timed ?? (byItself ? `${pouring ? 'moves' : 'Moves'} on by itself at ${targetText(target.g, f.weight)}` : null));
		const flow = pouring && f.flowGs !== null ? `${f.flowGs.toFixed(1)} g/s` : null;
		const text = pouring ? [flow, ends].filter(Boolean).join(' · ') : ends && `${ends}.`;
		return {
			...card,
			tone: 'weight',
			title: stepTitle(step, true),
			figure: { about: false, value: readingText(g, f.weight, target.g), unit: convertWeight(g, f.weight).unit, of: `of ${targetText(target.g, f.weight)}` },
			pct: share(g, target.g),
			lines: [
				...(text ? [{ text: text[0].toUpperCase() + text.slice(1) }] : []),
				...(ends ? [] : [{ text: nextWords(step) }]),
				...(step.kind === StepKindName.Add ? thenLine(view, step) : [])
			],
			status: ends ? '' : nextWords(step)
		};
	}
	if (lead === RunLead.Time && f.stepClockMs !== null) {
		const s = lengthS(step);
		const down = view.stepClock?.counts === ClockCounts.Down;
		const leftS = down ? Math.ceil(f.stepClockMs / 1000) : null;
		// A Press is as long as it takes: its time is a guide, and counts up to it.
		const guide = step.ends.expectedS != null ? 'usually about' : step.kind === StepKindName.Press && step.ends.holdsForTap ? 'of about' : null;
		const doneS = leftS === null ? f.stepClockMs / 1000 : (s ?? leftS) - leftS;
		const figure = guide === null && leftS !== null
			? { about: false, value: mss(leftS), unit: '', of: s === null ? 'left' : `left of ${mss(s)}` }
			: { about: false, value: mss(doneS), unit: '', of: s === null ? '' : `${guide ?? 'of'} ${mss(s)}` };
		const waits = isOne(step.kind, StepKindName.Wait, StepKindName.Steep);
		const stop = step.targetMet && target ? [{ text: `${targetText(target.g, f.weight)} is in. Stop pouring.` }] : [];
		// Held for a tap with time left, it isn't waiting for Next yet.
		const goes = view.waitsForNext ? nextWords(step) : byItself && !waits ? 'Moves on by itself.' : 'Crema tells you when it’s done.';
		return {
			...card,
			figure,
			pct: s === null ? null : share(doneS, s),
			lines: [...stop, ...(stop.length && !view.waitsForNext ? [] : [{ text: goes }]), ...(waits ? thenLine(view, step) : [])],
			status: [...stop.map((l) => l.text), ...(view.waitsForNext ? [nextWords(step)] : [])].join(' ')
		};
	}
	// The amount to put in, never an old reading.
	if (target && !step.targetMet) {
		const noted = view.scaleNote != null && view.scaleNote.kind !== RunScaleNoteKind.Back;
		const gone = f.scaleConnected || target.weighedOn != null;
		const line: LeadLine = noted ? { text: nextWords(step) } : gone ? { text: `The scale is gone. ${nextWords(step)}`, warn: true } : { text: `No scale connected. ${nextWords(step)}` };
		return {
			...card,
			title: stepTitle(step, true),
			figure: { about: false, value: targetText(target.g, f.weight).split(' ')[0], unit: convertWeight(target.g, f.weight).unit, of: target.mode === TargetMode.Total ? 'in total' : 'to add' },
			lines: [line],
			status: line.text
		};
	}
	if (step.group === StepGroup.Machine) return { ...card, eyebrow: 'Waiting for you' }; // its flow was lost: the step's note says so
	const last = view.steps.at(-1) === step;
	const todo = `${last ? 'Last step. ' : ''}${nextWords(step)}`;
	return { ...card, eyebrow: 'Waiting for you', lines: [{ text: todo }, ...thenLine(view, step)], status: todo };
}

type Figure = LeadCardView['figure'];

/**
 * What to do at a machine step's start. A DE1 that starts only at its group
 * head has to be asked first: Start lights its button, and the press starts it.
 */
function pressTitle(view: RecipeRunView, name: keyof typeof PRESSES): string {
	return view.starting === PRESSES[name] ? `Press ${name} on the group head` : `Tap Start, then press ${name} on the group head`;
}
/**
 * The same on a DE1 that takes the app's water right after a shot: the press may
 * not be needed, so the cup has to be there before Start.
 */
function waterAfterShotWords(asked: boolean, lines: LeadLine[]): Pick<LeadCardView, 'title' | 'lines'> {
	return asked
		? { title: 'Starting the hot water', lines: [...lines, { text: 'If it doesn’t start, press Water on the group head.' }] }
		: { title: 'Put the cup under the spout, then tap Start', lines: [...lines, { text: 'Right after a shot the water starts at once. Later, press Water on the group head too.' }] };
}
/** The group head's buttons, and what each makes. */
const PRESSES = { Espresso: MachineSession.Shot, Water: MachineSession.Water, Steam: MachineSession.Steam };

/** A machine step that waits for its press, or whose start is on its way. */
function waitingCard(view: RecipeRunView, name: 'Espresso' | 'Water', what: string, f: LeadFacts, figure: Figure, line: string): LeadCardView {
	const card: LeadCardView = { tone: 'accent', eyebrow: 'Waiting for you', title: null, figure, side: '', pct: null, lines: line ? [{ text: line }] : [], status: '' };
	if (f.groupHead && name === 'Water' && f.waterAfterShot) return { ...card, ...waterAfterShotWords(view.starting === PRESSES.Water, card.lines) };
	if (f.groupHead) return { ...card, title: pressTitle(view, name) };
	return view.starting === PRESSES[name] ? { ...card, eyebrow: 'Starting', title: `Starting the ${what}` } : { ...card, title: `Start the ${what}` };
}

function waterCard(view: RecipeRunView | null, step: StepView | undefined, f: LeadFacts): LeadCardView | null {
	const detail = step?.detail?.type === 'water' ? step.detail.content : null;
	if (f.pour) {
		const w = pourWords(f.pour, f.flowS, f.weight);
		const at = f.waterC === null ? '' : tempText(f.waterC, f.temp);
		return {
			tone: 'water',
			eyebrow: 'Hot water',
			title: null,
			figure: { about: w.about, value: w.value, unit: w.unit, of: w.of },
			side: [w.side, at].filter(Boolean).join(' · '),
			pct: w.pct,
			lines: w.status ? [{ text: w.status, warn: true }] : [],
			status: w.status ?? ''
		};
	}
	if (!view || !step || !detail) return null;
	if (f.countdown !== null) return { tone: 'water', eyebrow: 'Hot water', title: f.countdown, say: 'Hot water', figure: null, side: '', pct: null, lines: view.waterFollow?.body ? [{ text: view.waterFollow.body }] : [], status: view.waterFollow?.body ?? '' };
	const at = detail.tempC == null ? '' : tempText(detail.tempC, f.temp);
	if (step.waterG == null) return waitingCard(view, 'Water', 'hot water', f, null, [step.primary, at].filter(Boolean).join(' · '));
	const [value, unit] = targetText(Math.round(step.waterG), f.weight).split(' ');
	return waitingCard(view, 'Water', 'hot water', f, { about: false, value, unit, of: at && `at ${at}` }, '');
}

function steamCard(view: RecipeRunView | null, step: StepView | undefined, f: LeadFacts): LeadCardView | null {
	const detail = step?.detail?.type === 'steam' ? step.detail.content : null;
	const s = f.steam;
	if (s?.run) return steamingCard(s.run, f, s.jug);
	if (!view || !step || !detail) return null;
	const asked = view.starting === MachineSession.Steam;
	const title = f.groupHead ? pressTitle(view, 'Steam') : 'Wand in the milk, then start steam';
	const card: LeadCardView = { tone: 'accent', eyebrow: 'Waiting for you', title, figure: null, side: '', pct: null, lines: [], status: '' };
	if (asked && !f.groupHead) return { ...card, eyebrow: 'Starting', title: 'Starting the steam' };
	if (!s?.step) return { ...card, lines: step.primary ? [{ text: step.primary }] : [] };
	const l = stepLead(s.step, detail as SteamStepDetail, s.facts);
	const line: LeadLine[] = l.line ? [{ text: l.line, warn: l.warn, calibrate: l.calibrate }] : [];
	if (l.weigh) {
		const wanted = stepMilkG(s.step, detail as SteamStepDetail) ?? 0;
		const milk = Math.max(0, s.milkG ?? 0);
		const [value, unit] = milkText(milk, f.weight).split(' ');
		return { ...card, tone: 'weight', eyebrow: 'Steam milk', title: l.title, figure: { about: false, value, unit, of: l.of }, pct: share(milk, wanted), lines: line };
	}
	const probe = s.probeStops && s.probe;
	const figure = l.seconds === null ? null : { about: false, value: String(l.seconds), unit: 's', of: l.of };
	const stops: LeadLine[] = probe ? [{ text: `Milk ${milkTemp(probe.milkC, f.temp)} · the probe stops it at ${milkTemp(probe.targetC, f.temp)} · ${backstopText(probe).toLowerCase()}`, alpha: true }] : [];
	// Too little milk, say: that leads, not the press. Once steam is asked for the press leads again, with the reason under it.
	const [head, lines] = l.why !== null && !asked ? [l.why, [{ text: `${l.unset}.`, warn: true }]] : [title, line];
	return { ...card, title: head, figure, lines: [...lines, ...stops], status: l.warn ? lines[0].text : '' };
}

function steamingCard(run: SteamRunView, f: LeadFacts, jug: string | null): LeadCardView {
	const card: LeadCardView = { tone: 'steam', eyebrow: 'Steaming', title: null, figure: null, side: '', pct: null, lines: [], status: '' };
	if (run.puffing) {
		return { ...card, title: 'Lift the jug away', lines: [{ text: `The wand puffs until you purge it${run.appStop ? '.' : ' at the group head.'}` }] };
	}
	const stopsAt = run.stopsAtS ?? null;
	const now = String(Math.floor(f.flowS));
	const probe = probeRun(f.steam?.probe ?? null, stopsAt, f.temp);
	const milk = run.milkG == null ? null : `${milkText(run.milkG, f.weight)} milk${jug ? ` in ${jug}` : ''}`;
	const byHand: LeadLine[] = run.appStop ? [] : [{ text: 'Stop at the group head.' }];
	if (probe?.leads) {
		const [value, ...unit] = probe.reading.split(' ');
		const figure = { about: false, value, unit: unit.join(' '), of: `of ${probe.to}` };
		if (probe.stopNow) {
			const text = `${run.appStop ? 'Tap Stop.' : 'Stop at the group head.'} If you don’t, the timer stops it${stopsAt === null ? '' : ` at ${secondsText(stopsAt)}`}.`;
			return { ...card, title: 'Stop now', figure, pct: 100, lines: [{ text }], status: text };
		}
		return {
			...card,
			figure,
			pct: probe.pct,
			lines: [
				{ text: stopsAt === null ? `${now} s` : `${now} s · the timer stops it at ${secondsText(stopsAt)} if the probe doesn’t`, alpha: true },
				...(probe.sooner ? [{ text: probe.sooner }] : []),
				...(probe.note ? [{ text: probe.note, warn: probe.warn }] : []),
				...(run.appStop ? [] : [{ text: probe.firmware ? 'The Bengle stops itself. To stop sooner, use the group head.' : 'Crema says when. You stop it at the group head.' }])
			],
			status: probe.warn ? (probe.note ?? '') : ''
		};
	}
	return {
		...card,
		figure: { about: false, value: now, unit: 's', of: stopsAt === null ? '' : `of ${secondsText(stopsAt)}` },
		pct: stopsAt === null ? null : share(f.flowS, stopsAt),
		lines: [...(probe?.note ? [{ text: probe.note, warn: true }] : milk ? [{ text: milk }] : []), ...byHand],
		status: probe?.note ?? byHand[0]?.text ?? ''
	};
}

/**
 * The lead card for `view`, or `null` with nothing to lead: no run and no
 * water or steam running. A shot that runs has the espresso page instead.
 */
export function leadCard(view: RecipeRunView | null, f: LeadFacts): LeadCardView | null {
	const step = view?.current ? view.steps.find((s) => s.id === view.current) : undefined;
	const lead = view?.lead;
	const flowing = f.shotS !== null || f.pour !== null || f.steam?.run != null;
	const card = ((): LeadCardView | null => {
		if (lead === RunLead.Water || (lead == null && f.pour)) return waterCard(view, step, f);
		if (lead === RunLead.Steam || (lead == null && f.steam?.run)) return steamCard(view, step, f);
		if (f.shotS !== null) return { tone: 'accent', eyebrow: 'Shot', title: null, figure: { about: false, value: String(Math.floor(f.shotS)), unit: 's', of: '' }, side: '', pct: null, lines: [], status: '' };
		if (!view || lead == null || !step) return null;
		if (lead === RunLead.Shot) return waitingCard(view, 'Espresso', 'shot', f, null, [step.primary, step.secondary].filter(Boolean).join(' · '));
		return handCard(view, step, lead, f);
	})();
	if (card && view?.phase === RunPhase.Paused && !flowing) return { ...card, tone: 'paused', eyebrow: 'Paused', lines: [{ text: 'Tap Resume to go on.' }], status: 'Tap Resume to go on.' };
	return card;
}
