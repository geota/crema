/** The lead card's rows (recipe-brew-page.md §3, designs/recipe-brew/step-types.html). */
import { beforeAll, describe, expect, test } from 'vitest';
import { ClockCounts, MachineSession, MilkProbeStatus, MilkStopPath, ProbeSource, RunLead, RunPhase, RunScaleNoteKind, SteamNotSet, SteamTimeSource, StepGroup, StepKindName, StepStatus, TargetMode, type RecipeRunView, type StepView } from '#lib/core/crema-core.js';
import { initTestWasm } from '#lib/testing/test-init.js';
import { leadCard, readingText, targetText, type LeadFacts } from './lead-card.js';

beforeAll(initTestWasm);

const TAP = { rule: { type: 'tap' }, holdsForTap: true };
const auto = (type: string, content: object) => ({ rule: { type, content }, holdsForTap: false });
function step(id: string, kind: StepKindName, extra: object = {}): StepView {
	const machine = [StepKindName.Shot, StepKindName.Water, StepKindName.Steam].includes(kind);
	return { id, number: 1, group: machine ? StepGroup.Machine : StepGroup.Hand, kind, label: id, labelIsDefault: false, ends: TAP, status: StepStatus.Current, actions: {}, issues: [], ...extra } as unknown as StepView;
}
const pending = (id: string, kind: StepKindName) => step(id, kind, { status: StepStatus.Pending });
const view = (lead: RunLead | undefined, steps: StepView[], extra: object = {}): RecipeRunView =>
	({ runId: 'run:1', recipeId: 'r', recipeName: 'R', phase: RunPhase.Running, page: 'manual', steps, current: steps.find((s) => s.status === StepStatus.Current)?.id, lead, clock: {}, holds: {}, ...extra }) as unknown as RecipeRunView;
const FACTS: LeadFacts = { weight: 'g', temp: 'C', scaleG: null, flowGs: null, scaleConnected: true, stepClockMs: null, groupHead: false, waterAfterShot: false, flowS: 0, pour: null, shotS: null, waterC: null, steam: null, countdown: null };
const card = (v: RecipeRunView | null, facts: Partial<LeadFacts> = {}) => leadCard(v, { ...FACTS, ...facts })!;
const figure = (c: ReturnType<typeof card>) => (c.figure ? [c.figure.about ? 'about' : '', c.figure.value, c.figure.unit, c.figure.of].filter(Boolean).join(' ') : null);
const lines = (c: ReturnType<typeof card>) => c.lines.map((l) => l.text);
const g = (n: number, mode = TargetMode.Add) => ({ mode, g: n });

