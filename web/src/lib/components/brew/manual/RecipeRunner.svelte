<script lang="ts">
	/**
	 * `RecipeRunner` — Brew's Manual page on the recipe runner (recipes-unified
	 * §3.2, R10): the core's `RecipeRunView` in the dashboard's frame, and in
	 * a page that started without recipes, the recipe and its steps to read.
	 *
	 * - Left column: the run clock, then the steps (glyph, label, the core's
	 *   key numbers, status), the current one highlighted.
	 * - On a phone the steps come last, under the step card: a long list would
	 *   push the card's words off the screen.
	 * - Tiles: Weight / Flow against the step's target, then the current step:
	 *   its prep and body lines, its clock (the time left on a countdown) and
	 *   progress, and the actions the core allows on it. Its label and numbers
	 *   are its highlighted row, so the card doesn't repeat them.
	 * - The big clock is the run's elapsed time; the card's is the step's.
	 * - The step card flashes when a step is about to end, when its
	 *   time or target is reached and when the next one starts, whatever the
	 *   sound setting.
	 * - While its shot runs Brew shows the espresso page instead (#856, X56);
	 *   after it, `chart` is that shot's curve, under the step card.
	 * - Before the run moves (no run, or armed): one card, the recipe and its
	 *   steps, nothing else (Android's ready card, #1060): no clock at 0:00, no
	 *   second card saying the same.
	 * - A recipe that weighs on the dose scale (#877): the ready card shows that
	 *   scale's live weight and a Tare button (Crema never tares it by itself),
	 *   the tile its weight and flow, and the step card the core's note when it
	 *   drops or comes back.
	 * - A Steam step (#856): the milk to pour, the time set for it, then the
	 *   steam itself; the minute after it, the wand and Top up 5 s wait under
	 *   the next step or on the Done card. The weight tile is the jug's milk.
	 * - A finished run's Done card in place of the runner: its recipe, total
	 *   time, step lines, the History row's rating and Notes in History, with
	 *   a close button. The next cup the core arms under it isn't shown; the
	 *   foot's Start starts it.
	 *
	 * The foot (Start / Pause / End) stays in `BrewDashboard`.
	 */
	import type { Snippet } from 'svelte';
	import XIcon from 'phosphor-svelte/lib/XIcon';
	import PencilSimpleIcon from 'phosphor-svelte/lib/PencilSimpleIcon';
	import CheckIcon from 'phosphor-svelte/lib/CheckIcon';
	import HouseIcon from 'phosphor-svelte/lib/HouseIcon';
	import WarningIcon from 'phosphor-svelte/lib/WarningIcon';
	import { ClockCounts, DeviceRole, RunActionKind, RunPhase, RunScaleNoteKind, StepKindName, WaterFollowKind, type RecipeRunView, type SteamRunView, type StepView } from '#lib/core/crema-core.js';
	import type { DocRecipe } from '#lib/brew/recipes.svelte.js';
	import { previewSteps, recipeWeighsOn, type FootPress, type RecipeRun } from '#lib/brew/recipe-run.svelte.js';
	import { waterCountdownText } from '#lib/wasm/de1_wasm.js';
	import { armedOver, canUndoHubRecipe, undoHubRecipe } from '#lib/brew/hub-recipe.svelte.js';
	import { runWeighsOn } from '#lib/brew/recipe-scale.js';
	import { methodLabel } from '#lib/brew/methods.js';
	import type { ShotRow } from '#lib/history/model.js';
	import StarRating from '#lib/components/common/StarRating.svelte';
	import { recipeFlowRunning } from '#lib/brew/pick-gate.js';
	import { convertWeight, getSettingsStore } from '#lib/settings/index.js';
	import ExtractionTimer from '../ExtractionTimer.svelte';
	import ChannelReadout from '../ChannelReadout.svelte';
	import BrewDose from './BrewDose.svelte';
	import ManualSteps from './ManualSteps.svelte';
	import { currentRow, stepRows } from './step-rows.js';
	import SteamAfter from '#lib/components/steam/SteamAfter.svelte';
	import SteamRunCard from '#lib/components/steam/SteamRunCard.svelte';
	import SteamStepCard from '#lib/components/steam/SteamStepCard.svelte';
	import type { VesselReadout } from '#lib/scale/vessel.js';
	import { stepCard, stepMilkG } from '#lib/steam/copy.js';
	import { jugName } from '#lib/steam/jug.js';
	import { getSteamMilkStore } from '#lib/steam/store.svelte.js';

	let {
		run,
		recipe = null,
		doneRow = null,
		onRate,
		onNotes,
		connected,
		weightG,
		flowGs,
		onTare,
		tareFlash = false,
		dose = null,
		steam = null,
		onBrewDose,
		phone = false,
		chart
	}: {
		run: RecipeRun;
		/** Brew's selected recipe: the ready card's, before a run of it is armed. */
		recipe?: DocRecipe | null;
		/** The History row the finished run wrote, once it is read. */
		doneRow?: ShotRow | null;
		onRate?: (id: string, rating: number) => void;
		/** Open the row in History, for its notes. */
		onNotes?: (id: string) => void;
		/** The brew scale: whether it is connected, and what it reads. */
		connected: boolean;
		weightG: number | null;
		flowGs: number | null;
		onTare?: () => void;
		tareFlash?: boolean;
		/** The dose scale, for a recipe that weighs on it. */
		dose?: { connected: boolean; weightG: number | null; flowGs: number | null; onTare: () => void } | null;
		/** Set this cup's dose for the recipe's hand brew (#1215); null goes back. */
		onBrewDose?: (recipeId: string, g: number | null, keepWater?: boolean) => void;
		/** Brew's side of a Steam step. */
		steam?: {
			/** The steam running now, and for how long. */
			run: SteamRunView | null;
			elapsedSec: number;
			/** Nothing flows: the DE1 could steam again (Brew's steam card shows then). */
			rest: boolean;
			/** The steam heater while it is still warming, °C. */
			heater: { c: number; targetC: number } | null;
			/** This DE1 starts steam only at its group head. */
			groupHead: boolean;
			/** The milk is on the dose scale, so the tile is that scale's. */
			onDose: boolean;
			/** The jug on that scale, as Brew's weight tile reads it. */
			vessel: VesselReadout | null;
			onStart: () => void;
			onStop: () => void;
		} | null;
		/** One column: the step's card comes before the list, as on Android's phone. */
		phone?: boolean;
		/** The curve of the shot this run has made. */
		chart?: Snippet;
	} = $props();

	const prefs = $derived(getSettingsStore().current);
	const view = $derived(run.view);
	const current = $derived(run.current);
	/** The current step, when it is a Steam step. */
	const steamDetail = $derived(run.live && current?.detail?.type === 'steam' ? current.detail.content : null);
	/** The run weighs on the dose scale: the tile is that scale's. */
	const runOnDose = $derived(runWeighsOn(view) === DeviceRole.DoseScale);
	const doseG = $derived(dose?.connected && dose.weightG != null ? Math.max(0, dose.weightG) : null);
	const doseM = $derived(convertWeight(doseG, prefs.weightUnit));
	/** The scale the tile shows: on a Steam step the one the milk is on. */
	const tileOnDose = $derived(steamDetail && steam ? steam.onDose : runOnDose);
	const weightM = $derived(tileOnDose ? doseM : convertWeight(connected ? weightG : null, prefs.weightUnit));
	const steamMilk = getSteamMilkStore();
	/** The Steam step in this cup: what was set for it, and its time. */
	const steamStep = $derived(steamDetail && steamMilk.view?.step?.stepId === current?.id ? (steamMilk.view?.step ?? null) : null);
	/** The milk it asks for in this cup, grams. */
	const askedG = $derived(steamDetail && steamStep ? stepMilkG(steamStep, steamDetail) : steamDetail?.milkG);
	const targetM = $derived(convertWeight(current?.target?.g ?? askedG ?? null, prefs.weightUnit));
	const steamCard = $derived.by(() => {
		if (!steamDetail || !steamStep) return null;
		const step = steamStep;
		return stepCard(step, steamDetail, {
			jug: jugName(step.containerId ?? steamDetail.vesselId),
			scale: connected || dose?.connected === true,
			fromMilk: prefs.steamFromMilk,
			heater: steam?.heater ?? null,
			flowMlS: steamMilk.view?.flowMlS,
			weight: prefs.weightUnit,
			temp: prefs.tempUnit
		});
	});
	/** The weight tile on a Steam step: the milk in the jug, against the step's. */
	const jugTile = $derived(steamDetail ? (steam?.vessel ?? null) : null);
	const liveFlow = $derived(tileOnDose ? (dose?.connected ? dose.flowGs : null) : connected ? flowGs : null);
	const flowVal = $derived(liveFlow != null && Number.isFinite(liveFlow) ? liveFlow.toFixed(1) : '—');

	/** The run that just finished, in place of the runner. */
	const finished = $derived(run.finished);
	/** An armed run of Brew's recipe (or of whatever is armed, with no recipe selected). */
	const armedHere = $derived(view?.runId != null && view.phase === RunPhase.Armed && (recipe == null || view.recipeId === recipe.id));
	/** The ready card's steps: the armed run's, else the recipe's own as the core draws them. */
	/**
	 * Whether a pour on the cup scale starts this cup: its first step is a
	 * pour (Bloom, Pour). A Shot or another first step says nothing of
	 * pouring (Android's ready card has no such line).
	 */
	const startsOnPour = $derived.by(() => {
		const k = view?.steps?.[0]?.kind;
		return k === StepKindName.Bloom || k === StepKindName.Pour;
	});
	/** The ready card's recipe weighs on the dose scale: only Start starts it, armed or not. */
	const readyOnDose = $derived((recipe ? recipeWeighsOn(recipe.id) : runWeighsOn(view)) === DeviceRole.DoseScale);
	const ready = $derived(armedHere ? view : recipe ? run.ready(recipe.id) : null);
	const readySteps = $derived<StepView[]>(ready?.steps ?? (recipe ? previewSteps(recipe.id) : []));
	const readyName = $derived(recipe?.name ?? view?.recipeName ?? 'Recipe');
	// A recipe of mixed steps has no method: no label, never "Steps".
	const readyMethod = $derived(recipe?.method ? methodLabel(recipe.method) : null);

	const caption = $derived.by(() => {
		switch (view?.phase) {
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
	/** The core's word on the run's scale: lost, back, or back with another zero (#877). */
	const scaleNote = $derived(view?.scaleNote ?? null);
	/** While that scale's weight says nothing, neither does the step's target: only a time left is shown. */
	const blind = $derived(scaleNote != null && scaleNote.kind !== RunScaleNoteKind.Back);
	const stepCountsDown = $derived(view?.stepClock?.counts === ClockCounts.Down);

	/**
	 * What the step's buttons showed at pointer-down: a pointer click acts on
	 * that alone, as the main button (#1057). A keyboard click acts on what
	 * the focused button shows.
	 */
	let pressed: FootPress | null = null;
	function stepClick(e: MouseEvent, kind: RunActionKind): void {
		const press = e.detail ? pressed : null;
		pressed = null;
		void run.act(kind, undefined, press);
	}

	const rows = $derived(stepRows(view));
	const currentIndex = $derived(currentRow(view));

	/** The hot water after the shot (#864): its countdown, or why it waits. */
	const water = $derived(run.live ? (view?.waterFollow ?? null) : null);
	const waterCounts = $derived(water?.kind === WaterFollowKind.Countdown);

	/** The current step's actions, as the core allows them. */
	const stepActions = $derived.by(() => {
		const a = current?.actions;
		// A steam on its step has its own buttons.
		if (!a || !run.live || (steamDetail && steam?.run)) return [];
		// While the machine pours, steams or pulls, the core takes no Pause or
		// Skip: they wait for the flow (#1057).
		const flowing = recipeFlowRunning();
		// In the countdown the choice is Skip, or the big Stop.
		if (waterCounts) return a.skip ? [{ kind: RunActionKind.Skip, label: 'Skip', waits: flowing }] : [];
		return [
			run.phase === RunPhase.Running && !steamDetail && { kind: RunActionKind.Pause, label: 'Pause', waits: flowing },
			run.phase === RunPhase.Paused && { kind: RunActionKind.Resume, label: 'Resume' },
			a.back && { kind: RunActionKind.Back, label: 'Back' },
			a.redo && { kind: RunActionKind.Redo, label: 'Redo' },
			a.skip && { kind: RunActionKind.Skip, label: 'Skip', waits: flowing },
			a.markDone && { kind: RunActionKind.MarkDone, label: 'Mark done' },
			a.next && { kind: RunActionKind.Next, label: 'Next' }
		].filter((x): x is { kind: RunActionKind; label: string; waits?: boolean } => !!x);
	});
</script>

<!-- This cup's dose for the hand brew, while it can change (designs/brew-dose). -->
{#snippet brewDose(v: RecipeRunView | null | undefined)}
	{#if v?.brewDose?.open}
		{@const id = v.recipeId}
		<BrewDose dose={v.brewDose} onSet={(g, keepWater) => onBrewDose?.(id, g, keepWater)} />
	{/if}
{/snippet}
{#snippet doseLocked()}
	{#if view?.brewDose?.lockedLine}<p class="rr-note rr-dose-locked" data-testid="brew-dose-locked">{view.brewDose.lockedLine}</p>{/if}
{/snippet}
{#snippet steaming()}
	{#if steam?.run}
		<SteamRunCard bare run={steam.run} elapsedSec={steam.elapsedSec} unit={prefs.weightUnit} onSooner={steamMilk.stopSooner} onStop={steam.onStop} />
	{/if}
{/snippet}
<!-- A steam off its step (a top up, the group head), and the minute after one. -->
{#snippet steamAfter()}
	{#if steam?.run && !steamDetail}
		<div class="rr-after">{@render steaming()}</div>
	{:else if steam?.rest && steamMilk.view?.topUp}
		<div class="rr-after"><SteamAfter topUp={steamMilk.view.topUp} lastStop={steamMilk.lastStop} onTopUp={steamMilk.topUp} onStart={steam.onStart} /></div>
	{/if}
{/snippet}

{#if !run.live}
	<!-- The dashboard's frame (its padding), one column. -->
	<div class="crema-dash-main rr-idle" data-testid="recipe-runner">
		{#if finished}
			{@const f = finished}
			{@const totalMs = f.card.durationMs || doneRow?.record.duration || 0}
			<!-- What the cup was (§3.12), in place of the runner until the next run moves or it is closed. -->
			<section class="rr-sheet" aria-live="polite" data-testid="recipe-run-done">
				<div class="rr-sheet-head">
					<div class="t-eyebrow rr-accent">Done</div>
					<button type="button" class="rr-close" aria-label="Close" onclick={() => run.closeFinished()}>
						<XIcon aria-hidden="true" />
					</button>
				</div>
				<h2 class="rr-title">{f.recipeName ?? 'Recipe'}</h2>
				{#if totalMs > 0}<div class="rr-total" data-testid="recipe-done-total">{mss(Math.round(totalMs / 1000))}</div>{/if}
				<ul class="rr-done">
					{#each f.card.lines as line, i (i)}<li>{line}</li>{/each}
				</ul>
				{@render steamAfter()}
				{#if f.card.resetLine}<p class="rr-note">{f.card.resetLine}</p>{/if}
				{#if f.card.grindLine}<p class="rr-note">{f.card.grindLine}</p>{/if}
				{#if doneRow}
					{@const row = doneRow}
					<div class="rr-rating">
						<StarRating rating={row.metadata.rating} interactive size={24} onRate={(n) => onRate?.(row.id, n)} />
					</div>
					<button type="button" class="rr-link" onclick={() => onNotes?.(row.id)}>
						<PencilSimpleIcon aria-hidden="true" /> Notes in History
					</button>
				{/if}
			</section>
		{:else}
			<!-- Before the run moves: the recipe and its steps, in one card. -->
			<section class="rr-sheet" data-testid="recipe-run-ready">
				{#if readyMethod}<div class="t-eyebrow rr-accent">{readyMethod}</div>{/if}
				<h2 class="rr-title">{readyName}</h2>
				{#if readyOnDose && run.enabled}
					<p class="rr-note">Tap Start when you pour</p>
					<div class="rr-scale" data-testid="recipe-ready-dose">
						<span class="rr-dot" class:is-on={dose?.connected} aria-hidden="true"></span>
						{#if dose?.connected}
							<span>Dose scale</span>
							<span class="rr-scale-g">{doseM.value} {doseM.unit}</span>
							<button type="button" class="rr-btn rr-scale-tare" onclick={dose.onTare}>Tare</button>
						{:else}
							<span class="rr-scale-off">The dose scale isn’t connected. Connect it, or start now and tap Next yourself.</span>
						{/if}
					</div>
				{:else if armedHere && startsOnPour && !armedOver(view)}<p class="rr-note">{view?.startNote ?? 'Pour to start, or tap Start'}</p>{/if}
				{#if armedHere && armedOver(view)}
					<!-- A hub armed it (#865): where it came from, and the way back. -->
					<p class="rr-note rr-armed" role="status" data-testid="recipe-armed-over">
						<HouseIcon aria-hidden="true" />
						<span>{armedOver(view)}</span>
						{#if canUndoHubRecipe(view)}
							<button type="button" class="rr-link" onclick={undoHubRecipe}>Undo</button>
						{/if}
					</p>
				{/if}
				{@render brewDose(ready)}
				{#if readySteps.length > 0}
					<ol class="rr-ready-steps">
						{#each readySteps as s (s.id)}
							<li>
								<b>{s.label}</b>
								{#if s.primary}<span class="rr-ready-spec">{s.primary}</span>{/if}
								<!-- A shot's profile, a temperature: what Start will use. -->
								{#if s.secondary}<span class="rr-ready-spec">{s.secondary}</span>{/if}
							</li>
						{/each}
					</ol>
				{/if}
				{#if ready?.waterFollow?.body}<p class="rr-note" data-testid="recipe-water-ready">{ready.waterFollow.body}</p>{/if}
			</section>
		{/if}
		{#if run.stopped}
			<p class="rr-stopped" role="alert">The recipe is waiting to be saved. Reload to finish it.</p>
		{/if}
	</div>
{:else}
<div class="crema-dash-main mb rr" data-testid="recipe-runner">
	<div class="crema-dash-timercol">
		<ExtractionTimer seconds={run.elapsedMs / 1000} step={caption} />
		{#if !phone}
			<ManualSteps items={rows} current={currentIndex} />
			{@render doseLocked()}
		{/if}
	</div>
	<div class="crema-dash-chartcol">
		<div class="crema-readouts mb-tiles">
			<ChannelReadout
				icon="scales"
				label={tileOnDose ? 'DOSE SCALE' : 'WEIGHT'}
				value={jugTile?.number ?? weightM.value}
				unit={weightM.unit}
				color="var(--tel-weight)"
				dimmed={jugTile?.muted ?? false}
				note={jugTile?.muted ? jugTile.line : null}
				target={(current?.target || askedG != null) && run.live ? targetM.value : undefined}
				secondaryLabel="FLOW"
				secondaryValue={flowVal}
				secondaryUnit="g/s"
				secondaryColor="var(--tel-weight-2)"
				onclick={connected && !run.live ? onTare : undefined}
				flash={tareFlash}
			/>
			<div class="mb-step">
				<div
					class={['rr-card', { 'is-cue-step': run.flash === 'step' || run.flash === 'boundary', 'is-cue-approach': run.flash === 'approach' }]}
					data-cue={run.flash ?? undefined}
					aria-live="polite"
				>
					{#if current}
						<!-- The step's label and numbers are its highlighted row; the card adds its clock, progress and actions. -->
						{#if current.prep}<p class="rr-note">{current.prep}</p>{/if}
						{#if current.body}<p class="rr-body">{current.body}</p>{/if}
						<!-- The time left on a timed step, else the step's target: never a second
						     elapsed clock, the big clock is the run's (Android's stepFigure). -->
						{#if scaleNote}
							<p class="rr-scale-note" data-kind={scaleNote.kind} data-testid="recipe-scale-note">
								{#if scaleNote.kind === RunScaleNoteKind.Back}<CheckIcon aria-hidden="true" />{:else}<WarningIcon aria-hidden="true" />{/if}
								<span><b>{scaleNote.title}</b>{#if scaleNote.body}{' '}{scaleNote.body}{/if}</span>
							</p>
						{/if}
						{#if water?.kind === WaterFollowKind.Waiting}
							<p class="rr-scale-note" data-testid="recipe-water-waits">
								<WarningIcon aria-hidden="true" />
								<span><b>{water.title}</b>{' '}{water.body}</span>
							</p>
						{/if}
						{#if water && waterCounts}
							<div class="rr-clock" data-testid="recipe-water-countdown">{waterCountdownText(water.endsAtMs, run.now)}</div>
							{#if water.body}<p class="rr-body">{water.body}</p>{/if}
						{:else if steamDetail && steam?.run}
							{@render steaming()}
						{:else if steamCard && steam}
							<SteamStepCard card={steamCard} poured={(steamMilk.view?.milkG ?? 0) / (askedG || 1)} groupHead={steam.groupHead} onCalibrate={steamMilk.openSheet} />
						{:else if stepCountsDown && run.stepClockMs != null}
							<div class="rr-clock">{countdown(run.stepClockMs)} <span class="rr-clock-unit">left</span></div>
						{:else if current.primary && !blind}
							<div class="rr-clock">{current.primary}</div>
						{/if}
						{#if current.progress != null && !waterCounts && (!blind || stepCountsDown)}
							<div class="rr-progress" role="progressbar" aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(current.progress * 100)}>
								<span style="width:{Math.min(100, Math.max(0, current.progress * 100))}%"></span>
							</div>
						{/if}
						{#if stepActions.length > 0}
							<div class="rr-actions">
								{#each stepActions as a (a.kind)}
									<button type="button" class="rr-btn" disabled={run.busy || a.waits} onpointerdown={() => (pressed = run.press)} onclick={(e) => stepClick(e, a.kind)}>{a.label}</button>
								{/each}
							</div>
						{/if}
						{@render steamAfter()}
						{@render brewDose(view)}
					{/if}
				</div>
			</div>
		</div>
		{@render chart?.()}
		{#if run.stopped}
			<p class="rr-stopped" role="alert">The recipe is waiting to be saved. Reload to finish it.</p>
		{/if}
		{#if phone}
			<ManualSteps items={rows} current={currentIndex} follow={false} />
			{@render doseLocked()}
		{/if}
	</div>
</div>
{/if}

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
	/* Visual cues: always on, whatever the sound and vibration settings. */
	.rr-card.is-cue-step {
		animation: rr-cue-flash 900ms var(--ease) 1;
	}
	.rr-card.is-cue-approach {
		animation: rr-cue-approach 900ms var(--ease) 1;
	}
	@keyframes rr-cue-flash {
		20% {
			background: color-mix(in srgb, var(--copper-500) 22%, var(--bg-surface));
			box-shadow: 0 0 0 4px color-mix(in srgb, var(--copper-500) 45%, transparent);
		}
	}
	@keyframes rr-cue-approach {
		30% {
			box-shadow: 0 0 0 3px color-mix(in srgb, var(--tel-weight) 55%, transparent);
		}
	}
	/* The same colours, held still until the cue ends. */
	@media (prefers-reduced-motion: reduce) {
		.rr-card.is-cue-step,
		.rr-card.is-cue-approach {
			animation: none;
		}
		.rr-card.is-cue-step {
			background: color-mix(in srgb, var(--copper-500) 22%, var(--bg-surface));
			box-shadow: 0 0 0 4px color-mix(in srgb, var(--copper-500) 45%, transparent);
		}
		.rr-card.is-cue-approach {
			box-shadow: 0 0 0 3px color-mix(in srgb, var(--tel-weight) 55%, transparent);
		}
	}
	.rr-after {
		margin: 8px 0;
		padding-top: 10px;
		border-top: 1px solid rgba(var(--tint-rgb), 0.1);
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
	/* Before the run and after it: one card in the runner's place (Android's ready and Done cards). */
	.rr-idle {
		display: flex;
		flex-direction: column;
		align-items: stretch;
		gap: 8px;
	}
	.rr-idle > * {
		max-width: 640px;
	}
	.rr-sheet {
		display: flex;
		flex-direction: column;
		gap: 6px;
		padding: 16px 18px;
		border-radius: 16px;
		background: var(--bg-surface);
		box-shadow: inset 0 1px 0 rgba(var(--tint-rgb), 0.04);
		font-family: var(--font-sans);
	}
	.rr-sheet-head {
		display: flex;
		align-items: center;
		justify-content: space-between;
	}
	.rr-accent {
		color: var(--fg-accent);
	}
	.rr-title {
		margin: 0;
		font-family: var(--font-serif);
		font-size: 26px;
		font-weight: 400;
		color: var(--fg-1);
	}
	.rr-total {
		font-family: var(--font-mono);
		font-size: 40px;
		font-weight: 500;
		font-variant-numeric: tabular-nums;
		color: var(--fg-1);
	}
	.rr-close,
	.rr-link {
		display: inline-flex;
		align-items: center;
		gap: 8px;
		border: 0;
		background: transparent;
		font: inherit;
		cursor: pointer;
	}
	.rr-close {
		padding: 4px;
		color: var(--fg-muted);
		font-size: 18px;
	}
	.rr-link {
		align-self: flex-start;
		padding: 6px 0;
		font-size: 14px;
		color: var(--fg-accent);
	}
	.rr-rating {
		margin-top: 4px;
	}
	.rr-ready-steps {
		list-style: none;
		margin: 6px 0 0;
		padding: 0;
		display: flex;
		flex-direction: column;
		gap: 10px;
	}
	.rr-ready-steps li {
		display: flex;
		flex-direction: column;
		gap: 2px;
		font-size: 14px;
		color: var(--fg-1);
	}
	.rr-ready-spec {
		font-size: 13px;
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
	.rr-dose-locked {
		padding: 10px 16px;
	}
	.rr-scale {
		display: flex;
		align-items: center;
		gap: 10px;
		min-height: 32px;
		font-size: 14px;
		color: var(--fg-1);
	}
	.rr-dot {
		flex: none;
		width: 8px;
		height: 8px;
		border-radius: 50%;
		background: var(--warning);
	}
	.rr-dot.is-on {
		background: var(--success);
	}
	.rr-scale-g {
		font-family: var(--font-mono);
		font-size: 16px;
		font-variant-numeric: tabular-nums;
		color: var(--tel-weight);
	}
	.rr-scale-tare {
		margin-left: auto;
	}
	.rr-scale-off {
		color: var(--warning);
	}
	.rr-scale-note {
		margin: 0;
		display: flex;
		gap: 8px;
		font-size: 14px;
		color: var(--fg-1);
	}
	.rr-scale-note :global(svg) {
		flex: none;
		margin-top: 2px;
		font-size: 18px;
		color: var(--warning);
	}
	.rr-scale-note[data-kind='back'] :global(svg) {
		color: var(--success);
	}
	.rr-armed {
		display: flex;
		align-items: center;
		gap: 8px;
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
		list-style: none;
		margin: 0;
		padding: 0;
		display: flex;
		flex-direction: column;
		gap: 4px;
		font-size: 14px;
		color: var(--fg-1);
	}
	.rr-stopped {
		margin: 8px 0 0;
		font-family: var(--font-sans);
		font-size: 13px;
		color: var(--danger);
	}
</style>
