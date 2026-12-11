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
	 *   its prep and body lines, its clock and progress, and the actions the
	 *   core allows on it (Next, Skip, Back, Redo, Mark done).
	 * - The last cup's Done card, on the next cup's armed view, until it fades.
	 *
	 * The foot (Start / Pause / End) stays in `BrewDashboard`.
	 */
	import { RunActionKind, RunPhase, StepStatus } from '#lib/core/crema-core.js';
	import type { RecipeRun } from '#lib/brew/recipe-run.svelte.js';
	import { convertWeight, getSettingsStore } from '#lib/settings/index.js';
	import ExtractionTimer from '../ExtractionTimer.svelte';
	import ChannelReadout from '../ChannelReadout.svelte';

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

	const caption = $derived.by(() => {
		switch (view?.phase) {
			case RunPhase.Armed:
				return view.startNote ?? 'Pour to start';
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

	/** "m:ss" for a clock, ms. */
	function clock(ms: number): string {
		const s = Math.floor(ms / 1000);
		return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`;
	}

	const STATUS_LABEL: Partial<Record<StepStatus, string>> = {
		[StepStatus.Done]: 'Done',
		[StepStatus.Skipped]: 'Skipped',
		[StepStatus.Redone]: 'Redone',
		[StepStatus.Unconfirmed]: 'Not confirmed',
		[StepStatus.NotRun]: 'Not run'
	};

	/** The current step's actions, as the core allows them. */
	const stepActions = $derived.by(() => {
		const a = current?.actions;
		if (!a || !run.live) return [];
		return [
			run.phase === RunPhase.Running && { kind: RunActionKind.Pause, label: 'Pause' },
			run.phase === RunPhase.Paused && { kind: RunActionKind.Resume, label: 'Resume' },
			a.back && { kind: RunActionKind.Back, label: 'Back' },
			a.redo && { kind: RunActionKind.Redo, label: 'Redo' },
			a.skip && { kind: RunActionKind.Skip, label: 'Skip' },
			a.markDone && { kind: RunActionKind.MarkDone, label: 'Mark done' },
			a.next && { kind: RunActionKind.Next, label: 'Next' }
		].filter((x): x is { kind: RunActionKind; label: string } => !!x);
	});
</script>

<div class="crema-dash-main mb rr" data-testid="recipe-runner">
	<div class="crema-dash-timercol">
		<ExtractionTimer seconds={run.elapsedMs / 1000} step={caption} />
		<ol class="rr-steps" aria-label="Steps">
			{#each view?.steps ?? [] as s (s.id)}
				<li class="rr-step" class:is-current={s.id === view?.current && run.live} data-status={s.status}>
					<span class="rr-glyph" aria-hidden="true">{s.glyph}</span>
					<span class="rr-step-main">
						<span class="rr-step-label">{s.label}</span>
						{#if s.primary}<span class="rr-step-num">{s.primary}</span>{/if}
					</span>
					{#if STATUS_LABEL[s.status]}<span class="rr-step-status">{STATUS_LABEL[s.status]}</span>{/if}
				</li>
			{/each}
		</ol>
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
					{#if run.done}
						{@const d = run.done}
						<div class="t-eyebrow">Done</div>
						<ul class="rr-done">
							{#each d.lines as line, i (i)}<li>{line}</li>{/each}
						</ul>
						{#if d.resetLine}<p class="rr-note">{d.resetLine}</p>{/if}
						{#if d.grindLine}<p class="rr-note">{d.grindLine}</p>{/if}
					{:else if current && run.live}
						<div class="t-eyebrow">Step {current.number}</div>
						<div class="rr-card-label">{current.label}</div>
						{#if current.prep}<p class="rr-note">{current.prep}</p>{/if}
						{#if current.primary}<div class="rr-card-num">{current.primary}</div>{/if}
						{#if current.secondary}<p class="rr-note">{current.secondary}</p>{/if}
						{#if current.body}<p class="rr-body">{current.body}</p>{/if}
						{#if run.stepClockMs != null}<div class="rr-clock">{clock(run.stepClockMs)}</div>{/if}
						{#if current.progress != null}
							<div class="rr-progress" role="progressbar" aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(current.progress * 100)}>
								<span style="width:{Math.min(100, Math.max(0, current.progress * 100))}%"></span>
							</div>
						{/if}
						{#if stepActions.length > 0}
							<div class="rr-actions">
								{#each stepActions as a (a.kind)}
									<button type="button" class="rr-btn" disabled={run.busy} onclick={() => void run.act(a.kind)}>{a.label}</button>
								{/each}
							</div>
						{/if}
					{:else}
						<div class="t-eyebrow">{view?.recipeName ?? 'Recipe'}</div>
						<p class="rr-note">{caption}</p>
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
	@media (min-width: 821px) {
		.mb {
			flex: 1 1 0;
			grid-template-rows: minmax(0, 1fr);
		}
	}
	.rr-steps {
		list-style: none;
		margin: 0;
		padding: 8px 0;
		overflow: auto;
		font-family: var(--font-sans);
	}
	.rr-step {
		display: flex;
		align-items: center;
		gap: 10px;
		padding: 8px 12px;
		border-radius: var(--radius-sm);
		color: var(--fg-2);
	}
	.rr-step.is-current {
		background: rgba(var(--tint-rgb), 0.08);
		color: var(--fg-1);
	}
	.rr-step[data-status='done'],
	.rr-step[data-status='skipped'] {
		color: var(--fg-3);
	}
	.rr-glyph {
		width: 1.5em;
		text-align: center;
	}
	.rr-step-main {
		display: flex;
		flex-direction: column;
		flex: 1;
		min-width: 0;
	}
	.rr-step-num,
	.rr-step-status {
		font-size: 12px;
		color: var(--fg-3);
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
	.rr-card-label {
		font-size: 18px;
		color: var(--fg-1);
	}
	.rr-card-num {
		font-family: var(--font-mono);
		font-size: 22px;
		color: var(--fg-1);
	}
	.rr-clock {
		font-family: var(--font-mono);
		font-size: 28px;
		color: var(--fg-1);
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