describe('a hand step', () => {
	const ice = step('Add ice', StepKindName.Add, { target: g(100), ends: auto('weight', {}), weighsFromG: 40 });
	test('by weight: its own grams, what moves it on and what comes next', () => {
		const c = card(view(RunLead.Weight, [ice, pending('Shot', StepKindName.Shot)]), { scaleG: 102 });
		expect([c.eyebrow, c.title, figure(c), c.pct]).toEqual(['Step 1 of 2', 'Add ice', '62 g of 100 g', 62]);
		expect(lines(c)).toEqual(['Moves on by itself at 100 g.', 'Then: Shot']);
	});
	test('that waits for Next says so, at its target or not', () => {
		const c = card(view(RunLead.Weight, [{ ...ice, kind: StepKindName.Stir, label: 'Stir in 20 g cocoa', target: g(20) as never, weighsFromG: 0 }], { waitsForNext: true }), { scaleG: 20.4 });
		expect(figure(c)).toBe('20.4 g of 20 g');
		expect(lines(c)).toEqual(['Tap Next when it’s mixed in.']);
	});
	test('a pour shows its flow', () => {
		const pour = (id: string, status: StepStatus) => step(id, StepKindName.Pour, { status, target: g(250, TargetMode.Total), ends: auto('weight', {}) });
		const c = card(view(RunLead.Weight, [pour('a', StepStatus.Done), pour('Pour', StepStatus.Current), pour('c', StepStatus.Pending)]), { scaleG: 180, flowGs: 5.2 });
		expect([c.eyebrow, figure(c), ...lines(c)]).toEqual(['Pour 2 of 3', '180 g of 250 g', '5.2 g/s · moves on by itself at 250 g']);
	});
	test('timed: the time left, or a guide counted up to', () => {
		const down = { stepClock: { counts: ClockCounts.Down } };
		const steep = step('Steep', StepKindName.Steep, { ends: auto('timer', { s: 180 }) });
		const c = card(view(RunLead.Time, [steep, pending('Remove the leaves', StepKindName.Instruction)], down), { stepClockMs: 134_000 });
		expect(figure(c)).toBe('2:14 left of 3:00');
		expect(lines(c)).toEqual(['Crema tells you when it’s done.', 'Then: Remove the leaves']);
		const drain = step('Drawdown', StepKindName.Drawdown, { labelIsDefault: true, ends: { ...TAP, expectedS: 60 } });
		const d = card(view(RunLead.Time, [drain], { waitsForNext: true, stepClock: { counts: ClockCounts.Up } }), { stepClockMs: 52_000 });
		expect([d.title, figure(d), ...lines(d)]).toEqual(['Let it drain', '0:52 usually about 1:00', 'Tap Next when it has drained.']);
	});
	test('at 0:00 it waits for Next when the core says so, and not before', () => {
		const bloom = step('b', StepKindName.Bloom, { labelIsDefault: true, target: g(45, TargetMode.Total), ends: { ...auto('timer', { s: 45 }), holdsForTap: true } });
		const down = { stepClock: { counts: ClockCounts.Down } };
		const at = (ms: number, waitsForNext: boolean) => card(view(RunLead.Weight, [bloom], { ...down, waitsForNext }), { scaleG: 30, flowGs: 0, stepClockMs: ms });
		expect(lines(at(12_000, false))).toEqual(['0.0 g/s · 0:12 left']);
		expect([lines(at(0, true)), at(0, true).status]).toEqual([['0.0 g/s', 'Tap Next when it’s in.'], 'Tap Next when it’s in.']);
		const stir = step('Stir', StepKindName.Stir, { ends: { ...auto('timer', { s: 10 }), holdsForTap: true } });
		const stirring = (ms: number, waitsForNext: boolean) => lines(card(view(RunLead.Time, [stir], { ...down, waitsForNext }), { stepClockMs: ms }));
		expect([stirring(6_000, false), stirring(0, true)]).toEqual([['Crema tells you when it’s done.'], ['Tap Next when you’ve done it.']]);
	});
	test('an instruction leads with its words', () => {
		const c = card(view(RunLead.Instruction, [step('x', StepKindName.Instruction, { labelIsDefault: true, body: 'Remove the leaves' })]));
		expect([c.eyebrow, c.title, figure(c), ...lines(c)]).toEqual(['Waiting for you', 'Remove the leaves', null, 'Last step. Tap Next when you’ve done it.']);
	});
	test('with no reading it shows the amount to add, never an old weight', () => {
		const v = view(RunLead.Instruction, [ice], { waitsForNext: true });
		const gone = card(v, { scaleG: 88 });
		expect(figure(gone)).toBe('100 g to add');
		expect(gone.lines).toEqual([{ text: 'The scale is gone. Tap Next when it’s in.', warn: true }]);
		expect(lines(card(v, { scaleConnected: false }))).toEqual(['No scale connected. Tap Next when it’s in.']);
		// The core's own note says what became of it.
		expect(lines(card({ ...v, scaleNote: { kind: RunScaleNoteKind.Lost } } as RecipeRunView))).toEqual(['Tap Next when it’s in.']);
	});
	test('paused says how to go on, over any step', () => {
		const c = card(view(RunLead.Weight, [ice], { phase: RunPhase.Paused }), { scaleG: 102 });
		expect([c.tone, c.eyebrow, figure(c), ...lines(c)]).toEqual(['paused', 'Paused', '62 g of 100 g', 'Tap Resume to go on.']);
		expect(c.status).toBe('Tap Resume to go on.');
	});
});

