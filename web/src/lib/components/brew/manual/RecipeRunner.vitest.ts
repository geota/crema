/** The runner draws the core's view: steps, the current step's actions, and the Done card until it fades. */
import { afterEach, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { ClockCounts, RunActionKind, RunPhase, StepGroup, StepStatus, type RecipeRunView, type StepView } from '#lib/core/crema-core.js';
import type { RecipeRun } from '#lib/brew/recipe-run.svelte.js';
import RecipeRunner from './RecipeRunner.svelte';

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
		done: v.done ?? null,
		busy: false,
		stopped: false,
		act,
		...extra
	} as unknown as RecipeRun;
	return { run, act };
}

let component: ReturnType<typeof mount> | null = null;
function render(run: RecipeRun): HTMLElement {
	const target = document.body.appendChild(document.createElement('div'));
	component = mount(RecipeRunner, { target, props: { run, connected: true, weightG: 12, flowGs: 1.5 } });
	flushSync();
	return target;
}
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

	it('shows the last cup’s Done card on the next cup’s armed view', () => {
		const done = { runId: 'run:0', lines: ['Bloom · 45 g · 0:45', 'Pour · 250 g'], resetLine: 'Back to 15 g for next cup', durationMs: 214_000, fadesAtMs: 9e15 };
		const { run } = fakeRun({ phase: RunPhase.Armed, done, current: 's1', steps: [step('s1', 1, StepStatus.Pending)] });
		const t = render(run);
		expect([...t.querySelectorAll('.rr-done li')].map((li) => li.textContent)).toEqual(done.lines);
		expect(t.textContent).toContain('Back to 15 g for next cup');
		expect(buttons(t)).toEqual([]);
		// The cup that finished: its recipe and how long it took, on the card and the clock.
		expect(t.querySelector('.rr-card .t-eyebrow')?.textContent).toBe('Sample brew');
		expect(t.querySelector('.rr-done-head')?.textContent).toBe('Done · 3:34');
		expect(t.textContent).toContain('Done');
		expect(t.textContent).toContain('03:34');
		expect(t.textContent).not.toContain('Pour to start');
		// The steps under it are the next cup's, labelled and dimmed.
		const list = t.querySelector('section.ms');
		expect(list?.classList.contains('is-dimmed')).toBe(true);
		expect(list?.querySelector('.ms-heading')?.textContent).toBe('Next cup');
	});

	it('armed shows the step it starts on, once, and the clock only says Ready', () => {
		const { run } = fakeRun({
			phase: RunPhase.Armed,
			current: 's1',
			startNote: 'Pour to start',
			steps: [step('s1', 1, StepStatus.Pending, { label: 'Bloom', primary: 'to 45 g' }), step('s2', 2, StepStatus.Pending)]
		});
		const t = render(run);
		expect(t.querySelector('.rr-first')?.textContent).toBe('Bloom · to 45 g');
		expect(t.querySelector('.rr-card .rr-note')?.textContent).toBe('Pour to start');
		// "Pour to start" is said once, on the card, not again over the clock.
		expect(t.textContent?.split('Pour to start').length).toBe(2);
		expect(t.textContent).toContain('Ready');
		expect(t.querySelector('section.ms')?.classList.contains('is-dimmed')).toBe(false);
	});

	it('says when recipe input stopped and needs a reload', () => {
		const { run } = fakeRun({ steps: [] }, { stopped: true });
		expect(render(run).querySelector('[role="alert"]')?.textContent).toContain('Reload');
	});
});
