/**
 * The recipe runner's controller (recipes-unified §3.2, R10): the core's
 * `RecipeRunView` for the stage-2 boot (`appBoot.kind === 'recipes'`), the
 * one clock the screens draw from, and the actions a person takes.
 *
 * Every number and every line is the core's: this only anchors the clocks
 * (`elapsed + (now − at)` while running) and routes an action to the right
 * core entry: Start on a machine step to the core's own start for its flow
 * (`startMachine`, R9 §3.7, #808), Back, Redo and Mark done to the runner's,
 * everything else as a hand input.
 */
import { ClockCounts, DeviceRole, RunActionKind, RunPhase, StepGroup, StepKindName, StepStatus, WaterFollowKind, type DoneCard, type RecipeEditorView, type RecipeRunView, type StepView } from '#lib/core/crema-core.js';
import { untrack } from 'svelte';
import { toast } from '#lib/components/shared/toast.svelte.js';
import type { CremaApp } from '#lib/state/app.svelte.js';
import { getSettingsStore } from '#lib/settings/index.js';
import { primeBrewCues, type StepCueKind } from './cues';
import { armScales } from './recipe-scale';
import { getRecipeStore, type DocRecipe } from './recipes.svelte';
import { methodLabel } from './methods';
import { editorView } from './recipe-doc';
import { getProfileStore } from '#lib/profiles/index.js';

/** The actions the runner's own entry takes (`recipe_live_runner_action`). */
const RUNNER_ACTIONS: ReadonlySet<RunActionKind> = new Set([RunActionKind.Back, RunActionKind.Redo, RunActionKind.MarkDone]);

/** On a machine step these are the runner's, not the hand input's (§3.10). */
const MACHINE_STEP_ACTIONS: ReadonlySet<RunActionKind> = new Set([RunActionKind.Pause, RunActionKind.Resume, RunActionKind.Skip, RunActionKind.End]);

/** Phases a machine step's Start is taken in: never a paused or parked run (§3.7). */
const START_PHASES: ReadonlySet<RunPhase> = new Set([RunPhase.Armed, RunPhase.Running]);

/** The runner's main button (Android's `RunFoot`): arm, Start, a machine step's Start, Start steam, Wake, a flow's Stop or Purge, End. */
export type RunFoot = 'arm' | 'start' | 'startMachine' | 'startSteam' | 'wake' | 'stop' | 'purge' | 'end';

/** What Brew's own Stop would do now: stop a flow, purge a puffing wand, nothing to a steam only the group head ends (`end`), or no flow. */
export type FlowStop = 'stop' | 'purge' | 'end' | null;

/** The step a Start is for: the current one, or the first while armed. */
export function activeStep(view: RecipeRunView | null | undefined): StepView | undefined {
	if (!view) return undefined;
	return view.current ? view.steps.find((s) => s.id === view.current) : view.phase === RunPhase.Armed ? view.steps[0] : undefined;
}

/**
 * Whether the tap that starts a recipe on `step` starts the machine too. A
 * Steam step waits for its own Start steam, with the wand in the milk (#856).
 */
const startsMachine = (step: StepView | undefined): boolean => step?.group === StepGroup.Machine && step.kind !== StepKindName.Steam;

/**
 * The main button for `view` (Android's `runFoot`). Armed, it follows the
 * step the core points at (`view.current`, the first runnable one), never
 * `steps[0]`: a run whose first step can't run here starts on the next.
 * An armed run of another recipe than `recipeId` (Brew's selection) is
 * re-armed: the button starts what Brew shows. A flow Brew could
 * stop (`flow`) makes it that Stop, whatever the step, and with no run (a
 * shot begun at the group head): Brew's own is hidden wherever this shows.
 * With no flow, `asleep` (the DE1 sleeps and the recipe needs it) makes any
 * start Wake; a hand step's End stays.
 */
