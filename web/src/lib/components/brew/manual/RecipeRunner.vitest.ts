/**
 * The runner draws the core's view: steps and the current step's actions
 * while a run moves; before it, one card with the recipe and its steps; after
 * it, the Done card in the runner's place (Android #1060).
 */
import { afterEach, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { CupDoseFrom, ClockCounts, DeviceRole, HeadlessSource, RunActionKind, RunLead, RunPhase, RunScaleNoteKind, SteamMilkStatus, SteamTimeSource, SteamTopUp, StepGroup, StepKindName, StepStatus, WaterFollowKind, type BrewRecipe, type RecipeRunView, type SteamMilkView, type StepView } from '#lib/core/crema-core.js';
import { DOUBLE_TAP_MS, PressGuard } from '#lib/brew/press-guard.js';
import type { FinishedRun, RecipeRun } from '#lib/brew/recipe-run.svelte.js';
import type { ShotRow } from '#lib/history/model.js';
import { getSteamMilkStore } from '#lib/steam/store.svelte.js';
import RecipeRunner from './RecipeRunner.svelte';
import { finger } from '#lib/testing/pointers.js';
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
		ends: { rule: { type: 'tap' }, holdsForTap: true },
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
		press: { foot: 'none', recipeId: v.recipeId, runId: v.runId ?? null, stepId: v.current ?? null, flow: null },
		foot: 'none',
		detachable: false,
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
const names = (t: HTMLElement) => buttons(t).map((b) => b.textContent?.trim());
const squash = (el: Element | null | undefined) => el?.textContent?.replace(/\s+/g, ' ').trim();
const lead = (t: HTMLElement) => t.querySelector('[data-testid="recipe-lead"]');
const figure = (t: HTMLElement) => squash(t.querySelector('[data-testid="recipe-figure"]'));
const rows = (t: HTMLElement) => [...t.querySelectorAll('.ms-step')].map(squash);
const MACHINE = { group: { value: '93.1', unit: '°C', ok: true }, steam: { value: '148', unit: '°C', ok: true }, tank: { value: '620ml', ok: true }, flow: '0.0' };

describe('RecipeRunner', () => {
	it('a countdown reads the whole seconds left', () => {
		const { run } = fakeRun(
			{
				current: 's1',
				lead: RunLead.Time,
				steps: [step('s1', 1, StepStatus.Current, { ends: { rule: { type: 'timer', content: { s: 45 } }, holdsForTap: false } as never })],
				stepClock: { remainingMs: 39_400, atMs: 0, running: true, counts: ClockCounts.Down }
			},
			{ stepClockMs: 39_400 }
		);
		expect(figure(render(run))).toBe('0:40 left of 0:45');
	});

	it('counts down to the water after the shot, with Skip alone beside the big Stop (#864)', () => {
		const { run } = fakeRun(
			{
				current: 'w',
				lead: RunLead.Water,
				steps: [step('s', 1, StepStatus.Done), step('w', 2, StepStatus.Current, { group: StepGroup.Machine, kind: StepKindName.Water, detail: { type: 'water', content: { mode: 'grams', value: 109, tempC: 90 } } as never, waterG: 109, actions: { next: false, skip: true, back: true, redo: true, markDone: false } })],
				waterFollow: { kind: WaterFollowKind.Countdown, stepId: 'w', body: '109 g at 90 °C. Leave the cup where it is.', endsAtMs: 13_200 }
			},
			{ now: 10_000 }
		);
		const t = render(run);
		expect(lead(t)?.querySelector('.rr-do')?.textContent).toBe('Water in 4 s');
		expect(lead(t)?.textContent).toContain('Leave the cup where it is.');
		expect(names(t)).toEqual(['Skip']);
	});

	it('says why the water waits, with the step as usual under it (#864)', () => {
		const { run } = fakeRun({
			current: 'w',
			lead: RunLead.Water,
			steps: [step('w', 1, StepStatus.Current, { group: StepGroup.Machine, kind: StepKindName.Water, detail: { type: 'water', content: { mode: 'grams', value: 109, tempC: 90 } } as never, waterG: 109, actions: { next: false, skip: true, back: true, redo: false, markDone: false } })],
			waterFollow: { kind: WaterFollowKind.Waiting, stepId: 'w', title: 'The cup moved, so the water didn’t start.', body: 'Tap Start.' }
		});
		const t = render(run);
		expect(t.querySelector('[data-testid="recipe-water-waits"]')?.textContent?.trim()).toBe('The cup moved, so the water didn’t start. Tap Start.');
		expect(figure(t)).toBe('109 g at 90 °C');
		expect(names(t)).toEqual(['Pause', 'Back', 'Skip', 'End']);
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
				lead: RunLead.Instruction,
				steps: [step('s1', 1, StepStatus.Current)],
				stepClock: { remainingMs: 4_000, atMs: 0, running: true, counts: ClockCounts.Up }
			},
			{ stepClockMs: 4_000 }
		);
		const t = render(run);
		expect(lead(t)?.querySelector('.rr-do')?.textContent).toBe('Step s1');
		expect(figure(t)).toBeUndefined();
	});

	it('lists the steps, marks the current one, and offers only the actions the core allows', () => {
		const actions = { next: true, skip: true, back: true, redo: false, markDone: false };
		const target = { mode: 'add', g: 60 } as never;
		const { run, act } = fakeRun({
			current: 's2',
			lead: RunLead.Weight,
			waitsForNext: true,
			steps: [step('s1', 1, StepStatus.Done, { result: { weightG: 18.2 } }), step('s2', 2, StepStatus.Current, { target, body: 'Pour slowly', actions }), step('s3', 3, StepStatus.Pending, { target })]
		});
		const t = render(run);
		expect([...t.querySelectorAll('.ms-step')].map((li) => li.classList.contains('is-now'))).toEqual([false, true, false]);
		// A finished step shows what was recorded; one to come, what it asks for.
		expect(rows(t)).toEqual(['Done Step s1 18.2 g', 'Step s2 Now 60 g', 'Step s3 60 g']);
		expect(lead(t)?.textContent).toContain('Pour slowly');
		expect(figure(t)).toBe('12 g of 60 g');
		// Once: a wide page has the drink's clock among its readings.
		expect(t.querySelector('[data-testid="recipe-so-far"]')).toBeNull();
		expect(names(t)).toEqual(['Pause', 'Next', 'Back', 'Skip', 'End']);
		buttons(t).find((b) => b.textContent === 'Skip')!.click();
		expect(act).toHaveBeenCalledWith(RunActionKind.Skip);
	});

	it('never repeats the big button among the small ones, and only the status and the words are announced', () => {
		const actions = { next: true, skip: true, back: false, redo: false, markDone: false };
		const view = { current: 's1', lead: RunLead.Weight, steps: [step('s1', 1, StepStatus.Current, { target: { mode: 'add', g: 60 } as never, actions })] };
		const t = render(fakeRun(view, { foot: 'next' }).run);
		expect(names(t)).toEqual(['Pause', 'Skip', 'End']);
		const live = [...t.querySelectorAll('[aria-live], [role="status"], [role="alert"]')];
		expect(live).toHaveLength(1);
		expect([...live[0].children].map(squash), 'never the figure').toEqual(['Step s1.', 'Tap Next when you’ve done it.']);
	});

	it('a phone has the drink’s clock in the lead card', () => {
		const { run } = fakeRun({ current: 's1', lead: RunLead.Instruction, steps: [step('s1', 1, StepStatus.Current)] });
		expect(squash(render(run, { phone: true }).querySelector('[data-testid="recipe-so-far"]'))).toBe('This drink so far: 1:05');
	});

	it('says a pause, a preparation, a refusal and the scale’s news, and keeps what it has said', () => {
		const at = (extra: Partial<StepView>, v: Partial<RecipeRunView> = {}) =>
			fakeRun({ current: 's1', lead: RunLead.Instruction, steps: [step('s1', 1, StepStatus.Current, extra)], ...v }).run;
		const said = (t: HTMLElement) => [...t.querySelectorAll('[aria-live] p')].map((p) => p.textContent);
		const t = render(at({ prep: 'Rinse the filter' }, { phase: RunPhase.Paused }));
		expect(said(t)).toEqual(['Paused.', 'Step s1.', 'Tap Resume to go on.', 'Rinse the filter.']);
		expect(t.querySelector('[aria-live]')?.getAttribute('aria-atomic')).toBe('false');
		unmount(component!);
		const u = render(at({ refusalNote: 'Finish steaming first' }, { scaleNote: { kind: RunScaleNoteKind.Lost, title: 'The scale is gone.', body: 'Tap Next yourself.' } as never }));
		expect(said(u)).toEqual(['Step s1.', 'Last step. Tap Next when you’ve done it.', 'Finish steaming first.', 'The scale is gone. Tap Next yourself.']);
	});

	it('leaves out only the shot, for as long as the core offers it', () => {
		const detach = vi.fn(async () => {});
		const view = { current: 's1', lead: RunLead.Instruction, steps: [step('s1', 1, StepStatus.Current)] };
		const t = render(fakeRun(view, { detachable: true, detach }).run);
		expect(names(t)).toEqual(['Pause', 'End', 'Don’t count that shot']);
		buttons(t).at(-1)!.click();
		expect(detach).toHaveBeenCalledOnce();
	});

	it('takes no shot out of the ready card while the DE1 runs a flow: the core refuses it then', () => {
		const detach = vi.fn(async () => {});
		const view = { phase: RunPhase.Armed, recipeId: RECIPE.id, steps: [step('s1', 1, StepStatus.Pending)] };
		const pour = { addedG: 62.3, targetG: 109, source: 'scale' };
		for (const flows of [true, false]) {
			if (component) unmount(component);
			const t = render(fakeRun(view, { live: false, detachable: true, detach }).run, { recipe: RECIPE, water: { pour: flows ? pour : null, elapsedSec: 12, tempC: 90 } });
			const out = buttons(t).find((b) => b.textContent?.trim() === 'Don’t count that shot')!;
			expect(out.getAttribute('aria-disabled')).toBe(String(flows));
			out.click();
			expect(detach).toHaveBeenCalledTimes(flows ? 0 : 1);
		}
	});

	it('hot water off the recipe leads the page over a hand step, with nothing that moves it', () => {
		const pour = { addedG: 62.3, targetG: 109, source: 'scale' };
		const view = { current: 's1', lead: RunLead.Water, steps: [step('s1', 1, StepStatus.Current)] };
		const t = render(fakeRun(view, { foot: 'stop' }).run, { water: { pour, elapsedSec: 12, tempC: 90 } });
		expect(figure(t)).toBe('62 of 109 g');
		expect(lead(t)?.querySelector('.rr-side')?.textContent).toBe('12 s · 90 °C');
		expect(names(t)).toEqual([]);
	});

	it('the lead card comes before the list, which on a phone never scrolls it away', () => {
		const scroll = vi.fn();
		const had = Element.prototype.scrollIntoView;
		Element.prototype.scrollIntoView = scroll;
		try {
			const { run } = fakeRun({ current: 's2', lead: RunLead.Instruction, steps: [step('s1', 1, StepStatus.Done), step('s2', 2, StepStatus.Current, { body: 'Pour slowly' })] });
			const cardFirst = (t: HTMLElement) =>
				!!(t.querySelector('.rr-card')!.compareDocumentPosition(t.querySelector('.ms')!) & Node.DOCUMENT_POSITION_FOLLOWING);
			const phone = render(run, { phone: true });
			expect(phone.querySelectorAll('.ms')).toHaveLength(1);
			expect(cardFirst(phone)).toBe(true);
			expect(scroll).not.toHaveBeenCalled();
			unmount(component!);
			expect(cardFirst(render(run))).toBe(true);
			// Nor on a wide one: only the list itself scrolls.
			expect(scroll).not.toHaveBeenCalled();
		} finally {
			Element.prototype.scrollIntoView = had;
		}
	});

	it('a press on a small button acts on the step it showed, and a double tap once', () => {
		const press = { foot: 'none', recipeId: 'recipe:a', runId: 'run:1', stepId: 's1', flow: null };
		const steps = [step('s1', 1, StepStatus.Current, { actions: { next: false, skip: true, back: false, redo: false, markDone: false } })];
		const { run, act } = fakeRun({ current: 's1', lead: RunLead.Instruction, steps }, { press });
		const skip = buttons(render(run)).find((b) => b.textContent === 'Skip')!;
		const one = finger();
		const down = () => one.down(skip);
		const click = () => one.up(skip);
		down();
		(run as { press: unknown }).press = { ...press, stepId: 's2' };
		click();
		expect(act, 'the step moved on under the finger').not.toHaveBeenCalled();
		click();
		expect(act, 'a click with no press of its own').not.toHaveBeenCalled();
		const now = vi.spyOn(performance, 'now').mockReturnValue(1e6);
		for (const at of [1e6, 1e6 + DOUBLE_TAP_MS - 1]) {
			now.mockReturnValue(at);
			down();
			click();
		}
		now.mockRestore();
		expect(act).toHaveBeenCalledOnce();
		expect(act).toHaveBeenLastCalledWith(RunActionKind.Skip);
	});

	it('paused keeps the figure, with only End beside the big Resume', () => {
		const { run } = fakeRun({ phase: RunPhase.Paused, current: 's1', lead: RunLead.Weight, steps: [step('s1', 1, StepStatus.Current, { target: { mode: 'add', g: 60 } as never })] }, { foot: 'resume' });
		const t = render(run);
		expect(names(t)).toEqual(['End']);
		expect(squash(lead(t))).toContain('Paused Step s1 12 g of 60 g Tap Resume to go on.');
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
		expect(done.querySelector('h2')?.textContent).toBe('Sample brew');
		expect(done.querySelector('[data-testid="recipe-done-total"]')?.textContent).toBe('3:34');
		expect(rows(t)).toEqual(['Done Bloom 0:45 45 g', 'Done Pour 250 g']);
		expect(done.textContent).toContain('Back to 15 g for next cup');
		// Nothing of the next cup: no clock, no ready card.
		expect(t.textContent).not.toContain('00:00');
		expect(t.querySelector('[data-testid="recipe-run-ready"]')).toBeNull();
		// The row's rating, rated here; its notes are in History.
		const stars = [...t.querySelectorAll<HTMLButtonElement>('.rr-rate [role="radio"], .rr-rate .stars button, .rr-rate button:not(.rr-link)')];
		expect(stars).toHaveLength(5);
		stars[4].click();
		expect(onRate).toHaveBeenCalledWith('shot:1', 5);
		t.querySelector<HTMLButtonElement>('[aria-label="Notes in History"]')!.click();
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
		expect([...ready.querySelectorAll('.ms-step b')].map((b) => b.textContent)).toEqual(['Bloom', 'Pour']);
		expect(t.querySelectorAll('.rr-sheet')).toHaveLength(1);
		expect(t.querySelectorAll('.ms')).toHaveLength(1);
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
		preview.steps = [step('p1', 1, StepStatus.Pending, { label: 'Wet all the coffee', target: { mode: 'total', g: 200 } as never })];
		try {
			const { run } = fakeRun({ runId: undefined, phase: RunPhase.Armed, steps: [] }, { view: null, live: false });
			const t = render(run, { recipe: RECIPE });
			const ready = t.querySelector('[data-testid="recipe-run-ready"]')!;
			expect(ready.querySelector('.rr-title')?.textContent).toBe('Sample brew');
			expect(ready.querySelector('.rr-note')).toBeNull();
			expect(rows(ready as HTMLElement)).toEqual(['Wet all the coffee to 200 g']);
		} finally {
			preview.steps = [];
		}
	});

	it("the ready card has this cup's dose and what it does, armed or not (#1215)", () => {
		const brewDose = { label: 'Dose', g: 20, waterG: 333, from: CupDoseFrom.Typed, open: true, minG: 1, maxG: 200, stepG: 0.5,
			line: 'Water follows: 333 g · 1:16.7', waterAction: { label: 'Keep 250 g', keepWater: true }, backLabel: 'Back to 15 g' };
		const steps = [step('s1', 1, StepStatus.Pending, { label: 'Pour', target: { mode: 'total', g: 270 } as never, kind: StepKindName.Pour })];
		const view = { phase: RunPhase.Armed, brewDose, steps, recipeId: RECIPE.id };
		const card = (t: HTMLElement) => t.querySelector('[data-testid="brew-dose"]')?.textContent?.replace(/\s+/g, ' ').trim();
		const shown = 'Dose Typed 20.0 g Water follows: 333 g · 1:16.7 Keep 250 g Back to 15 g';
		preview.steps = [step('s1', 1, StepStatus.Pending, { label: 'Pour', target: { mode: 'total', g: 250 } as never })];
		try {
			const unarmed = fakeRun({}, { view: null, live: false, ready: () => ({ ...view, runId: null }) }).run;
			const onBrewDose = vi.fn();
			const t = render(unarmed, { recipe: RECIPE, onBrewDose });
			expect(card(t)).toBe(shown);
			let at = 1_000;
			// A press each second: none is another's double tap.
			vi.spyOn(performance, 'now').mockImplementation(() => (at += 1_000));
			for (const b of t.querySelectorAll<HTMLButtonElement>('[data-testid="brew-dose"] button')) if (b.textContent?.trim() !== '20.0') b.click();
			const id = RECIPE.id;
			expect(onBrewDose.mock.calls).toEqual([[id, 19.5], [id, 20.5], [id, 20, true], [id, null]]);
			vi.mocked(performance.now).mockRestore();
			expect(rows(t)).toEqual(['Pour to 270 g']);
			if (component) unmount(component);
			expect(card(render(fakeRun(view, { live: false }).run, { recipe: RECIPE }))).toBe(shown);
			if (component) unmount(component);
			const own = render(fakeRun({}, { view: null, live: false }).run, { recipe: RECIPE });
			expect(card(own)).toBeUndefined();
			expect(rows(own)).toEqual(['Pour to 250 g']);
		} finally {
			preview.steps = [];
		}
	});

	describe('a recipe on the dose scale (#877)', () => {
		const pour = step('s1', 1, StepStatus.Current, { kind: StepKindName.Pour, target: { mode: 'total', g: 150 } as never });
		const dose = (extra = {}) => ({ connected: true, weightG: 96, flowGs: 4.2, onTare: vi.fn(), ...extra });
		const text = (t: HTMLElement, id: string) => t.querySelector(`[data-testid="${id}"]`)?.textContent?.replace(/\s+/g, ' ').trim();
		const tile = (t: HTMLElement) => [...t.querySelectorAll('.crema-readout')].map(squash).find((x) => /SCALE|WEIGHT/.test(x!));
		const onDose = (view: Partial<RecipeRunView> = {}, extra = {}) =>
			fakeRun({ weighsOn: DeviceRole.DoseScale, current: 's1', lead: RunLead.Weight, steps: [pour], ...view }, extra).run;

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
			const t = render(onDose(), { dose: dose(), machine: MACHINE });
			expect(tile(t)).toBe('DOSE SCALE 96.0 g FLOW 4.2 g/s');
			expect(figure(t)).toBe('96 g of 150 g');
			unmount(component!);
			document.body.innerHTML = '';
			// The brew scale (12 g) never stands in.
			const gone = render(onDose({ lead: RunLead.Instruction }), { dose: dose({ connected: false }), machine: MACHINE });
			expect(tile(gone)).toBe('DOSE SCALE — g FLOW — g/s');
			expect(figure(gone)).toBe('150 g in total');
		});

		it('a lost scale leads with the amount to pour, and keeps a countdown', () => {
			const scaleNote = { kind: RunScaleNoteKind.Lost, title: 'Dose scale lost at 96 g.', body: 'The brew goes on.' };
			const t = render(onDose({ scaleNote, lead: RunLead.Instruction }), { dose: dose({ connected: false }) });
			expect(text(t, 'recipe-scale-note')).toBe('Dose scale lost at 96 g. The brew goes on.');
			expect(figure(t)).toBe('150 g in total');
			expect(t.querySelector('.rr-progress')).toBeNull();
			unmount(component!);
			document.body.innerHTML = '';
			const stepClock = { remainingMs: 30_000, atMs: 0, running: true, counts: ClockCounts.Down };
			const timed = render(onDose({ scaleNote, stepClock, lead: RunLead.Time, steps: [{ ...pour, ends: { rule: { type: 'timer', content: { s: 45 } }, holdsForTap: false } as never }] }, { stepClockMs: 30_000 }), { dose: dose({ connected: false }) });
			expect(figure(timed)).toBe('0:30 left of 0:45');
			expect(timed.querySelector('.rr-progress')).not.toBeNull();
		});

		it('back, the note sits above the usual figure and bar', () => {
			const t = render(onDose({ scaleNote: { kind: RunScaleNoteKind.Back, title: 'The dose scale is back.' } }), { dose: dose() });
			expect(text(t, 'recipe-scale-note')).toBe('The dose scale is back.');
			expect(figure(t)).toBe('96 g of 150 g');
			expect(t.querySelector('.rr-progress')).not.toBeNull();
		});
	});

	describe('a Steam step (#856)', () => {
		const detail = { type: 'steam', content: { milkG: 130, milk: 'oat', milkFinishC: 55 } } as unknown as StepView['detail'];
		const all = { next: false, skip: true, back: true, redo: false, markDone: false };
		const onSteam = { current: 's2', lead: RunLead.Steam, steps: [step('s1', 1, StepStatus.Done), step('s2', 2, StepStatus.Current, { group: StepGroup.Machine, kind: StepKindName.Steam, detail, actions: all })] };
		const bundle = (extra: Record<string, unknown> = {}) => ({ run: null, elapsedSec: 0, rest: true, onDose: false, heater: null, groupHead: false, vessel: null, onStart: vi.fn(), ...extra });
		const running = { stopsAtS: 28, milkG: 128, appStop: true, canStopSooner: true, puffing: false };
		const seen = (v: Record<string, unknown>) => (getSteamMilkStore().view = { status: SteamMilkStatus.Recipe, ...v } as unknown as SteamMilkView);
		const set = { stepId: 's2', milkG: 128, onDe1: true, time: { seconds: 28, source: SteamTimeSource.Weighed, finishC: 55 } };
		const text = (t: HTMLElement) => t.textContent?.replace(/\s+/g, ' ') ?? '';
		const every = (t: HTMLElement) => [...t.querySelectorAll('button')].map((b) => b.textContent?.trim());

		it('says what is set and how to start, with no Pause', () => {
			seen({ step: set });
			const { run } = fakeRun(onSteam);
			const t = render(run, { steam: bundle() });
			expect(squash(lead(t))).toContain('Waiting for you Wand in the milk, then start steam 28 s for 128 g milk Set on the DE1 from the milk weight.');
			expect(names(t)).toEqual(['Back', 'Skip', 'End']);
			unmount(component!);
			expect(text(render(run, { steam: bundle({ groupHead: true }) }))).toContain('Tap Start, then press Steam on the group head');
		});

		it('the row has this cup’s own amount: weighed, else set, else the recipe’s', () => {
			const amount = (own: Record<string, unknown> | null) => {
				seen({ step: own && { ...set, milkG: undefined, ...own } });
				return stepRows({ steps: onSteam.steps, current: 's2' })[1].amount;
			};
			expect([amount(null), amount({}), amount({ setMilkG: 150 }), amount({ setMilkG: 150, milkG: 151 }), amount({ setS: 25 })]).toEqual(['130 g', '130 g', '150 g', '151 g', '25 s']);
			expect(amount({ stepId: 'another', setMilkG: 150 })).toBe('130 g');
		});

		it('steaming, the card is the steam, and nothing moves the recipe', () => {
			seen({ step: set, running });
			const t = render(fakeRun(onSteam, { foot: 'stop' }).run, { steam: bundle({ run: running, elapsedSec: 12, rest: false }) });
			expect(figure(t)).toBe('12 s of 28 s');
			expect(names(t)).toEqual([]);
			unmount(component!);
			// Only the group head stops this one: End is the way out of the recipe.
			const byHand = { ...running, appStop: false };
			const ghc = render(fakeRun(onSteam, { foot: 'none' }).run, { steam: bundle({ run: byHand, elapsedSec: 12, rest: false, groupHead: true }) });
			expect(text(ghc)).toContain('Stop at the group head.');
			expect(names(ghc)).toEqual(['End']);
		});

		it('with the jug off for the steam, the milk weighed stays and only the live scale is blank', () => {
			seen({ step: set, running });
			const props = { weightG: -226, machine: MACHINE, steam: bundle({ run: running, elapsedSec: 12, rest: false, vessel: { number: '-226.0', muted: false } }) };
			const t = render(fakeRun(onSteam, { foot: 'stop' }).run, props);
			expect(text(t)).toContain('MILK 128 g');
			expect(text(t)).not.toContain('-226');
			expect(rows(t).at(-1)).toContain('128 g');
			unmount(component!);
			const phone = text(render(fakeRun(onSteam, { foot: 'stop' }).run, { ...props, phone: true }));
			expect(phone).toMatch(/Scale ?—/);
			expect(phone).not.toContain('-226');
		});

		it('the tile is the scale the jug is on, and either scale weighs the milk', () => {
			seen({ step: { ...set, milkG: undefined, time: { ...set.time, source: SteamTimeSource.Planned } } });
			const dose = { connected: true, weightG: 322, flowGs: 0, onTare: vi.fn() };
			const vessel = { number: '96.0', muted: false };
			const t = render(fakeRun(onSteam).run, { connected: false, weightG: null, dose, machine: MACHINE, steam: bundle({ onDose: true, vessel }) });
			expect(text(t)).toContain('DOSE SCALE');
			expect(text(t)).toContain('96.0');
			expect(text(t)).toContain('Add milk to the jug');
			expect(text(t)).toContain('of 130 g milk');
			expect(text(t)).not.toContain('No scale');
		});

		it('after it, Top up waits under the next step and on the Done card, then Start steam', () => {
			const steps = [step('s2', 1, StepStatus.Done), step('s3', 2, StepStatus.Current)];
			getSteamMilkStore().lastStop = { steamingS: 28 } as never;
			const card = { recipeName: 'Sample brew', durationMs: 60_000, lines: [], rating: null };
			const finished = { runId: 'run:1', recipeId: 'recipe:a', card, row: null, rowId: null, stored: true } as unknown as FinishedRun;
			for (const make of [() => fakeRun({ current: 's3', lead: RunLead.Instruction, steps }).run, () => fakeRun({ phase: RunPhase.Armed }, { finished }).run]) {
				// Hot water or a shot runs: a tap here would end it and start the wand.
				for (const topUp of [SteamTopUp.Offered, SteamTopUp.Set]) {
					seen({ topUp });
					const busy = render(make(), { steam: bundle({ rest: false }) });
					expect(every(busy)).not.toContain('Top up 5 s');
					expect(every(busy)).not.toContain('Start steam');
					unmount(component!);
				}
				const run = make();
				seen({ topUp: SteamTopUp.Offered });
				const steam = bundle();
				const guard = new PressGuard();
				const t = render(run, { steam, guard });
				expect(text(t)).toContain('Wipe the wand. The DE1 purged it.');
				expect(every(t)).toContain('Top up 5 s');
				seen({ topUp: SteamTopUp.Set });
				flushSync();
				expect(text(t)).toContain('Set to 5 s');
				const start = () => [...t.querySelectorAll('button')].find((b) => b.textContent?.trim() === 'Start steam')!.click();
				// It took Top up's place: a double tap there starts nothing.
				start();
				expect(steam.onStart).not.toHaveBeenCalled();
				const later = performance.now() + 1_000;
				const now = vi.spyOn(performance, 'now').mockReturnValue(later);
				// A sheet over it closed: its tap's second does nothing, nor a press begun then and held past the second.
				guard.uncovered();
				start();
				const button = [...t.querySelectorAll<HTMLElement>('button')].find((b) => b.textContent?.trim() === 'Start steam')!;
				const held = finger();
				held.down(button);
				now.mockReturnValue(later + 1_500);
				held.up(button);
				expect(steam.onStart).not.toHaveBeenCalled();
				start();
				now.mockRestore();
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
