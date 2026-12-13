<script lang="ts">
	/**
	 * `RecipeRunner` — Brew's Manual page on the recipe runner (recipes-unified
	 * §3.2, R10): the core's `RecipeRunView` in the dashboard's frame, for the
	 * stage-2 boot. It takes `ManualBrew`'s place; the old facade boot keeps
	 * `ManualBrew`.
	 *
	 * - Left column: the run clock, then the steps (glyph, label, the core's
	 *   key numbers, status), the current one highlighted.
	 * - Tiles: Weight / Flow against the step's target, then the current step:
	 *   its prep and body lines, its clock (the time left on a countdown) and
	 *   progress, and the actions the core allows on it. Its label and numbers
	 *   are its highlighted row, so the card doesn't repeat them.
	 * - The big clock is the run's elapsed time; the card's is the step's.
	 * - No chart area: the page takes its content's height until this path
	 *   has a live series to draw.
	 * - The last cup's Done card, on the next cup's armed view, until it fades.
	 *
	 * The foot (Start / Pause / End) stays in `BrewDashboard`.
	 */
	import { ClockCounts, RunActionKind, RunPhase, StepStatus } from '#lib/core/crema-core.js';
	import type { RecipeRun } from '#lib/brew/recipe-run.svelte.js';
	import { recipeFlowRunning } from '#lib/brew/pick-gate.js';
	import { convertWeight, getSettingsStore } from '#lib/settings/index.js';
	import ExtractionTimer from '../ExtractionTimer.svelte';
	import ChannelReadout from '../ChannelReadout.svelte';
	import ManualSteps, { type StepRow } from './ManualSteps.svelte';

	let {
		run,
		connected,
		weightG,
		flowGs,
		onTare,
		tareFlash = false
	}: {
		run: RecipeRun;
		connected: boolean;
		/** Live net weight, grams, from the scale the recipe weighs on. */
		weightG: number | null;
		flowGs: number | null;
		onTare?: () => void;
		tareFlash?: boolean;
	} = $props();

	const prefs = $derived(getSettingsStore().current);
	const view = $derived(run.view);
	const current = $derived(run.current);
	const weightM = $derived(convertWeight(connected ? weightG : null, prefs.weightUnit));
	const targetM = $derived(convertWeight(current?.target?.g ?? null, prefs.weightUnit));
	const flowVal = $derived(connected && flowGs != null && Number.isFinite(flowGs) ? flowGs.toFixed(1) : '—');

	/** The last cup's Done card, until it fades: the clock and the card are that cup's, the steps the next cup's. */
	const done = $derived(run.done);
	/** The step an armed run starts on: the one the core points at. */
	const first = $derived(view?.phase === RunPhase.Armed ? view.steps.find((s) => s.id === view.current) : undefined);

	const caption = $derived.by(() => {
		if (done) return 'Done';
		switch (view?.phase) {
			case RunPhase.Armed:
				// The card says how it starts; the clock only that it's ready.
				return 'Ready';
			case RunPhase.Paused:
				return 'Paused';
			case RunPhase.Done:
			case RunPhase.Ended:
				return 'Finished';
			case RunPhase.Running:
				return current?.label ?? 'Brewing';
			default:
				return 'Ready';
		}
	});

	/** "m:ss" for a countdown, ms: whole seconds left, so it reads 0:40 at the start and 0:00 at the end. */
	function countdown(ms: number): string {
		return mss(Math.ceil(ms / 1000));
	}
	function mss(s: number): string {
		return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`;
	}
	const stepCountsDown = $derived(view?.stepClock?.counts === ClockCounts.Down);

	const STATUS_LABEL: Partial<Record<StepStatus, string>> = {
		[StepStatus.Done]: 'Done',
		[StepStatus.Skipped]: 'Skipped',
		[StepStatus.Redone]: 'Redone',
		[StepStatus.Unconfirmed]: 'Not confirmed',
		[StepStatus.NotRun]: 'Not run'
	};

	/** The steps as Manual's list draws them: the core's label, key numbers and outcome. */
	const rows = $derived<StepRow[]>(
		(view?.steps ?? []).map((s) => ({
			label: s.label,
			spec: s.primary ?? '',
			note: s.secondary ?? null,
			tap: s.ends.holdsForTap,
			status: STATUS_LABEL[s.status] ?? null
		}))
	);
	const currentIndex = $derived(view?.steps.findIndex((s) => s.id === view.current) ?? -1);

	/** The current step's actions, as the core allows them. */
	const stepActions = $derived.by(() => {
		const a = current?.actions;
		if (!a || !run.live) return [];
		// While the machine pours, steams or pulls, the core takes no Pause or
		// Skip: they wait for the flow (#1057).
		const flowing = recipeFlowRunning();
		return [
			run.phase === RunPhase.Running && { kind: RunActionKind.Pause, label: 'Pause', waits: flowing },
			run.phase === RunPhase.Paused && { kind: RunActionKind.Resume, label: 'Resume' },
			a.back && { kind: RunActionKind.Back, label: 'Back' },
			a.redo && { kind: RunActionKind.Redo, label: 'Redo' },
			a.skip && { kind: RunActionKind.Skip, label: 'Skip', waits: flowing },
			a.markDone && { kind: RunActionKind.MarkDone, label: 'Mark done' },
			a.next && { kind: RunActionKind.Next, label: 'Next' }
		].filter((x): x is { kind: RunActionKind; label: string; waits?: boolean } => !!x);
	});
</script>

<div class="crema-dash-main mb rr" data-testid="recipe-runner">
	<div class="crema-dash-timercol">
		<ExtractionTimer seconds={(done ? (done.durationMs ?? 0) : run.elapsedMs) / 1000} step={caption} />
		<ManualSteps items={rows} current={run.live ? currentIndex : null} heading={done ? 'Next cup' : null} dimmed={!!done} />
	</div>
	<div class="crema-dash-chartcol">
		<div class="crema-readouts mb-tiles">
			<ChannelReadout
				icon="scales"
				label="WEIGHT"
				value={weightM.value}
				unit={weightM.unit}
				color="var(--tel-weight)"
				target={current?.target && run.live ? targetM.value : undefined}
				secondaryLabel="FLOW"
				secondaryValue={flowVal}
				secondaryUnit="g/s"
				secondaryColor="var(--tel-weight-2)"
				onclick={connected && !run.live ? onTare : undefined}
				flash={tareFlash}
			/>
			<div class="mb-step">
				<div class="rr-card" aria-live="polite">
					{#if done}
						{@const d = done}
						<!-- What the cup was (§3.12): its recipe, how long it took, a line per step. -->
						<div class="t-eyebrow">{view?.recipeName ?? 'Recipe'}</div>
						<p class="rr-done-head">Done · {mss(Math.round((d.durationMs ?? 0) / 1000))}</p>
						<ul class="rr-done">
							{#each d.lines as line, i (i)}<li>{line}</li>{/each}
						</ul>
						{#if d.resetLine}<p class="rr-note">{d.resetLine}</p>{/if}
						{#if d.grindLine}<p class="rr-note">{d.grindLine}</p>{/if}
					{:else if current && run.live}
						<!-- The step's label and numbers are its highlighted row; the card adds its clock, progress and actions. -->
						{#if current.prep}<p class="rr-note">{current.prep}</p>{/if}
						{#if current.body}<p class="rr-body">{current.body}</p>{/if}
						<!-- The time left on a timed step, else the step's target: never a second
						     elapsed clock, the big clock is the run's (Android's stepFigure). -->
						{#if stepCountsDown && run.stepClockMs != null}
							<div class="rr-clock">{countdown(run.stepClockMs)} <span class="rr-clock-unit">left</span></div>
						{:else if current.primary}
							<div class="rr-clock">{current.primary}</div>
						{/if}
						{#if current.progress != null}
							<div class="rr-progress" role="progressbar" aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(current.progress * 100)}>
								<span style="width:{Math.min(100, Math.max(0, current.progress * 100))}%"></span>
							</div>
						{/if}
						{#if stepActions.length > 0}
							<div class="rr-actions">
								{#each stepActions as a (a.kind)}
									<button type="button" class="rr-btn" disabled={run.busy || a.waits} onclick={() => void run.act(a.kind)}>{a.label}</button>
								{/each}
							</div>
						{/if}
					{:else if first}
						<!-- Armed: the step it starts on, and how it starts. -->
						<div class="t-eyebrow">{view?.recipeName ?? 'Recipe'}</div>
						<p class="rr-first">{first.label}{#if first.primary}<span class="rr-first-spec">{` · ${first.primary}`}</span>{/if}</p>
						<p class="rr-note">{view?.startNote ?? 'Pour to start, or tap Start now'}</p>
					{:else}
						<!-- Picked, not armed yet (after a reload, or parked). -->
						<div class="t-eyebrow">{view?.recipeName ?? 'Recipe'}</div>
						<p class="rr-note">Start brew sets it out</p>
					{/if}
				</div>
			</div>
		</div>
		{#if run.stopped}
			<p class="rr-stopped" role="alert">The recipe is waiting to be saved. Reload to finish it.</p>
		{/if}
	</div>
</div>

<style>
	.mb-step {
		grid-column: 2 / -1;
		display: flex;
		min-width: 0;
	}
	@container brew-chartcol (max-width: 440px) {
		.mb-step {
			grid-column: 1 / -1;
		}
	}
	/* The weight tile's target stays on one line. */
	.rr :global(.crema-readout-target) {
		white-space: nowrap;
		overflow: hidden;
		text-overflow: ellipsis;
	}
	.rr-card {
		flex: 1;
		display: flex;
		flex-direction: column;
		gap: 6px;
		padding: 14px 16px;
		border-radius: var(--radius-md);
		background: rgba(var(--tint-rgb), 0.04);
		font-family: var(--font-sans);
	}
	.rr-clock {
		font-family: var(--font-mono);
		font-size: 28px;
		color: var(--fg-1);
	}
	.rr-clock-unit {
		font-family: var(--font-sans);
		font-size: 13px;
		color: var(--fg-muted);
	}
	.rr-done-head,
	.rr-first {
		margin: 0;
		font-size: 15px;
		font-weight: 600;
		color: var(--fg-1);
	}
	.rr-first-spec {
		font-weight: 400;
		color: var(--fg-muted);
	}
	.rr-note,
	.rr-body {
		margin: 0;
		font-size: 13px;
		color: var(--fg-muted);
	}
	.rr-body {
		color: var(--fg-2);
	}
	.rr-progress {
		height: 4px;
		border-radius: 2px;
		background: rgba(var(--tint-rgb), 0.12);
		overflow: hidden;
	}
	.rr-progress > span {
		display: block;
		height: 100%;
		background: var(--fg-accent);
	}
	.rr-actions {
		display: flex;
		flex-wrap: wrap;
		gap: 8px;
		margin-top: 4px;
	}
	.rr-btn {
		font: inherit;
		font-size: 13px;
		padding: 6px 12px;
		border-radius: var(--radius-pill);
		border: 1px solid rgba(var(--tint-rgb), 0.2);
		background: transparent;
		color: var(--fg-1);
		cursor: pointer;
	}
	.rr-btn:disabled {
		opacity: 0.5;
		cursor: default;
	}
	.rr-done {
		margin: 0;
		padding-left: 18px;
		font-size: 13px;
		color: var(--fg-2);
	}
	.rr-stopped {
		margin: 8px 0 0;
		font-family: var(--font-sans);
		font-size: 13px;
		color: var(--danger);
	}
</style>
