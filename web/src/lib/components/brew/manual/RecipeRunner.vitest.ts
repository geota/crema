/**
 * The runner draws the core's view: steps and the current step's actions
 * while a run moves; before it, one card with the recipe and its steps; after
 * it, the Done card in the runner's place (Android #1060).
 */
import { afterEach, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { ClockCounts, RunActionKind, RunPhase, StepGroup, StepKindName, StepStatus, type BrewRecipe, type RecipeRunView, type StepView } from '#lib/core/crema-core.js';
import type { FinishedRun, RecipeRun } from '#lib/brew/recipe-run.svelte.js';
import type { ShotRow } from '#lib/history/model.js';
import RecipeRunner from './RecipeRunner.svelte';

const preview = vi.hoisted(() => ({ steps: [] as unknown[] }));
vi.mock('#lib/brew/recipe-run.svelte.js', async (importOriginal) => ({
	...(await importOriginal<typeof import('#lib/brew/recipe-run.svelte.js')>()),
	previewSteps: () => preview.steps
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
		busy: false,
		stopped: false,
		act,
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
		expect(act).toHaveBeenCalledWith(RunActionKind.Next);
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

	it('says when recipe input stopped and needs a reload', () => {
		const { run } = fakeRun({ steps: [] }, { stopped: true });
		expect(render(run).querySelector('[role="alert"]')?.textContent).toContain('Reload');
	});
});