describe('the machine', () => {
	const water = step('w', StepKindName.Water, { waterG: 108.6, detail: { type: 'water', content: { mode: 'timesShot', value: 3, tempC: 90 } } });
	const pour = { addedG: 62.3, targetG: 109, source: 'scale' } as never;
	test('water waits for its press, by the app or at the group head', () => {
		const c = card(view(RunLead.Water, [water]));
		expect([c.eyebrow, c.title, figure(c)]).toEqual(['Waiting for you', 'Start the hot water', '109 g at 90 °C']);
		expect(card(view(RunLead.Water, [water]), { groupHead: true }).title).toBe('Tap Start, then press Water on the group head');
		// Asked for, only the press is left. Another flow asked for isn't this step's.
		expect(card(view(RunLead.Water, [water], { starting: MachineSession.Water }), { groupHead: true }).title).toBe('Press Water on the group head');
		expect(card(view(RunLead.Water, [water], { starting: MachineSession.Steam })).title).toBe('Start the hot water');
		const starting = card(view(RunLead.Water, [water], { starting: MachineSession.Water }));
		expect([starting.eyebrow, starting.title]).toEqual(['Starting', 'Starting the hot water']);
	});
	test('a DE1 that starts water right after a shot asks for the cup first', () => {
		const at = (extra: object = {}, facts: Partial<LeadFacts> = {}) => card(view(RunLead.Water, [water], extra), { groupHead: true, waterAfterShot: true, ...facts });
		expect(at().title).toBe('Put the cup under the spout, then tap Start');
		expect(lines(at())).toEqual(['Right after a shot the water starts at once. Later, press Water on the group head too.']);
		const asked = at({ starting: MachineSession.Water });
		expect([asked.title, ...lines(asked)]).toEqual(['Starting the hot water', 'If it doesn’t start, press Water on the group head.']);
		// The other flows still need the press.
		const shot = step('Shot', StepKindName.Shot);
		expect(card(view(RunLead.Shot, [shot]), { groupHead: true, waterAfterShot: true }).title).toBe('Tap Start, then press Espresso on the group head');
	});
	test('water running leads a hand step, an armed run and no run at all', () => {
		const hand = step('Add ice', StepKindName.Add);
		for (const v of [view(RunLead.Water, [hand]), view(RunLead.Water, [hand], { phase: RunPhase.Armed }), null]) {
			const c = card(v, { pour, flowS: 12, waterC: 90 });
			expect([c.tone, c.eyebrow, c.figure?.value, c.side]).toEqual(['water', 'Hot water', '62', '12 s · 90 °C']);
		}
	});
	test('paused, a flow still leads as itself', () => {
		expect(card(view(RunLead.Water, [water], { phase: RunPhase.Paused }), { pour, flowS: 12 }).eyebrow).toBe('Hot water');
	});
	test('the water’s countdown', () => {
		const v = view(RunLead.Water, [water], { waterFollow: { kind: 'countdown', stepId: 'w', body: 'Leave the cup where it is.', endsAtMs: 1 } });
		const c = card(v, { countdown: 'Water in 4 s' });
		expect([c.title, ...lines(c)]).toEqual(['Water in 4 s', 'Leave the cup where it is.']);
		expect([c.say, c.status], 'the seconds are never said').toEqual(['Hot water', 'Leave the cup where it is.']);
	});
	test('steam: seconds against its stop, and who stops it', () => {
		const run = { stopsAtS: 34, milkG: 201, appStop: true, canStopSooner: true, puffing: false };
		const steam = { run, step: null, milkG: 201, jug: 'Small jug', facts: {} as never, probe: null, probeStops: false };
		const c = card(null, { flowS: 18.6, steam: steam as never });
		expect([c.eyebrow, figure(c), ...lines(c)]).toEqual(['Steaming', '18 s of 34 s', '201 g milk in Small jug']);
		expect(lines(card(null, { flowS: 18, steam: { ...steam, run: { ...run, milkG: undefined, appStop: false } } as never }))).toEqual(['Stop at the group head.']);
		expect(card(null, { flowS: 18, steam: { ...steam, run: { ...run, puffing: true } } as never }).title).toBe('Lift the jug away');
	});
	test('steam that isn’t ready leads with why, until it is asked for', () => {
		const steam = step('m', StepKindName.Steam, { detail: { type: 'steam', content: { milkG: 200, milkFinishC: 60 } } });
		const facts = { jug: 'Small jug', scale: true, fromMilk: true, heater: null, flowMlS: 1.2, weight: 'g', temp: 'C' };
		const on = (milkG: number, notSet: SteamNotSet | undefined, groupHead = false, extra: object = {}) =>
			card(view(RunLead.Steam, [steam], extra), { groupHead, steam: { run: null, step: { stepId: 'm', milkG, onDe1: true, time: { seconds: 30, source: SteamTimeSource.Machine, finishC: 60, notSet } }, milkG, jug: 'Small jug', facts, probe: null, probeStops: false } as never });
		for (const groupHead of [false, true]) {
			const over = on(520, SteamNotSet.OverCapacity, groupHead);
			expect([over.title, figure(over), over.lines]).toEqual(['520 g is more than Small jug holds', '30 s the machine’s time', [{ text: 'Steam time not set.', warn: true }]]);
			expect(on(30, SteamNotSet.TooLittle, groupHead).title).toBe('30 g milk is too little');
			expect([on(200, SteamNotSet.SteamOff, groupHead).title, figure(on(200, SteamNotSet.SteamOff))]).toEqual(['Steam is off', null]);
		}
		// Only uncalibrated, it steams all the same.
		expect(on(200, SteamNotSet.NotCalibrated).title).toBe('Wand in the milk, then start steam');
		expect(on(200, undefined, true).title).toBe('Tap Start, then press Steam on the group head');
		const asked = on(520, SteamNotSet.OverCapacity, true, { starting: MachineSession.Steam });
		expect([asked.title, ...lines(asked)]).toEqual(['Press Steam on the group head', 'Steam time not set. 520 g is more than Small jug holds.']);
	});
	test('a milk probe leads with its temperature, and says when at a group head', () => {
		const run = { stopsAtS: 45, milkG: 142, appStop: true, canStopSooner: true, puffing: false };
		const probe = { status: MilkProbeStatus.Armed, source: ProbeSource.DecentTemp, milkC: 48, targetC: 60, path: MilkStopPath.App, firmwarePending: false, timerS: 45, timerFromMilk: true };
		const on = (p: object, r: object = {}) => card(null, { flowS: 18, steam: { run: { ...run, ...r }, step: null, milkG: 142, jug: null, facts: {}, probe: { ...probe, ...p }, probeStops: true } as never });
		const c = on({});
		expect([c.eyebrow, figure(c), lines(c)[0], c.lines[0].alpha]).toEqual(['Steaming', '48 °C of 60 °C', '18 s · the timer stops it at 45 s if the probe doesn’t', true]);
		const now = on({ status: MilkProbeStatus.StopNow, milkC: 61, path: MilkStopPath.ObserveOnly }, { appStop: false });
		expect([now.title, now.status]).toEqual(['Stop now', 'Stop at the group head. If you don’t, the timer stops it at 45 s.']);
		const lost = on({ status: MilkProbeStatus.ProbeLost, milkC: undefined });
		expect([figure(lost), lost.lines[0].warn]).toEqual(['18 s of 45 s', true]);
	});
	test('a shot waits for its press', () => {
		const shot = step('s', StepKindName.Shot, { primary: '18 → 36 g', secondary: 'Classic' });
		const c = card(view(RunLead.Shot, [shot]), { groupHead: true });
		expect([c.title, ...lines(c)]).toEqual(['Tap Start, then press Espresso on the group head', '18 → 36 g · Classic']);
	});
});

test('nothing leads with no run and nothing running', () => {
	expect(leadCard(null, FACTS)).toBeNull();
	expect(leadCard(view(undefined, [step('a', StepKindName.Add)], { phase: RunPhase.Armed }), FACTS)).toBeNull();
});

test('small amounts read to a tenth, larger ones whole', () => {
	expect([readingText(3.14, 'g', 3), readingText(62.3, 'g', 100), targetText(100, 'g'), targetText(18.5, 'g')]).toEqual(['3.1', '62', '100 g', '18.5 g']);
});
