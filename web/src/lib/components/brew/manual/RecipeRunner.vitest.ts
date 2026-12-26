/**
 * The runner draws the core's view: steps and the current step's actions
 * while a run moves; before it, one card with the recipe and its steps; after
 * it, the Done card in the runner's place (Android #1060).
 */
import { afterEach, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { CupDoseFrom, ClockCounts, DeviceRole, HeadlessSource, RunActionKind, RunPhase, RunScaleNoteKind, SteamMilkStatus, SteamTimeSource, SteamTopUp, StepGroup, StepKindName, StepStatus, WaterFollowKind, type BrewRecipe, type RecipeRunView, type SteamMilkView, type StepView } from '#lib/core/crema-core.js';
import type { FinishedRun, RecipeRun } from '#lib/brew/recipe-run.svelte.js';
import type { ShotRow } from '#lib/history/model.js';
import { getSteamMilkStore } from '#lib/steam/store.svelte.js';
import RecipeRunner from './RecipeRunner.svelte';
import { stepRows } from './step-rows.js';

const preview = vi.hoisted(() => ({ steps: [] as unknown[], weighsOn: 'cupScale' }));
vi.mock('#lib/brew/recipe-run.svelte.js', async (importOriginal) => ({
	...(await importOriginal<typeof import('#lib/brew/recipe-run.svelte.js')>()),
	previewSteps: () => preview.steps,
	recipeWeighsOn: () => preview.weighsOn
}));

function step(id: string, n: number, status: StepStatus, extra: Partial<StepView> = {}): StepView {
	return {
		id,
		number: n,
		group: StepGroup.Hand,
		glyph: '◎',
		label: `Step ${id}`,
		labelIsDefault: false,
		ends: { rule: 'tap', holdsForTap: true },
		status,
		actions: { next: false, skip: false, back: false, redo: false, markDone: false },
		...extra
	} as StepView;
}

function fakeRun(view: Partial<RecipeRunView>, extra: Partial<Record<keyof RecipeRun, unknown>> = {}) {
	const v = {
		runId: 'run:1',
		recipeId: 'recipe:a',
		recipeName: 'Sample brew',
		phase: RunPhase.Running,
		page: 'manual',
		steps: [],
		clock: { elapsedMs: 0, atMs: 0, running: false },
		holds: {},
		...view
	} as RecipeRunView;
	const act = vi.fn(async () => {});
	const run = {
		view: v,
		phase: v.phase,
		live: v.phase === RunPhase.Running || v.phase === RunPhase.Paused,
		current: v.steps.find((s) => s.id === v.current),
		elapsedMs: 65_000,
		stepClockMs: 30_000,
		finished: null,
		closeFinished: vi.fn(),
		enabled: true,
		busy: false,
		stopped: false,
		act,
		ready: () => null,
		...extra
	} as unknown as RecipeRun;
	return { run, act };
}

let component: ReturnType<typeof mount> | null = null;
function render(run: RecipeRun, extra: Record<string, unknown> = {}): HTMLElement {
	const target = document.body.appendChild(document.createElement('div'));
	component = mount(RecipeRunner, { target, props: { run, connected: true, weightG: 12, flowGs: 1.5, ...extra } });
	flushSync();
	return target;
}

const RECIPE = { id: 'recipe:a', name: 'Sample brew', method: 'aeropress' } as unknown as BrewRecipe;
afterEach(() => {
	if (component) unmount(component);
	component = null;
	getSteamMilkStore().view = null;
	getSteamMilkStore().lastStop = null;
	document.body.innerHTML = '';
});

const buttons = (t: HTMLElement) => [...t.querySelectorAll<HTMLButtonElement>('.rr-actions button')];

describe('RecipeRunner', () => {
	it('a countdown reads the whole seconds left', () => {
		const { run } = fakeRun(
			{
				current: 's1',
				steps: [step('s1', 1, StepStatus.Current, { primary: 'to 45 g · 0:40' })],
				stepClock: { remainingMs: 39_400, atMs: 0, running: true, counts: ClockCounts.Down }
			},
			{ stepClockMs: 39_400 }
		);
		expect(render(run).querySelector('.rr-clock')?.textContent?.replace(/\s+/g, ' ').trim()).toBe('0:40 left');
	});

	it('counts down to the water after the shot, with Skip alone beside the big Stop (#864)', () => {
		const { run } = fakeRun(
			{
				current: 'w',
				steps: [step('s', 1, StepStatus.Done), step('w', 2, StepStatus.Current, { group: StepGroup.Machine, kind: StepKindName.Water, primary: '109 g', actions: { next: false, skip: true, back: true, redo: true, markDone: false } })],
				waterFollow: { kind: WaterFollowKind.Countdown, stepId: 'w', body: '109 g at 90 °C. Leave the cup where it is.', endsAtMs: 13_200 }
			},
			{ now: 10_000 }
		);
		const t = render(run);
		expect(t.querySelector('.rr-clock')?.textContent).toBe('Water in 4 s');
		expect(t.querySelector('.rr-card')?.textContent).toContain('Leave the cup where it is.');
		expect(buttons(t).map((b) => b.textContent)).toEqual(['Skip']);
	});

	it('says why the water waits, with the step as usual under it (#864)', () => {
		const { run } = fakeRun({
			current: 'w',
			steps: [step('w', 1, StepStatus.Current, { group: StepGroup.Machine, kind: StepKindName.Water, primary: '109 g', actions: { next: false, skip: true, back: true, redo: false, markDone: false } })],
			waterFollow: { kind: WaterFollowKind.Waiting, stepId: 'w', title: 'The cup moved, so the water didn’t start.', body: 'Tap Start.' }
		});
		const t = render(run);
		expect(t.querySelector('[data-testid="recipe-water-waits"]')?.textContent?.trim()).toBe('The cup moved, so the water didn’t start. Tap Start.');
		expect(t.querySelector('.rr-clock')?.textContent).toBe('109 g');
		expect(buttons(t).map((b) => b.textContent)).toEqual(['Pause', 'Back', 'Skip']);
	});

	it('tags the step whose water follows this shot (#864)', () => {
		const steps = [step('s', 1, StepStatus.Current), step('w', 2, StepStatus.Pending)];
		const view = (kind: WaterFollowKind) => ({ steps, current: 's', waterFollow: { kind, stepId: 'w' } });
		expect(stepRows(view(WaterFollowKind.Follows)).map((r) => r.status)).toEqual([null, 'Follows']);
		expect(stepRows(view(WaterFollowKind.Waiting)).map((r) => r.status)).toEqual([null, null]);
	});

	it('a step with no time and no target shows no figure', () => {
		const { run } = fakeRun(
			{
				current: 's1',
				steps: [step('s1', 1, StepStatus.Current)],
				stepClock: { remainingMs: 4_000, atMs: 0, running: true, counts: ClockCounts.Up }
			},
			{ stepClockMs: 4_000 }
		);
		expect(render(run).querySelector('.rr-clock')).toBeNull();
	});

	it('lists the steps, marks the current one, and offers only the actions the core allows', () => {
		const { run, act } = fakeRun({
			current: 's2',
			steps: [
				step('s1', 1, StepStatus.Done),
				step('s2', 2, StepStatus.Current, { primary: '60 g', body: 'Pour slowly', actions: { next: true, skip: true, back: true, redo: false, markDone: false } })
			]
		});
		const t = render(run);
		expect([...t.querySelectorAll('.ms-step')].map((li) => li.classList.contains('is-now'))).toEqual([false, true]);
		expect(t.querySelector('.ms-step .ms-badge')?.textContent).toBe('Done');
		expect(t.querySelector('.rr-card')?.textContent).toContain('Pour slowly');
		// A step with no time shows its target, never an elapsed clock (as Android).
		expect(t.querySelector('.rr-clock')?.textContent).toBe('60 g');
		// The card doesn't repeat the row's label.
		expect(t.querySelector('.rr-card')?.textContent).not.toContain('Step s2');
		expect(buttons(t).map((b) => b.textContent)).toEqual(['Pause', 'Back', 'Skip', 'Next']);
		buttons(t).find((b) => b.textContent === 'Next')!.click();
		expect(act).toHaveBeenCalledWith(RunActionKind.Next, undefined, null);
	});

	it('on a phone the step card comes before the list, and the list never scrolls it away', () => {
		const scroll = vi.fn();
		const had = Element.prototype.scrollIntoView;
		Element.prototype.scrollIntoView = scroll;
		try {
			const { run } = fakeRun({ current: 's2', steps: [step('s1', 1, StepStatus.Done), step('s2', 2, StepStatus.Current, { body: 'Pour slowly' })] });
			const cardFirst = (t: HTMLElement) =>
				!!(t.querySelector('.rr-card')!.compareDocumentPosition(t.querySelector('.ms')!) & Node.DOCUMENT_POSITION_FOLLOWING);
			const phone = render(run, { phone: true });
			expect(phone.querySelectorAll('.ms')).toHaveLength(1);
			expect(cardFirst(phone)).toBe(true);
			expect(scroll).not.toHaveBeenCalled();
			unmount(component!);
			expect(cardFirst(render(run))).toBe(false);
			expect(scroll).toHaveBeenCalled();
		} finally {
			Element.prototype.scrollIntoView = had;
		}
	});

	it('a press on a step button carries the step it showed, not the one it was released on', () => {
		const press = { foot: 'end', runId: 'run:1', stepId: 's1' };
		const { run, act } = fakeRun(
			{ current: 's1', steps: [step('s1', 1, StepStatus.Current, { actions: { next: true, skip: false, back: false, redo: false, markDone: false } })] },
			{ press }
		);
		const next = buttons(render(run)).find((b) => b.textContent === 'Next')!;
		const click = () => next.dispatchEvent(new MouseEvent('click', { bubbles: true, detail: 1 }));
		next.dispatchEvent(new Event('pointerdown', { bubbles: true }));
		(run as { press: unknown }).press = { ...press, stepId: 's2' };
		click();
		expect(act).toHaveBeenLastCalledWith(RunActionKind.Next, undefined, press);
		// A click with no press of its own never reuses the last one.
		click();
		expect(act).toHaveBeenLastCalledWith(RunActionKind.Next, undefined, null);
	});

	it('paused offers Resume', () => {
		const { run } = fakeRun({ phase: RunPhase.Paused, current: 's1', steps: [step('s1', 1, StepStatus.Current)] });
		expect(buttons(render(run)).map((b) => b.textContent)).toEqual(['Resume']);
	});

	it('a finished run shows its Done card in the runner\'s place: name, time, steps, rating, notes, close', () => {
		const card = { runId: 'run:0', lines: ['Bloom · 45 g · 0:45', 'Pour · 250 g'], resetLine: 'Back to 15 g for next cup', durationMs: 214_000, fadesAtMs: 0 };
		const finished: FinishedRun = { card, recipeName: 'Sample brew' };
		const { run } = fakeRun({ phase: RunPhase.Armed, current: 's1', steps: [step('s1', 1, StepStatus.Pending)] }, { finished, live: false });
		const row = { id: 'shot:1', metadata: { rating: 3 }, record: { duration: 214_000 } } as unknown as ShotRow;
		const onRate = vi.fn();
		const onNotes = vi.fn();
		const t = render(run, { recipe: RECIPE, doneRow: row, onRate, onNotes });
		const done = t.querySelector('[data-testid="recipe-run-done"]')!;
		expect(done.querySelector('.rr-title')?.textContent).toBe('Sample brew');
		expect(done.querySelector('[data-testid="recipe-done-total"]')?.textContent).toBe('3:34');
		expect([...done.querySelectorAll('.rr-done li')].map((li) => li.textContent)).toEqual(card.lines);
		expect(done.textContent).toContain('Back to 15 g for next cup');
		// Nothing of the next cup: no clock, no steps panel, no ready card.
		expect(t.querySelector('.ms')).toBeNull();
		expect(t.textContent).not.toContain('00:00');
		expect(t.querySelector('[data-testid="recipe-run-ready"]')).toBeNull();
		// The row's rating, rated here; its notes are in History.
		const stars = [...done.querySelectorAll<HTMLButtonElement>('.rr-rating button')];
		expect(stars).toHaveLength(5);
		stars[4].click();
		expect(onRate).toHaveBeenCalledWith('shot:1', 5);
		[...done.querySelectorAll<HTMLButtonElement>('button')].find((b) => b.textContent?.includes('Notes in History'))!.click();
		expect(onNotes).toHaveBeenCalledWith('shot:1');
		done.querySelector<HTMLButtonElement>('[aria-label="Close"]')!.click();
		expect(run.closeFinished).toHaveBeenCalled();
	});

	it('before the run moves: one card with the recipe and its steps, no clock and no second card', () => {
		// Armed: the armed run's steps, and how it starts.
		const { run } = fakeRun(
			{
				phase: RunPhase.Armed,
				current: 's1',
				startNote: 'Pour to start',
				steps: [
					step('s1', 1, StepStatus.Pending, { label: 'Bloom', primary: 'to 45 g', kind: StepKindName.Bloom }),
					step('s2', 2, StepStatus.Pending, { label: 'Pour', kind: StepKindName.Pour })
				]
			},
			{ live: false }
		);
		const t = render(run, { recipe: RECIPE });
		const ready = t.querySelector('[data-testid="recipe-run-ready"]')!;
		expect(ready.querySelector('.rr-title')?.textContent).toBe('Sample brew');
		expect(ready.querySelector('.t-eyebrow')?.textContent).toBe('AeroPress');
		expect(ready.querySelector('.rr-note')?.textContent).toBe('Pour to start');
		expect([...ready.querySelectorAll('.rr-ready-steps b')].map((b) => b.textContent)).toEqual(['Bloom', 'Pour']);
		expect(t.querySelectorAll('.rr-sheet')).toHaveLength(1);
		expect(t.querySelector('.ms')).toBeNull();
		expect(t.textContent).not.toContain('00:00');
	});

	it('a recipe a hub armed says so, and nothing of a pour starting it', () => {
		const steps = [step('s1', 1, StepStatus.Pending, { label: 'Pour', kind: StepKindName.Pour })];
		const { run } = fakeRun({ phase: RunPhase.Armed, current: 's1', steps, armedBy: HeadlessSource.Mqtt }, { live: false });
		const t = render(run, { recipe: RECIPE });
		const line = t.querySelector('[data-testid="recipe-armed-over"]')!;
		expect(line.textContent?.trim()).toBe('Armed over MQTT');
		// Armed before this page opened: nothing to put back.
		expect(line.querySelector('button')).toBeNull();
		expect(t.textContent).not.toMatch(/pour to start/i);
	});

	it('an armed cup whose first step is a Shot says nothing of pouring', () => {
		const shot = { label: 'Shot', kind: StepKindName.Shot, group: StepGroup.Machine };
		const { run } = fakeRun({ phase: RunPhase.Armed, current: 's1', steps: [step('s1', 1, StepStatus.Pending, shot)] }, { live: false });
		const t = render(run, { recipe: RECIPE });
		expect(t.querySelector('[data-testid="recipe-run-ready"] .rr-note')).toBeNull();
		expect(t.textContent).not.toMatch(/pour/i);
		// Not even the core's cup-scale note: a Shot doesn't start on a pour.
		const noted = fakeRun({ phase: RunPhase.Armed, current: 's1', startNote: 'Lift the cup or tare to start on the pour', steps: [step('s1', 1, StepStatus.Pending, shot)] }, { live: false });
		if (component) unmount(component);
		expect(render(noted.run, { recipe: RECIPE }).querySelector('.rr-note')).toBeNull();
	});

	it('a recipe not armed yet lists its own steps, with no start line', () => {
		preview.steps = [step('p1', 1, StepStatus.Pending, { label: 'Wet all the coffee', primary: 'to 200 g' })];
		try {
			const { run } = fakeRun({ runId: undefined, phase: RunPhase.Armed, steps: [] }, { view: null, live: false });
			const t = render(run, { recipe: RECIPE });
			const ready = t.querySelector('[data-testid="recipe-run-ready"]')!;
			expect(ready.querySelector('.rr-title')?.textContent).toBe('Sample brew');
			expect(ready.querySelector('.rr-note')).toBeNull();
			expect(ready.querySelector('.rr-ready-steps li')?.textContent?.replace(/\s+/g, ' ').trim()).toBe('Wet all the coffee to 200 g');
		} finally {
			preview.steps = [];
		}
	});

	it("the ready card has this cup's dose and what it does, armed or not (#1215)", () => {
		const brewDose = { label: 'Dose', g: 20, waterG: 333, from: CupDoseFrom.Typed, open: true, minG: 1, maxG: 200, stepG: 0.5,
			line: 'Water follows: 333 g · 1:16.7', waterAction: { label: 'Keep 250 g', keepWater: true }, backLabel: 'Back to 15 g' };
		const steps = [step('s1', 1, StepStatus.Pending, { label: 'Pour', primary: 'to 270 g', kind: StepKindName.Pour })];
		const view = { phase: RunPhase.Armed, brewDose, steps, recipeId: RECIPE.id };
		const card = (t: HTMLElement) => t.querySelector('[data-testid="brew-dose"]')?.textContent?.replace(/\s+/g, ' ').trim();
		const shown = 'Dose Typed 20.0 g Water follows: 333 g · 1:16.7 Keep 250 g Back to 15 g';
		preview.steps = [step('s1', 1, StepStatus.Pending, { label: 'Pour', primary: 'to 250 g' })];
		try {
			const unarmed = fakeRun({}, { view: null, live: false, ready: () => ({ ...view, runId: null }) }).run;
			const onBrewDose = vi.fn();
			const t = render(unarmed, { recipe: RECIPE, onBrewDose });
			expect(card(t)).toBe(shown);
			for (const b of t.querySelectorAll<HTMLButtonElement>('[data-testid="brew-dose"] button')) if (b.textContent?.trim() !== '20.0') b.click();
			const id = RECIPE.id;
			expect(onBrewDose.mock.calls).toEqual([[id, 19.5, undefined], [id, 20.5, undefined], [id, 20, true], [id, null, undefined]]);
			expect(t.querySelector('.rr-ready-spec')?.textContent).toBe('to 270 g');
			if (component) unmount(component);
			expect(card(render(fakeRun(view, { live: false }).run, { recipe: RECIPE }))).toBe(shown);
			if (component) unmount(component);
			const own = render(fakeRun({}, { view: null, live: false }).run, { recipe: RECIPE });
			expect(card(own)).toBeUndefined();
			expect(own.querySelector('.rr-ready-spec')?.textContent).toBe('to 250 g');
		} finally {
			preview.steps = [];
		}
	});

	describe('a recipe on the dose scale (#877)', () => {
		const pour = step('s1', 1, StepStatus.Current, { primary: 'to 150 g', progress: 0.6, target: { mode: 'total', g: 150 } as never });
		const dose = (extra = {}) => ({ connected: true, weightG: 96, flowGs: 4.2, onTare: vi.fn(), ...extra });
		const text = (t: HTMLElement, id: string) => t.querySelector(`[data-testid="${id}"]`)?.textContent?.replace(/\s+/g, ' ').trim();
		const tile = (t: HTMLElement) => t.querySelector('.crema-readout')!.textContent!.replace(/\s+/g, ' ').trim();
		const onDose = (view: Partial<RecipeRunView> = {}, extra = {}) =>
			fakeRun({ weighsOn: DeviceRole.DoseScale, current: 's1', steps: [pour], ...view }, extra).run;

		afterEach(() => (preview.weighsOn = 'cupScale'));

		it("the ready card shows that scale's weight and a Tare button, armed or not", () => {
			preview.weighsOn = DeviceRole.DoseScale;
			const { run } = fakeRun({ steps: [] }, { view: null, live: false });
			const d = dose({ weightG: 0 });
			const t = render(run, { recipe: RECIPE, dose: d });
			expect(t.querySelector('[data-testid="recipe-run-ready"] .rr-note')?.textContent).toBe('Tap Start when you pour');
			expect(text(t, 'recipe-ready-dose')).toBe('Dose scale 0.0 g Tare');
			expect(d.onTare).not.toHaveBeenCalled();
			t.querySelector<HTMLButtonElement>('[data-testid="recipe-ready-dose"] button')!.click();
			expect(d.onTare).toHaveBeenCalledOnce();
		});

		it('the ready card says when that scale is not connected, whatever the brew scale does', () => {
			preview.weighsOn = DeviceRole.DoseScale;
			const { run } = fakeRun({ steps: [] }, { view: null, live: false });
			const t = render(run, { recipe: RECIPE, dose: dose({ connected: false, weightG: null }) });
			expect(text(t, 'recipe-ready-dose')).toBe('The dose scale isn’t connected. Connect it, or start now and tap Next yourself.');
			expect(t.querySelector('[data-testid="recipe-ready-dose"] button')).toBeNull();
		});

		it("the tile is the dose scale's, with no reading while it is gone", () => {
			const t = render(onDose(), { dose: dose() });
			expect(tile(t)).toBe('DOSE SCALE 96.0 g target 150.0 g FLOW 4.2 g/s');
			unmount(component!);
			document.body.innerHTML = '';
			// The brew scale (12 g) never stands in.
			expect(tile(render(onDose(), { dose: dose({ connected: false }) }))).toBe('DOSE SCALE — g target 150.0 g FLOW — g/s');
		});

		it('a lost scale hides the weight figure and bar, and keeps a countdown', () => {
			const scaleNote = { kind: RunScaleNoteKind.Lost, title: 'Dose scale lost at 96 g.', body: 'The brew goes on.' };
			const t = render(onDose({ scaleNote }), { dose: dose({ connected: false }) });
			expect(text(t, 'recipe-scale-note')).toBe('Dose scale lost at 96 g. The brew goes on.');
			expect(t.querySelector('.rr-clock')).toBeNull();
			expect(t.querySelector('.rr-progress')).toBeNull();
			unmount(component!);
			document.body.innerHTML = '';
			const stepClock = { remainingMs: 30_000, atMs: 0, running: true, counts: ClockCounts.Down };
			const timed = render(onDose({ scaleNote, stepClock }), { dose: dose({ connected: false }) });
			expect(timed.querySelector('.rr-clock')?.textContent).toContain('0:30');
			expect(timed.querySelector('.rr-progress')).not.toBeNull();
		});

		it('back, the note sits above the usual figure and bar', () => {
			const t = render(onDose({ scaleNote: { kind: RunScaleNoteKind.Back, title: 'The dose scale is back.' } }), { dose: dose() });
			expect(text(t, 'recipe-scale-note')).toBe('The dose scale is back.');
			expect(t.querySelector('.rr-clock')?.textContent).toBe('to 150 g');
			expect(t.querySelector('.rr-progress')).not.toBeNull();
		});
	});

	describe('a Steam step (#856)', () => {
		const detail = { type: 'steam', content: { milkG: 130, milk: 'oat', milkFinishC: 55 } } as unknown as StepView['detail'];
		const all = { next: false, skip: true, back: true, redo: false, markDone: false };
		const onSteam = { current: 's2', steps: [step('s1', 1, StepStatus.Done), step('s2', 2, StepStatus.Current, { group: StepGroup.Machine, kind: StepKindName.Steam, detail, actions: all })] };
		const bundle = (extra: Record<string, unknown> = {}) => ({ run: null, elapsedSec: 0, rest: true, onDose: false, heater: null, groupHead: false, vessel: null, onStart: vi.fn(), onStop: vi.fn(), ...extra });
		const running = { stopsAtS: 28, milkG: 128, appStop: true, canStopSooner: true, puffing: false };
		const seen = (v: Record<string, unknown>) => (getSteamMilkStore().view = { status: SteamMilkStatus.Recipe, ...v } as unknown as SteamMilkView);
		const set = { stepId: 's2', milkG: 128, onDe1: true, time: { seconds: 28, source: SteamTimeSource.Weighed, finishC: 55 } };
		const text = (t: HTMLElement) => t.textContent?.replace(/\s+/g, ' ') ?? '';
		const names = (t: HTMLElement) => [...t.querySelectorAll('button')].map((b) => b.textContent?.trim());

		it('says what is set and how to start, with no Pause', () => {
			seen({ step: set });
			const { run } = fakeRun(onSteam);
			const t = render(run, { steam: bundle() });
			expect(text(t)).toContain('Steam set · 28 s 128 g milk Wand in the milk, then start steam.');
			expect(buttons(t).map((b) => b.textContent?.trim())).toEqual(['Back', 'Skip']);
			unmount(component!);
			expect(text(render(run, { steam: bundle({ groupHead: true }) }))).toContain('Press Steam on the group head.');
		});

		it('steaming, the card is the steam: −5 s and Stop, and nothing that moves the recipe', () => {
			seen({ step: set, running });
			const steam = bundle({ run: running, elapsedSec: 12, rest: false });
			const t = render(fakeRun(onSteam).run, { steam });
			expect(names(t)).toEqual(expect.arrayContaining(['−5 s', 'Stop']));
			expect(text(t)).not.toContain('Steam set');
			expect(buttons(t)).toEqual([]);
			[...t.querySelectorAll('button')].find((b) => b.textContent?.trim() === 'Stop')!.click();
			expect(steam.onStop).toHaveBeenCalledOnce();
		});

		it('the tile is the scale the jug is on, and either scale weighs the milk', () => {
			seen({ step: { ...set, milkG: undefined, time: { ...set.time, source: SteamTimeSource.Planned } } });
			const dose = { connected: true, weightG: 322, flowGs: 0, onTare: vi.fn() };
			const vessel = { number: '96.0', muted: false };
			const t = render(fakeRun(onSteam).run, { connected: false, weightG: null, dose, steam: bundle({ onDose: true, vessel }) });
			expect(text(t)).toContain('DOSE SCALE');
			expect(text(t)).toContain('96.0');
			expect(text(t)).toContain('Add 130 g milk');
			expect(text(t)).not.toContain('No scale');
		});

		it('after it, Top up waits under the next step and on the Done card, then Start steam', () => {
			const steps = [step('s2', 1, StepStatus.Done), step('s3', 2, StepStatus.Current)];
			getSteamMilkStore().lastStop = { steamingS: 28 } as never;
			const card = { recipeName: 'Sample brew', durationMs: 60_000, lines: [], rating: null };
			const finished = { runId: 'run:1', recipeId: 'recipe:a', card, row: null, rowId: null, stored: true } as unknown as FinishedRun;
			for (const make of [() => fakeRun({ current: 's3', steps }).run, () => fakeRun({ phase: RunPhase.Armed }, { finished }).run]) {
				// Hot water or a shot runs: a tap here would end it and start the wand.
				for (const topUp of [SteamTopUp.Offered, SteamTopUp.Set]) {
					seen({ topUp });
					const busy = render(make(), { steam: bundle({ rest: false }) });
					expect(names(busy)).not.toContain('Top up 5 s');
					expect(names(busy)).not.toContain('Start steam');
					unmount(component!);
				}
				const run = make();
				seen({ topUp: SteamTopUp.Offered });
				const steam = bundle();
				const t = render(run, { steam });
				expect(text(t)).toContain('Steamed 28 s');
				expect(names(t)).toContain('Top up 5 s');
				seen({ topUp: SteamTopUp.Set });
				flushSync();
				expect(text(t)).toContain('Set to 5 s');
				[...t.querySelectorAll('button')].find((b) => b.textContent?.trim() === 'Start steam')!.click();
				expect(steam.onStart).toHaveBeenCalledOnce();
				unmount(component!);
				component = null;
			}
		});
	});

	it('says when recipe input stopped and needs a reload', () => {
		const { run } = fakeRun({ steps: [] }, { stopped: true });
		expect(render(run).querySelector('[role="alert"]')?.textContent).toContain('Reload');
	});
});