export function runFoot(view: RecipeRunView | null | undefined, recipeId?: string | null, flow: FlowStop = null, asleep = false): RunFoot {
	// Between the shot and its water (#864) nothing flows, and the button is Stop.
	if (flow === null && waterCountingDown(view)) return 'stop';
	if (flow === 'end') return runLive(view) ? 'end' : restFoot(view, recipeId);
	if (flow) return flow;
	const foot = restFoot(view, recipeId);
	return asleep && foot !== 'end' ? 'wake' : foot;
}

/** The hot water after the shot is about to start by itself, or was asked for (#864). */
export function waterCountingDown(view: RecipeRunView | null | undefined): boolean {
	return runLive(view) && view?.waterFollow?.kind === WaterFollowKind.Countdown;
}

/** {@link runFoot} with no flow to stop. */
function restFoot(view: RecipeRunView | null | undefined, recipeId?: string | null): RunFoot {
	if (!view?.runId) return 'arm';
	if (view.phase === RunPhase.Armed) {
		if (recipeId != null && view.recipeId !== recipeId) return 'arm';
		return startsMachine(activeStep(view)) ? 'startMachine' : 'start';
	}
	if (runLive(view)) {
		const c = activeStep(view);
		if (c?.group !== StepGroup.Machine || c.status !== StepStatus.Current) return 'end';
		return c.kind === StepKindName.Steam ? 'startSteam' : 'startMachine';
	}
	return 'arm';
}

/**
 * What the main button showed when it was pressed: its action, run and
 * step. A press acts on that, never on what the button became (#1057).
 */
export interface FootPress {
	foot: RunFoot;
	runId: string | null;
	stepId: string | null;
}

/** The main button's identity for `view`: a change of any part is a new button. */
export function footPress(view: RecipeRunView | null | undefined, recipeId?: string | null, flow: FlowStop = null, asleep = false): FootPress {
	return { foot: runFoot(view, recipeId, flow, asleep), runId: view?.runId ?? null, stepId: activeStep(view)?.id ?? null };
}

/** Recipe `id` as the core draws it, before a run is armed; null when it can't be read. */
function recipePreview(id: string): RecipeEditorView | null {
	const doc = getRecipeStore().docJson(id);
	if (!doc) return null;
	try {
		return editorView(JSON.parse(doc));
	} catch {
		return null;
	}
}

/** Recipe `id`'s steps (Android's `previewSteps`): the ready card lists them. Empty when it can't be read. */
export function previewSteps(id: string): StepView[] {
	return recipePreview(id)?.steps ?? [];
}

/** The scale recipe `id` weighs on (#877): the brew scale unless it chose the dose scale. */
export function recipeWeighsOn(id: string): DeviceRole {
	return recipePreview(id)?.weighOn ?? DeviceRole.CupScale;
}

/** Whether recipe `id` has a step the DE1 makes: the core's `needs`. */
export function recipeNeedsDe1(id: string): boolean {
	return recipePreview(id)?.needs.includes(DeviceRole.De1) ?? false;
}

/**
 * A recipe's line under its name where no dose line can be drawn (a
 * machine step, a tea, mixed steps): its method, else its steps
 * ("Shot → Hot water"). Never a bare "Steps".
 */
export function docRecipeLine(r: DocRecipe): string {
	if (r.method) return methodLabel(r.method);
	return previewSteps(r.id)
		.map((s) => s.label)
		.join(' → ');
}

/**
 * A recipe only the runner brews as a row of Brew's pickers (Android
 * #1066): its line, and what its icon is drawn from.
 */
export function docPickerRow(d: DocRecipe): { id: string; name: string; line: string; method: string; icon: string | null; search: string } {
	const line = docRecipeLine(d);
	return { id: d.id, name: d.name, line, method: d.method ?? 'espresso', icon: d.icon ?? null, search: `${d.name} ${line}`.toLowerCase() };
}

/** A finished run's Done card as Brew shows it: the core's card and the recipe it was. */
export interface FinishedRun {
	card: DoneCard;
	recipeName: string | null;
}

