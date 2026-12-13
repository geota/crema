/**
 * The recipe runner's controller (recipes-unified §3.2, R10): the core's
 * `RecipeRunView` for the stage-2 boot (`appBoot.kind === 'recipes'`), the
 * one clock the screens draw from, and the actions a person takes.
 *
 * Every number and every line is the core's: this only anchors the clocks
 * (`elapsed + (now − at)` while running) and routes an action to the right
 * core entry, Back, Redo and Mark done to the runner's, everything else as a
 * hand input.
 */
import { ClockCounts, RunActionKind, RunPhase, type RecipeRunView, type StepView } from '#lib/core/crema-core.js';
import type { CremaApp } from '#lib/state/app.svelte.js';
import { getSettingsStore } from '#lib/settings/index.js';
import { armScales } from './recipe-scale';
import { getRecipeStore } from './recipes.svelte';
import { getProfileStore } from '#lib/profiles/index.js';

/** The actions the runner's own entry takes (`recipe_live_runner_action`). */
const RUNNER_ACTIONS: ReadonlySet<RunActionKind> = new Set([RunActionKind.Back, RunActionKind.Redo, RunActionKind.MarkDone]);
/** The actions that name a step. */
const STEP_ACTIONS: ReadonlySet<RunActionKind> = new Set([
	RunActionKind.Next,
	RunActionKind.Skip,
	RunActionKind.Back,
	RunActionKind.Redo,
	RunActionKind.MarkDone
]);

/** Phases a run is live in: it holds the picker, the reload and the screen. */
export function runLive(view: RecipeRunView | null | undefined): boolean {
	return view != null && view.runId != null && [RunPhase.Running, RunPhase.Paused].includes(view.phase);
}

/** Whether a run is armed or live (an armed run doesn't lock the picker, §3.4). */
export function runArmedOrLive(view: RecipeRunView | null | undefined): boolean {
	return view != null && view.runId != null && [RunPhase.Armed, RunPhase.Running, RunPhase.Paused].includes(view.phase);
}

/**
 * How far a clock has moved since its anchor. Never negative: a view newer
 * than the ticker's `now` reads as just taken, so the run clock and the step
 * clock move together (one stale `now` once froze one and not the other).
 */
function moved(running: boolean, atMs: number, now: number): number {
	return running ? Math.max(0, now - atMs) : 0;
}

/** A run clock, ms, at `now`. */
export function runClockAt(c: RecipeRunView['clock'], now: number): number {
	return c.elapsedMs + moved(c.running, c.atMs, now);
}

/**
 * Each Shot step's profile, frozen at arm (§3.5): the body its Start runs, by
 * step id. A step whose profile isn't in the library has none, and its Start
 * is refused (Android's `shotProfiles`, R12).
 */
export function shotProfiles(docJson: string): Record<string, unknown> {
	const out: Record<string, unknown> = {};
	let steps: unknown;
	try {
		steps = (JSON.parse(docJson) as { steps?: unknown }).steps;
	} catch {
		return out;
	}
	if (!Array.isArray(steps)) return out;
	const profiles = getProfileStore();
	for (const step of steps as { id?: unknown; kind?: unknown; profile?: { id?: unknown } }[]) {
		if (step?.kind !== 'shot' || typeof step.id !== 'string' || typeof step.profile?.id !== 'string') continue;
		const body = profiles.get(step.profile.id);
		if (body) out[step.id] = body;
	}
	return out;
}

/** A step clock, ms, at `now`: remaining when it counts down, else elapsed. */
export function stepClockAt(c: NonNullable<RecipeRunView['stepClock']>, now: number): number {
	const m = moved(c.running, c.atMs, now);
	return c.counts === ClockCounts.Down ? Math.max(0, c.remainingMs - m) : c.remainingMs + m;
}

export interface RecipeRunInputs {
	app: () => CremaApp | null;
	/** Whether the scale the recipe weighs on is connected (see `recipe-scale.ts`). */
	weighScaleConnected: () => boolean;
}

export class RecipeRun {
	readonly #in: RecipeRunInputs;
	/** Wall-clock now, ticked while a clock runs or a Done card waits to fade. */
	now = $state(Date.now());
	/** An action in flight: the buttons wait for it. */
	busy = $state(false);

	constructor(inputs: RecipeRunInputs) {
		this.#in = inputs;
		$effect(() => {
			const v = this.view;
			const ticking = v != null && (v.clock.running || v.stepClock?.running || (v.done != null && Date.now() < v.done.fadesAtMs));
			if (!ticking) return;
			const t = setInterval(() => (this.now = Date.now()), 250);
			return () => clearInterval(t);
		});
	}

	/** Whether this app runs recipes on the core. */
	get enabled(): boolean {
		return this.#in.app()?.localRecipesEnabled ?? false;
	}
	/** Recipe input stopped (a capture waits to be saved): only a reload recovers. */
	get stopped(): boolean {
		return this.#in.app()?.localRecipeStopped ?? false;
	}
	get view(): RecipeRunView | null {
		return this.#in.app()?.localRecipeView ?? null;
	}
	get phase(): RunPhase | null {
		return this.view?.phase ?? null;
	}
	get live(): boolean {
		return runLive(this.view);
	}
	get armedOrLive(): boolean {
		return runArmedOrLive(this.view);
	}
	get current(): StepView | undefined {
		const v = this.view;
		return v?.current ? v.steps.find((s) => s.id === v.current) : undefined;
	}
	/** The run's elapsed time, ms. */
	get elapsedMs(): number {
		const c = this.view?.clock;
		return c ? runClockAt(c, this.now) : 0;
	}
	/** The current step's clock, ms: remaining when it counts down, else elapsed. */
	get stepClockMs(): number | null {
		const c = this.view?.stepClock;
		return c ? stepClockAt(c, this.now) : null;
	}
	/** The last cup's card, until it fades. */
	get done() {
		const d = this.view?.done;
		return d && this.now < d.fadesAtMs ? d : null;
	}

	/** Arm `recipeId` for this cup. False when it can't be run here. */
	async arm(recipeId: string, startOnPour = true): Promise<boolean> {
		const app = this.#in.app();
		const doc = getRecipeStore().docJson(recipeId);
		if (!app?.localRecipesEnabled || !doc) return false;
		const prefs = getSettingsStore().current;
		const arm = {
			cup: { scales: armScales(this.#in.weighScaleConnected()) },
			units: { weight: prefs.weightUnit, temp: prefs.tempUnit },
			startOnPour,
			sensorLagMs: 0
		};
		await this.#do(() => app.armLocalRecipe(doc, arm, {}, shotProfiles(doc)));
		return true;
	}

	/** Take `action` on the run (on `stepId`, or the current step). */
	async act(action: RunActionKind, stepId?: string): Promise<void> {
		const app = this.#in.app();
		const runId = this.view?.runId;
		if (!app || !runId) return;
		// A step's actions name their step; the run's (Start, Pause, Resume, End) don't.
		const sid = STEP_ACTIONS.has(action) ? (stepId ?? this.view?.current) : undefined;
		const req = sid ? { runId, action, stepId: sid } : { runId, action };
		await this.#do(() => (RUNNER_ACTIONS.has(action) ? app.localRecipeRunnerAction(req) : app.localRecipeHandAction(req)));
	}

	async #do(work: () => Promise<void>): Promise<void> {
		this.busy = true;
		try {
			await work();
		} finally {
			this.busy = false;
			this.now = Date.now();
		}
	}
}