/**
 * The Done card after `view` (Android's `finishedAfter`, #1060): a run
 * moving, or one a hub armed (#865), clears it; the core's card for a run not shown yet replaces it;
 * otherwise it stays, past the core's 60 s fade. The card the person
 * `closed` doesn't come back.
 */
export function finishedAfter(shown: FinishedRun | null, view: RecipeRunView | null | undefined, closed: string | null): FinishedRun | null {
	if (runLive(view) || (view?.phase === RunPhase.Armed && view.armedBy != null)) return null;
	const card = view?.done;
	if (!card) return shown;
	if (card.runId === closed) return null;
	if (shown?.card.runId === card.runId) return { ...shown, card };
	return { card, recipeName: view?.recipeName ?? null };
}

/** The same button: same action, run and step. */
export function samePress(a: FootPress, b: FootPress): boolean {
	return a.foot === b.foot && a.runId === b.runId && a.stepId === b.stepId;
}

/**
 * Why a machine step's Start can't be taken here, or `null` when it can
 * (the shell's half of §3.7): not on this device's run, not the step the
 * card shows, or a paused or parked run. The core checks those again, and
 * owns the rest: a flow running on the DE1 ("Finish steaming first"), a
 * shot starting, a step with no frozen profile.
 */
export function machineStartRefusal(view: RecipeRunView | null | undefined, stepId: string | undefined, local: boolean): string | null {
	if (!local || !view?.runId) return 'Start it on the device running the recipe';
	const step = activeStep(view);
	if (!step || step.group !== StepGroup.Machine || (stepId != null && stepId !== step.id) || !START_PHASES.has(view.phase)) {
		return 'Not on this step';
	}
	return null;
}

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

/** What an arm of recipe `id` says of this cup: its connected scale, the units and whether the first pour starts it. */
export function armPlan(id: string, connected: (role: DeviceRole) => boolean, startOnPour: boolean) {
	const prefs = getSettingsStore().current;
	return {
		cup: { scales: armScales(recipeWeighsOn(id), connected) },
		units: { weight: prefs.weightUnit, temp: prefs.tempUnit },
		startOnPour,
		sensorLagMs: 0
	};
}

/** A step clock, ms, at `now`: remaining when it counts down, else elapsed. */
export function stepClockAt(c: NonNullable<RecipeRunView['stepClock']>, now: number): number {
	const m = moved(c.running, c.atMs, now);
	return c.counts === ClockCounts.Down ? Math.max(0, c.remainingMs - m) : c.remainingMs + m;
}

/** How long the step card keeps a cue's flash, ms: past its 900 ms animation. */
export const STEP_FLASH_MS = 1000;

export interface RecipeRunInputs {
	app: () => CremaApp | null;
	/** Brew's selected recipe: an armed run of another is re-armed by Start. */
	recipeId?: () => string | null;
	/** What Brew's own Stop would do now. */
	flow?: () => FlowStop;
	/** Brew's own Stop. */
	stopFlow?: () => Promise<void>;
	/** The DE1 is connected and asleep. */
	asleep?: () => boolean;
	/** The Coffee button's Wake: does nothing once the DE1 is awake. */
	wake?: () => Promise<void>;
	/** Whether the scale in a role is connected (see `recipe-scale.ts`). */
	scaleConnected: (role: DeviceRole) => boolean;
}

export class RecipeRun {
	readonly #in: RecipeRunInputs;
	/** Wall-clock now, ticked while a clock runs or a Done card waits to fade. */
	now = $state(Date.now());
	/** An action in flight: the buttons wait for it. */
	busy = $state(false);
	/** The cue the step card flashes on now, whatever the sound setting; null between cues. */
	flash = $state<StepCueKind | null>(null);
	/** The run that just finished, shown in place of the runner (see {@link finishedAfter}). */
	#finished = $state<FinishedRun | null>(null);
	/** The run whose Done card the person closed. */
	#closed: string | null = null;

	constructor(inputs: RecipeRunInputs) {
		this.#in = inputs;
		$effect(() => {
			const v = this.view;
			const ticking = v != null && (v.clock.running || v.stepClock?.running);
			if (!ticking) return;
			const t = setInterval(() => (this.now = Date.now()), 250);
			return () => clearInterval(t);
		});
		$effect(() => {
			const v = this.view;
			untrack(() => (this.#finished = finishedAfter(this.#finished, v, this.#closed)));
		});
		// The step card flashes on the app's step cues, but not on one from
		// before this page opened.
		let cue = untrack(() => this.#in.app()?.stepCue ?? null);
		$effect(() => {
			const next = this.#in.app()?.stepCue ?? null;
			if (next === cue) return;
			cue = next;
			if (next) this.#flashOn(next.kind);
		});
		$effect(() => () => this.#endFlash());
	}

	#frame = 0;
	#flashEnd: ReturnType<typeof setTimeout> | undefined;

	/** Flash the step card for `kind`, from the next frame, so a second cue plays it again. */
	#flashOn(kind: StepCueKind): void {
		this.#endFlash();
		this.#frame = requestAnimationFrame(() => (this.flash = kind));
		// It takes back the frame too: a hidden page draws none, and would flash later with no end.
		this.#flashEnd = setTimeout(() => this.#endFlash(), STEP_FLASH_MS);
	}

	#endFlash(): void {
		cancelAnimationFrame(this.#frame);
		clearTimeout(this.#flashEnd);
		this.flash = null;
	}

	/** Whether this app runs recipes on the core. */
	get enabled(): boolean {
		return this.#in.app()?.localRecipesEnabled ?? false;
	}
	/** Recipe input stopped (the core was reset or failed): only a reload recovers. */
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
	/** The run that just finished, until the next run moves or the person closes it. */
	get finished(): FinishedRun | null {
		return this.#finished;
	}

	/** Close the Done card: the runner comes back, ready for the next cup. */
	closeFinished(): void {
		this.#closed = this.#finished?.card.runId ?? this.#closed;
		this.#finished = null;
	}

	/** Brew's selected recipe. */
	get #recipeId(): string | null {
		return this.#in.recipeId?.() ?? null;
	}

	/** Recipe `id` as it would start now, with this cup's dose; null when the core can't say. */
	ready(id: string): RecipeRunView | null {
		const doc = getRecipeStore().docJson(id);
		return doc ? (this.#in.app()?.recipeReadyView(doc) ?? null) : null;
	}

	/** Arm `recipeId` for this cup. False when it can't be run here. */
	async arm(recipeId: string, startOnPour = true): Promise<boolean> {
		const app = this.#in.app();
		const doc = getRecipeStore().docJson(recipeId);
		if (!app?.localRecipesEnabled || !doc) {
			toast.info("This recipe can't run here.");
			return false;
		}
		const arm = armPlan(recipeId, this.#in.scaleConnected, startOnPour);
		let refused: string | null = null;
		await this.#do(async () => {
			refused = await app.armLocalRecipe(doc, arm, {}, shotProfiles(doc));
		});
		if (refused) {
			toast.info(refused);
			return false;
		}
		return true;
	}

	/**
	 * The foot's one Start (Android's `armAndStart`, #1060): arm `recipeId`
	 * and start it in the same tap. A machine first step's Start goes to the
	 * machine. False when the arm didn't take.
	 */
	async armAndStart(recipeId: string): Promise<boolean> {
		if (!(await this.arm(recipeId))) return false;
		const v = this.view;
		if (v?.phase !== RunPhase.Armed || v.recipeId !== recipeId) {
			toast.info("This recipe can't run here.");
			return false;
		}
		await this.act(RunActionKind.Start);
		return true;
	}

	/**
	 * Take `action` on the run (on `stepId`, or the current step). With
	 * `press`, what its button showed when pressed, only while the run is
	 * still on that step.
	 */
	async act(action: RunActionKind, stepId?: string, press: FootPress | null = null): Promise<void> {
		const app = this.#in.app();
		const runId = this.view?.runId;
		if (!app || !runId) return;
		if (press && (press.runId !== runId || press.stepId !== this.press.stepId)) {
			toast.info('That has already moved on');
			return;
		}
		// Start on a machine step is the core's start for its flow (as Android).
		if (action === RunActionKind.StartMachine || (action === RunActionKind.Start && startsMachine(activeStep(this.view)))) {
			await this.startMachine(stepId);
			return;
		}
		// The step shown: the core refuses the tap if the run left it while
		// this waited its turn. Start names none.
		const sid = action === RunActionKind.Start ? undefined : (stepId ?? this.view?.current);
		const req = sid ? { runId, action, stepId: sid } : { runId, action };
		const onMachine = runLive(this.view) && this.current?.group === StepGroup.Machine && MACHINE_STEP_ACTIONS.has(action);
		let refused: string | null = null;
		await this.#do(async () => {
			if (RUNNER_ACTIONS.has(action)) refused = await app.localRecipeRunnerAction(req);
			else refused = await (onMachine ? app.localRecipeMachineStepAction(req) : app.localRecipeHandAction(req));
		});
		// The core refused, changing nothing: only a message.
		if (refused) toast.info(refused);
	}

	/**
	 * The DE1 sleeps and the recipe needs it: the live run (its machine steps
	 * are the ones with a start), else the recipe a start would begin.
	 */
	readonly #asleep = $derived.by(() => {
		if (!this.#in.asleep?.()) return false;
		if (this.live) return true;
		const id = this.#recipeId ?? this.view?.recipeId;
		return id != null && recipeNeedsDe1(id);
	});

	/** The main button now (Android's `RunFoot`). */
	get foot(): RunFoot {
		return this.press.foot;
	}

	/** The main button's identity now. */
	get press(): FootPress {
		return footPress(this.view, this.#recipeId, this.#in.flow?.(), this.#asleep);
	}

	/**
	 * The main button's action for `press`, what it showed when pressed. If
	 * the button has since become another (End turned Start as a step
	 * advanced), nothing is done: a press never starts what it didn't show.
	 * Arm is the caller's.
	 */
	async actFoot(press: FootPress): Promise<void> {
		if (press.foot === 'arm') return;
		if (!samePress(press, this.press)) {
			toast.info('That has already moved on');
			return;
		}
		// Not an action on the run: it goes on when the flow ends, as for any end.
		if (press.foot === 'stop' || press.foot === 'purge') await this.#in.stopFlow?.();
		// Only wakes the DE1: the recipe waits for its Start.
		else if (press.foot === 'wake') await this.#in.wake?.();
		else if (press.foot === 'start') await this.act(RunActionKind.Start);
		else if (press.foot === 'startMachine' || press.foot === 'startSteam') await this.startMachine(press.stepId ?? undefined);
		else await this.act(RunActionKind.End);
	}

	/**
	 * Start the machine step `stepId` (else the active one): the core starts
	 * its Shot on the step's frozen profile, its Steam or its Hot water. False, with a
	 * message, when it can't here or the core refuses; a refusal changes
	 * nothing.
	 */
	async startMachine(stepId?: string): Promise<boolean> {
		const app = this.#in.app();
		const view = this.view;
		const refusal = machineStartRefusal(view, stepId, app?.localRecipesEnabled ?? false);
		const step = activeStep(view);
		if (refusal || !app || !view?.runId || !step) {
			toast.info(refusal ?? 'Not on this step');
			return false;
		}
		let refused: string | null = null;
		await this.#do(async () => {
			refused = await app.localRecipeStartMachine({ runId: view.runId!, stepId: step.id, action: RunActionKind.StartMachine });
		});
		if (refused) {
			toast.info(refused);
			return false;
		}
		return true;
	}

	async #do(work: () => Promise<void>): Promise<void> {
		// Still in the tap: the browser lets sound start only from one.
		primeBrewCues();
		this.busy = true;
		try {
			await work();
		} finally {
			this.busy = false;
			this.now = Date.now();
		}
	}
}
