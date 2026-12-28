<script lang="ts">
	/**
	 * `RecipeRunner` — a recipe on Brew (planning/specs/recipe-brew-page.md):
	 * the page stays the same from the pick to the finished cup, and only the
	 * card on top and the current step change.
	 *
	 * - Before Start: with a shot or another machine step, `ready` is the
	 *   profile page's own ready card for this recipe; under it what the cup
	 *   needs (the dose scale, the hand brew's dose, who armed it, the water
	 *   after the shot), then the steps. A recipe of hand steps only has its
	 *   name and its steps.
	 * - While it runs the lead card (`LeadCard`, `lead-card.ts`) says what to do
	 *   now, how far along it is and what makes it move on. Under it the small
	 *   actions the core allows, the steps, this drink's shot, and the machine.
	 * - Water or steam running off the recipe (a chip, the group head) leads
	 *   the page too, whatever its state.
	 * - Done: the total time and what was made, the steps with what was
	 *   recorded, the wand and Top up 5 s, the rating and the notes.
	 *
	 * While its shot runs Brew shows the espresso page instead (#856, X56). The
	 * big button stays in `BrewDashboard`, and so does the press guard the small
	 * actions share with it. Nothing here tares, except the dose scale's button.
	 *
	 * A recipe with one shot has its dose for this cup on the ready card, and its
	 * yield and milk behind their steps' rows, until the shot starts (#1494).
	 */
	import { untrack, type Snippet } from 'svelte';
	import ArrowCounterClockwiseIcon from 'phosphor-svelte/lib/ArrowCounterClockwiseIcon';
	import CheckIcon from 'phosphor-svelte/lib/CheckIcon';
	import HouseIcon from 'phosphor-svelte/lib/HouseIcon';
	import PencilSimpleIcon from 'phosphor-svelte/lib/PencilSimpleIcon';
	import WarningIcon from 'phosphor-svelte/lib/WarningIcon';
	import XIcon from 'phosphor-svelte/lib/XIcon';
	import { CupField, DeviceRole, RunActionKind, RunPhase, RunScaleNoteKind, StepGroup, StepKindName, WaterFollowKind, type CupLine, type RecipeRunView, type SteamRunView, type SteamStepView, type StepView, type WaterPourView } from '#lib/core/crema-core.js';
	import { waterCountdownText } from '#lib/wasm/de1_wasm.js';
	import type { DocRecipe } from '#lib/brew/recipes.svelte.js';
	import { armedOver, canUndoHubRecipe, undoHubRecipe } from '#lib/brew/hub-recipe.svelte.js';
	import { leadCard, mss, stepTitle, type LeadCardView } from '#lib/brew/lead-card.js';
	import type { CremaCore } from '#lib/core/index.js';
	import { methodLabel } from '#lib/brew/methods.js';
	import { recipeFlowRunning } from '#lib/brew/pick-gate.js';
	import { PressGuard, type Control } from '#lib/brew/press-guard.js';
	import { runWeighsOn } from '#lib/brew/recipe-scale.js';
	import { pressId, previewSteps, recipeWeighsOn, type RecipeRun, type RunFoot } from '#lib/brew/recipe-run.svelte.js';
	import type { ShotRow } from '#lib/history/model.js';
	import type { VesselReadout } from '#lib/scale/vessel.js';
	import { convertWeight, getSettingsStore } from '#lib/settings/index.js';
	import type { TelemetrySample } from '#lib/state/index.js';
	import { milkText, secondsText } from '#lib/steam/copy.js';
	import { jugName } from '#lib/steam/jug.js';
	import { probeDone } from '#lib/steam/probe.js';
	import { getMilkProbeStore } from '#lib/steam/probe.svelte.js';
	import { getSteamMilkStore } from '#lib/steam/store.svelte.js';
	import StarRating from '#lib/components/common/StarRating.svelte';
	import StaticShotChart from '#lib/components/history/StaticShotChart.svelte';
	import SteamAfter from '#lib/components/steam/SteamAfter.svelte';
	import ChannelReadout from '../ChannelReadout.svelte';
	import PhoneMachineStats from '../PhoneMachineStats.svelte';
	import BrewDose, { brewDoseEdit, shotDoseEdit } from './BrewDose.svelte';
	import LeadCard from './LeadCard.svelte';
	import ManualSteps from './ManualSteps.svelte';
	import { currentRow, doneRows, madeText, stepRows, type StepRow } from './step-rows.js';

	type Reading = { value: string; unit: string };
	type ShotSet = Parameters<CremaCore['setRecipeShot']>[0];

	let {
		run,
		guard = new PressGuard(),
		recipe = null,
		doneRow = null,
		onRate,
		onNotes,
		connected,
		weightG,
		flowGs,
		dose = null,
		steam = null,
		water = null,
		shotS = null,
		shot = null,
		machine = null,
		waterSetting = null,
		onBrewDose,
		onShot,
		onEditor,
		edits = null,
		backTo,
		onSaveDone,
		doseChip,
		phone = false,
		ready,
		last,
		channels,
		chart
	}: {
		run: RecipeRun;
		/** Brew's press guard: the small actions share it with the big button. */
		guard?: PressGuard;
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
		/** The dose scale, for a recipe that weighs on it. */
		dose?: { connected: boolean; weightG: number | null; flowGs: number | null; onTare: () => void } | null;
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
		} | null;
		/** The hot water running now, for how long, and at what temperature; and whether this DE1 starts it at once right after a shot. */
		water?: { pour: WaterPourView | null; elapsedSec: number; tempC: number | null; startsAfterShot?: boolean } | null;
		/** Seconds of a shot running with no Shot step to show it. */
		shotS?: number | null;
		/** The shot this run has made: its curve, and "36.2 g · 28 s · 9.1 bar". */
		shot?: { series: readonly TelemetrySample[]; line: string } | null;
		/** The DE1's own readings. */
		machine?: { group: Reading & { ok: boolean }; steam: Reading & { ok: boolean }; tank: { value: string; ok: boolean }; flow: string } | null;
		/** "Off", with the way to change it: the hot water after the shot isn't automatic. */
		waterSetting?: { onChange: () => void } | null;
		/** Set this cup's dose for the recipe's hand brew (#1215); null goes back. */
		onBrewDose?: (recipeId: string, g: number | null, keepWater?: boolean) => void;
		/** Change the recipe's one shot for this cup (#1494); a null value goes back. */
		onShot?: (set: ShotSet) => void;
		/** An editor of this cup's values is in use. */
		onEditor?: () => void;
		/** The steps whose row opens this cup's yield or milk now, and what opens it. */
		edits?: { shot: string | null; milk: string | null; steam: SteamStepView | null; open: (what: 'yield' | 'milk') => void } | null;
		/** "Back to 18 g → 36 g for next cup", on the Done card of a recipe with one shot; null once nothing is left to save, undefined for the others. */
		backTo?: CupLine | null;
		onSaveDone?: (line: CupLine) => void;
		/** The "This cup" chip, on the dose row. */
		doseChip?: Snippet;
		/** One column. */
		phone?: boolean;
		/** What it starts with, as the profile page's ready card: a recipe with a machine step. It draws the dose stepper it is given in place of the shot's numbers. */
		ready?: Snippet<[Snippet | undefined]>;
		/** Before Start, the shot before this one: under the steps, on a wide page where there's room. */
		last?: Snippet;
		/** Wide, before Start: the profile page's four readouts, for a recipe with a shot. */
		channels?: Snippet;
		/** Wide: the planned curve, then this drink's. */
		chart?: Snippet;
	} = $props();

	const prefs = $derived(getSettingsStore().current);
	const view = $derived(run.view);
	const current = $derived(run.live ? run.current : undefined);
	const steamMilk = getSteamMilkStore();
	const probe = getMilkProbeStore();

	// ── What the cup and the machine say ──
	/** The current step, when it is a Steam step. */
	const steamDetail = $derived(current?.detail?.type === 'steam' ? current.detail.content : null);
	/** The recipe weighs on the dose scale: only Start starts it, armed or not. */
	const onDose = $derived((run.armedOrLive || !recipe ? runWeighsOn(view) : recipeWeighsOn(recipe.id)) === DeviceRole.DoseScale);
	const runScale = $derived(onDose ? { connected: dose?.connected === true, g: dose?.weightG ?? null, flow: dose?.flowGs ?? null } : { connected, g: weightG, flow: flowGs });
	/** The scale the tile shows: on a Steam step the one the milk is on. */
	const tileOnDose = $derived(steamDetail && steam ? steam.onDose : onDose);
	const tileScale = $derived(tileOnDose ? { connected: dose?.connected === true, g: dose?.weightG ?? null, flow: dose?.flowGs ?? null } : { connected, g: weightG, flow: flowGs });
	/** The jug on it: the milk alone. */
	const jug = $derived(steamDetail ? (steam?.vessel ?? null) : null);
	/** With the jug off for the steam, the scale's minus says nothing. */
	const jugOff = $derived(steamDetail !== null && parseFloat(jug?.number ?? String(tileScale.g ?? 0)) < 0);
	const tileM = $derived(convertWeight(tileScale.connected && !jugOff ? tileScale.g : null, prefs.weightUnit));
	const tileValue = $derived(jugOff ? '—' : (jug?.number ?? tileM.value));
	/** The milk weighed for this step, while the jug is off for the steam: the wide tile keeps it. */
	const weighedMilk = $derived.by(() => {
		const g = jugOff ? (steam?.run?.milkG ?? steamStep?.milkG) : null;
		return g == null ? null : milkText(g, prefs.weightUnit).split(' ');
	});
	const doseM = $derived(convertWeight(dose?.connected && dose.weightG != null ? Math.max(0, dose.weightG) : null, prefs.weightUnit));
	/** The core's word on the run's scale: lost, back, or back with another zero (#877). */
	const scaleNote = $derived(run.live ? (view?.scaleNote ?? null) : null);
	/** That scale's weight says nothing now. */
	const blind = $derived(scaleNote != null && scaleNote.kind !== RunScaleNoteKind.Back);
	/** The hot water after the shot (#864): its countdown, or why it waits. */
	const follow = $derived(run.live ? (view?.waterFollow ?? null) : null);
	const counting = $derived(follow?.kind === WaterFollowKind.Countdown);

	/** The Steam step in this cup: what was set for it, and its time. */
	const steamStep = $derived(steamDetail && steamMilk.view?.step?.stepId === current?.id ? (steamMilk.view?.step ?? null) : null);

	const lead = $derived.by<LeadCardView | null>(() => {
		const jugLabel = steamDetail ? jugName(steamStep?.containerId ?? steamDetail.vesselId) : null;
		const waterStep = current?.detail?.type === 'water' ? current.detail.content.tempC : null;
		return leadCard(view, {
			weight: prefs.weightUnit,
			temp: prefs.tempUnit,
			scaleG: runScale.connected && !blind ? runScale.g : null,
			flowGs: runScale.connected && !blind ? runScale.flow : null,
			scaleConnected: runScale.connected,
			stepClockMs: run.stepClockMs,
			groupHead: steam?.groupHead ?? false,
			waterAfterShot: water?.startsAfterShot ?? false,
			flowS: steam?.run ? steam.elapsedSec : (water?.elapsedSec ?? 0),
			pour: water?.pour ?? null,
			waterC: waterStep ?? water?.tempC ?? null,
			shotS,
			countdown: counting && follow ? waterCountdownText(follow.endsAtMs, run.now) : null,
			steam: steam && {
				run: steam.run,
				step: steamStep,
				milkG: steamMilk.view?.milkG ?? null,
				jug: jugLabel,
				probe: probe.view,
				probeStops: probe.stopsNext,
				facts: {
					jug: jugLabel,
					scale: connected || dose?.connected === true,
					fromMilk: prefs.steamFromMilk,
					heater: steam.heater,
					flowMlS: steamMilk.view?.flowMlS,
					weight: prefs.weightUnit,
					temp: prefs.tempUnit
				}
			}
		});
	});
	/** The drink's own clock, small: "0:41". */
	const soFar = $derived(run.live ? mss(Math.floor(run.elapsedMs / 1000)) : null);

	// ── Before Start ──
	/** An armed run of Brew's recipe (or of whatever is armed, with no recipe selected). */
	const armedHere = $derived(view?.runId != null && view.phase === RunPhase.Armed && (recipe == null || view.recipeId === recipe.id));
	const next = $derived(armedHere ? view : recipe ? run.ready(recipe.id) : null);
	const readySteps = $derived<StepView[]>(next?.steps ?? (recipe ? previewSteps(recipe.id) : []));
	/** Only hand steps: nothing of the machine to show before Start. */
	const byHand = $derived(!readySteps.some((s) => s.group === StepGroup.Machine));
	const hasShot = $derived(readySteps.some((s) => s.kind === StepKindName.Shot));
	/**
	 * Whether a pour on the cup scale starts this cup: its first step is a
	 * pour. A Shot or another first step says nothing of pouring.
	 */
	const startsOnPour = $derived(view?.steps[0]?.kind === StepKindName.Bloom || view?.steps[0]?.kind === StepKindName.Pour);
	const over = $derived(armedHere ? armedOver(view) : null);
	/** What the cup needs shows in its own card only when there is something to say. */
	const hasNotes = $derived((onDose && run.enabled) || (armedHere && startsOnPour) || !!over || next?.brewDose?.open === true || !!next?.waterFollow?.body || waterSetting !== null || run.detachable);

	/** The run that just finished, until the next one moves. */
	const finished = $derived(run.finished);
	/** What a milk probe made of the last steam (#857). */
	const wand = $derived(steam?.rest && steamMilk.view?.topUp ? { topUp: steamMilk.view.topUp, probed: probeDone(probe.done, steamMilk.lastStop?.steamingS ?? null, prefs.tempUnit) } : null);

	// ── The small actions ──
	interface Small {
		id: string;
		label: string;
		act: () => Promise<unknown>;
		hand: boolean;
		undo?: boolean;
		/** The core takes it only once nothing runs on the DE1. */
		waits?: boolean;
	}
	const step = (kind: RunActionKind, label: string, hand = true): Small => ({ id: kind, label, hand, act: () => run.act(kind) });
	const detachShot: Small = { id: RunActionKind.Detach, label: 'Don’t count that shot', hand: false, undo: true, waits: true, act: () => run.detach() };
	/** A shot, steam, hot water or a flush runs, the recipe's own or not. */
	const flowing = $derived(recipeFlowRunning() || !!steam?.run || !!water?.pour || shotS !== null);
	const blocked = (s: Small): boolean => run.busy || (s.waits === true && flowing);
	/** The current step's actions, as the core allows them; the big button's own isn't repeated. */
	const actions = $derived.by<Small[]>(() => {
		const a = current?.actions;
		if (!a) return [];
		const end = step(RunActionKind.End, 'End', false);
		const foot = run.foot;
		// While the machine works the core takes no Pause or Skip (#1057). A
		// steam only the group head stops leaves the way out of the recipe.
		if (steam?.run && foot === 'none') return [end];
		if (flowing) return [];
		// In the countdown the choice is Skip, or the big Stop.
		if (counting) return a.skip ? [step(RunActionKind.Skip, 'Skip')] : [];
		const all: [RunFoot | null, boolean, Small][] = [
			[null, run.phase === RunPhase.Running && !steamDetail, step(RunActionKind.Pause, 'Pause')],
			['resume', run.phase === RunPhase.Paused, step(RunActionKind.Resume, 'Resume')],
			['next', a.next, step(RunActionKind.Next, 'Next')],
			['markDone', a.markDone, step(RunActionKind.MarkDone, 'Mark done')],
			[null, a.back, step(RunActionKind.Back, 'Back')],
			['redo', a.redo, step(RunActionKind.Redo, 'Redo')],
			['skip', a.skip, step(RunActionKind.Skip, 'Skip')],
			[null, true, end],
			[null, run.detachable, detachShot]
		];
		return all.filter(([is, allowed]) => allowed && (is === null || is !== foot)).map(([, , s]) => s);
	});
	/** A small action's identity: the recipe, run and step it shows on. */
	const control = (s: Small): Control => ({ id: `${s.id}|${pressId({ ...run.press, foot: 'none' })}`, starts: false, hand: s.hand, ends: !s.hand });

	/** `rows` of `steps`, those that open an editor as buttons. */
	function editable(steps: readonly StepView[], rows: StepRow[], yieldLabel: string | undefined): StepRow[] {
		const e = edits;
		if (!e) return rows;
		return rows.map((row, i) => {
			const { id } = steps[i];
			if (row.done || !row.amount) return row;
			if (id === e.shot && yieldLabel) return { ...row, edit: { label: yieldLabel, open: () => e.open('yield') } };
			if (id === e.milk) return { ...row, edit: { label: `Change ${row.label.toLowerCase()}, ${row.amount}`, open: () => e.open('milk') } };
			return row;
		});
	}

	const g = untrack(() => guard);
	$effect.pre(() => g.places(actions.map((s) => s.id).join()));

	/** What the notes say that must be heard ({@link LeadCard}). */
	const said = $derived.by((): string[] => {
		if (!current) return [];
		const both = (n: { title?: string; body?: string }): string => [n.title, n.body].filter(Boolean).join(' ');
		return [
			current.prep,
			current.body !== stepTitle(current) ? current.body : null,
			current.note,
			current.refusalNote,
			scaleNote && both(scaleNote),
			follow?.kind === WaterFollowKind.Waiting ? both(follow) : null
		].filter((x): x is string => !!x);
	});
</script>

{#snippet small(list: readonly Small[])}
	{#if list.length > 0}
		<div class="rr-actions">
			{#each list as s (s.id)}
				<button
					type="button"
					class="rr-btn"
					aria-disabled={blocked(s)}
					onpointerdown={(e) => g.down(control(s), e)}
					onkeydown={(e) => g.key(e, control(s))}
					onblur={g.blur}
					onclick={(e) => {
						// Not `disabled` while it waits: that would drop the keyboard's place.
						if (g.take(e, control(s)) && !blocked(s)) void s.act();
					}}
				>
					{#if s.undo}<ArrowCounterClockwiseIcon aria-hidden="true" />{/if}{s.label}
				</button>
			{/each}
		</div>
	{/if}
{/snippet}

<!-- This cup's dose for the hand brew, while it can change (designs/brew-dose). -->
{#snippet brewDose(v: RecipeRunView | null | undefined)}
	{#if v?.brewDose?.open}
		{@const id = v.recipeId}
		{@const own = v.brewDose}
		<!-- One chip: with a shot's row on the page too, it is there. -->
		<BrewDose dose={brewDoseEdit(own)} chip={v.shot?.open ? undefined : doseChip} guard={g} onOpen={onEditor} onSet={(grams) => onBrewDose?.(id, grams)} onKeep={(keep) => onBrewDose?.(id, own.g, keep)} />
	{/if}
{/snippet}

<!-- The same for the recipe's one shot (designs/recipe-this-cup). -->
{#snippet shotDose(v: RecipeRunView | null | undefined)}
	{#if v?.shot?.open}
		{@const at = { recipeId: v.recipeId, stepId: v.shot.stepId }}
		<BrewDose
			dose={shotDoseEdit(v.shot)}
			guard={g}
			testid="shot-dose"
			chip={doseChip}
			onOpen={onEditor}
			onSet={(value) => onShot?.({ ...at, field: CupField.Dose, value })}
			onKeep={(keepYield) => onShot?.({ ...at, keepYield })}
		/>
	{/if}
{/snippet}
{#snippet readyDose()}{@render shotDose(next)}{/snippet}

{#snippet warning(title: string | undefined, body: string | undefined, testid: string, kind?: RunScaleNoteKind)}
	<p class="rr-scale-note" data-kind={kind} data-testid={testid}>
		{#if kind === RunScaleNoteKind.Back}<CheckIcon aria-hidden="true" />{:else}<WarningIcon aria-hidden="true" />{/if}
		<span>{#if title}<b>{title}</b>{/if}{#if body}{' '}{body}{/if}</span>
	</p>
{/snippet}

<!-- The step's own words, and what the core says of its scale and its water. -->
{#snippet notes()}
	{#if current}
		{#if current.prep}<p class="rr-note">{current.prep}</p>{/if}
		{#if current.body && current.body !== stepTitle(current)}<p class="rr-body">{current.body}</p>{/if}
		{#if current.note}<p class="rr-note">{current.note}</p>{/if}
		{#if current.refusalNote}<p class="rr-note">{current.refusalNote}</p>{/if}
		{#if scaleNote}{@render warning(scaleNote.title, scaleNote.body, 'recipe-scale-note', scaleNote.kind)}{/if}
		{#if follow?.kind === WaterFollowKind.Waiting}{@render warning(follow.title, follow.body, 'recipe-water-waits')}{/if}
	{/if}
{/snippet}

{#snippet leadPart()}
	{#if lead}
		<LeadCard card={lead} flash={run.flash} stepId={run.live ? `${view?.runId}|${current?.id}` : null} {said} onCalibrate={steamMilk.openSheet} notes={run.live ? notes : undefined}>
			<!-- A wide page has it among its readings. -->
			{#if soFar && phone}<p class="sm-sub rr-sofar" data-testid="recipe-so-far">This drink so far: <span>{soFar}</span></p>{/if}
			{#if run.live && steam?.rest && steamMilk.view?.topUp}
				<div class="rr-after"><SteamAfter topUp={steamMilk.view.topUp} lastStop={steamMilk.lastStop} onTopUp={steamMilk.topUp} onStart={steam.onStart} pageGuard={g} /></div>
			{/if}
			{#if run.live}{@render brewDose(view)}{@render shotDose(view)}{/if}
		</LeadCard>
	{/if}
{/snippet}

{#snippet shotCard()}
	{#if shot}
		<section class="rr-sheet rr-shot" aria-label="This shot">
			<div class="rr-shot-head"><b>This shot</b><span>{shot.line}</span></div>
			<div class="rr-shot-curve"><StaticShotChart series={shot.series} height={96} compact /></div>
		</section>
	{/if}
{/snippet}

{#snippet tiles()}
	{#if machine}
		{@const m = machine}
		<PhoneMachineStats
			group={{ value: `${m.group.value}${m.group.unit}`, ok: m.group.ok }}
			steam={{ value: `${m.steam.value}${m.steam.unit}`, ok: m.steam.ok }}
			tank={m.tank}
			scale={{ value: tileValue === '—' ? tileValue : `${tileValue}${tileM.unit}`, ok: tileScale.connected }}
			scaleLabel={tileOnDose ? 'Dose' : 'Scale'}
		/>
	{/if}
{/snippet}

{#snippet readouts()}
	{#if machine}
		{@const m = machine}
		<div class="crema-readouts">
			{#if steamDetail || steam?.run}
				<ChannelReadout icon="thermometer" label="STEAM" value={m.steam.value} unit={m.steam.unit} color="var(--tel-temp)" />
				<ChannelReadout icon="cloud" label="STEAM FLOW" value={steam?.run ? m.flow : '—'} unit="ml/s" color="var(--tel-flow)" />
			{:else}
				<ChannelReadout icon="thermometer" label="GROUP" value={m.group.value} unit={m.group.unit} color="var(--tel-temp)" />
				<ChannelReadout icon="cloud" label="STEAM" value={m.steam.value} unit={m.steam.unit} color="var(--tel-temp-2)" />
			{/if}
			<ChannelReadout
				icon="scales"
				label={weighedMilk ? 'MILK' : tileOnDose ? 'DOSE SCALE' : jug ? 'MILK' : 'WEIGHT'}
				value={weighedMilk?.[0] ?? tileValue}
				unit={weighedMilk?.[1] ?? tileM.unit}
				color="var(--tel-weight)"
				dimmed={jug?.muted ?? false}
				note={jug?.muted ? jug.line : null}
				secondaryLabel={jug || weighedMilk ? undefined : 'FLOW'}
				secondaryValue={jug || weighedMilk ? undefined : tileScale.connected && tileScale.flow != null && Number.isFinite(tileScale.flow) ? tileScale.flow.toFixed(1) : '—'}
				secondaryUnit="g/s"
				secondaryColor="var(--tel-weight-2)"
			/>
			{#if soFar}
				<ChannelReadout icon="timer" label="THIS DRINK" value={soFar} unit="" color="var(--fg-1)" />
			{:else}
				<ChannelReadout icon="drop" label="TANK" value={m.tank.value} unit="" color="var(--fg-1)" />
			{/if}
		</div>
	{/if}
{/snippet}

{#snippet stopped()}
	{#if run.stopped}
		<p class="rr-stopped" role="alert">The recipe is waiting to be saved. Reload to finish it.</p>
	{/if}
{/snippet}

{#snippet locked()}
	{#if run.live && view?.brewDose?.lockedLine}<p class="rr-note rr-dose-locked" data-testid="brew-dose-locked">{view.brewDose.lockedLine}</p>{/if}
	{#if run.live && view?.shot?.lockedLine}<p class="rr-note rr-dose-locked" data-testid="shot-dose-locked">{view.shot.lockedLine}</p>{/if}
{/snippet}

<!-- What the cup needs before Start. -->
{#snippet cupNotes()}
	{#if onDose && run.enabled}
		<p class="rr-note">Tap Start when you pour</p>
		<div class="rr-scale" data-testid="recipe-ready-dose">
			<span class={['rr-dot', { 'is-on': dose?.connected }]} aria-hidden="true"></span>
			{#if dose?.connected}
				<span>Dose scale</span>
				<span class="rr-scale-g">{doseM.value} {doseM.unit}</span>
				<button type="button" class="rr-btn rr-scale-tare" onclick={dose.onTare}>Tare</button>
			{:else}
				<span class="rr-scale-off">The dose scale isn’t connected. Connect it, or start now and tap Next yourself.</span>
			{/if}
		</div>
	{:else if armedHere && startsOnPour && !over}<p class="rr-note">{view?.startNote ?? 'Pour to start, or tap Start'}</p>{/if}
	{#if over}
		<!-- A hub armed it (#865): where it came from, and the way back. -->
		<p class="rr-note rr-armed" role="status" data-testid="recipe-armed-over">
			<HouseIcon aria-hidden="true" />
			<span>{over}</span>
			{#if canUndoHubRecipe(view)}
				<button type="button" class="rr-link" onclick={undoHubRecipe}>Undo</button>
			{/if}
		</p>
	{/if}
	{@render brewDose(next)}
	{#if next?.waterFollow?.body}<p class="rr-note" data-testid="recipe-water-ready">{next.waterFollow.body}</p>
	{:else if waterSetting}
		<p class="rr-note rr-setting" data-testid="recipe-water-setting">
			<span>Hot water after the shot: Off</span><span aria-hidden="true">·</span>
			<button type="button" class="sm-link" aria-label="Change hot water after the shot" onclick={waterSetting.onChange}>Change</button>
		</p>
	{/if}
	{#if run.detachable}
		{@render small([detachShot])}
	{/if}
{/snippet}

{#snippet readyPart()}
	{#if !byHand}
		{@render ready?.(next?.shot?.open ? readyDose : undefined)}
		{#if hasNotes}<section class="rr-sheet">{@render cupNotes()}</section>{/if}
	{:else}
		<!-- A hand brew, or steps with no machine: the recipe and what it needs. -->
		<section class="rr-sheet">
			{#if recipe?.method}<div class="t-eyebrow rr-accent">{methodLabel(recipe.method)}</div>{/if}
			<h2 class="rr-title">{recipe?.name ?? view?.recipeName ?? 'Recipe'}</h2>
			{@render cupNotes()}
		</section>
	{/if}
{/snippet}

{#snippet readyStepsPart()}
	{#if readySteps.length > 0}<ManualSteps items={editable(readySteps, stepRows({ steps: readySteps, current: undefined, waterFollow: next?.waterFollow, shot: next?.shot, steam: edits?.steam }), next?.shot?.yieldLabel)} />{/if}
{/snippet}

<!-- What the cup was (§3.12), until the next run moves or it is closed. -->
{#snippet donePart()}
	{#if finished}
		{@const totalMs = finished.card.durationMs || doneRow?.record.duration || 0}
		<section class="rr-sheet rr-donecard" data-testid="recipe-run-done">
			<div class="rr-sheet-head">
				<div class="t-eyebrow rr-accent">Done</div>
				<button type="button" class="rr-close" aria-label="Close" onclick={() => run.closeFinished()}>
					<XIcon aria-hidden="true" />
				</button>
			</div>
			<h2 class="sr-only">{finished.recipeName ?? 'Recipe'}</h2>
			<div class="rr-made">
				{#if totalMs > 0}<span class="rr-total" data-testid="recipe-done-total">{mss(Math.round(totalMs / 1000))}</span>{/if}
				<span class="rr-of">{madeText(finished)}</span>
			</div>
			{#if wand}
				{#if wand.probed}<p class="sm-sub">{wand.probed.title}{#if wand.probed.sub}. {wand.probed.sub}{/if}</p>{/if}
				{#if steam}<SteamAfter plain topUp={wand.topUp} lastStop={steamMilk.lastStop} onTopUp={steamMilk.topUp} onStart={steam.onStart} pageGuard={g} />{/if}
			{/if}
			{#if backTo}
				{@const line = backTo}
				<p class="rr-note rr-back" data-testid="recipe-done-back">
					<span>{line.text}</span>
					<button type="button" class="rr-link" onclick={() => onSaveDone?.(line)}>Save</button>
				</p>
			{:else if backTo === undefined && finished.card.resetLine}<p class="rr-note">{finished.card.resetLine}</p>{/if}
			{#if finished.card.grindLine}<p class="rr-note">{finished.card.grindLine}</p>{/if}
			<div class="sr-only" role="status">Done{madeText(finished) ? `. ${madeText(finished)}` : ''}</div>
		</section>
	{/if}
{/snippet}

{#snippet doneAfter()}
	{#if doneRow}
		{@const row = doneRow}
		<div class="rr-rate">
			<span class="rr-rate-l">Rate it</span>
			<StarRating rating={row.metadata.rating} interactive size={24} onRate={(n) => onRate?.(row.id, n)} />
			<button type="button" class="rr-link" aria-label="Notes in History" onclick={() => onNotes?.(row.id)}>
				<PencilSimpleIcon aria-hidden="true" /> Notes
			</button>
		</div>
	{/if}
{/snippet}

{#snippet top()}
	{@render leadPart()}
	{#if run.live}
		{@render small(actions)}
	{:else if finished}
		{@render donePart()}
	{:else}
		{@render readyPart()}
	{/if}
{/snippet}

{#snippet stepsPart()}
	{#if run.live}
		<ManualSteps items={editable(view?.steps ?? [], stepRows(view), view?.shot?.yieldLabel)} current={currentRow(view)} follow={!phone} />
		{@render locked()}
	{:else if finished}
		<ManualSteps items={doneRows(finished)} />
		{@render doneAfter()}
	{:else}
		{@render readyStepsPart()}
	{/if}
{/snippet}

{#if phone}
	<div class="rr-page" data-testid="recipe-runner">
		<div class="rr-page" data-testid={run.live || finished ? undefined : 'recipe-run-ready'}>
			{@render top()}
			{@render stepsPart()}
		</div>
		{#if run.live || finished}{@render shotCard()}{/if}
		{#if run.live || finished || !byHand}{@render tiles()}{/if}
		{#if hasShot && !run.live && !finished}{@render last?.()}{/if}
		{@render stopped()}
	</div>
{:else}
	<!-- The dashboard's own frame: the cards beside the readouts and the chart, or the steps where there is no curve. -->
	{@const curve = chart !== undefined && (run.live || finished ? true : hasShot)}
	{@const alone = byHand && !run.live && !finished && !lead}
	<div class={['crema-dash-main', { 'rr-alone': alone }]} data-testid="recipe-runner">
		<div class="crema-dash-timercol" data-testid={run.live || finished ? undefined : 'recipe-run-ready'}>
			{@render top()}
			{#if curve || alone}{@render stepsPart()}{/if}
			{#if last && hasShot && !run.live && !finished}<div class="rr-last"><div>{@render last()}</div></div>{/if}
			{@render stopped()}
		</div>
		{#if !alone}
			<div class="crema-dash-chartcol">
				{#if hasShot && channels && !run.live && !finished}{@render channels()}{:else}{@render readouts()}{/if}
				{#if curve}{@render chart?.()}{:else}{@render stepsPart()}{/if}
			</div>
		{/if}
	</div>
{/if}

<style>
	.rr-page {
		display: flex;
		flex-direction: column;
		gap: 10px;
	}
	/* Steps to do by hand, before Start: one column, as wide as they read well. */
	.rr-alone {
		grid-template-columns: minmax(0, 640px);
	}
	/* The height the steps leave: the last shot's card shows only where all of it fits. */
	.rr-last {
		flex: 1 1 0;
		min-height: 0;
		container-type: size;
	}
	.rr-last > div {
		display: none;
	}
	@container (min-height: 132px) {
		.rr-last > div {
			display: block;
		}
	}
	.rr-sofar {
		margin: 0;
	}
	.rr-sofar span {
		font-family: var(--font-mono);
		font-variant-numeric: tabular-nums;
	}
	.rr-after {
		margin: 8px 0;
		padding-top: 10px;
		border-top: 1px solid rgba(var(--tint-rgb), 0.1);
	}
	.rr-sheet {
		display: flex;
		flex-direction: column;
		gap: 6px;
		padding: 14px 16px;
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
	.rr-made {
		display: flex;
		flex-wrap: wrap;
		align-items: baseline;
		gap: 2px 10px;
		line-height: 1.1;
	}
	.rr-total {
		font-family: var(--font-mono);
		font-size: 40px;
		font-weight: 500;
		font-variant-numeric: tabular-nums;
		letter-spacing: -1.5px;
		color: var(--fg-1);
	}
	.rr-of {
		font-size: 14px;
		color: var(--fg-3);
	}
	.rr-donecard .sm-sub {
		margin: 0;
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
		padding: 6px 0;
		font-size: 14px;
		color: var(--fg-accent);
	}
	.rr-rate {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 4px 12px;
		padding: 0 4px;
		font-family: var(--font-sans);
	}
	.rr-rate-l {
		font-size: 13px;
		color: var(--fg-3);
	}
	.rr-rate .rr-link {
		margin-left: auto;
	}
	.rr-shot-head {
		display: flex;
		flex-wrap: wrap;
		align-items: baseline;
		justify-content: space-between;
		gap: 2px 10px;
		font-size: 13px;
		color: var(--fg-1);
	}
	.rr-shot-head b {
		font-weight: 600;
	}
	.rr-shot-head span {
		font-family: var(--font-mono);
		font-size: 12px;
		font-variant-numeric: tabular-nums;
		color: var(--fg-3);
	}
	.rr-shot-curve {
		height: 96px;
		overflow: hidden;
		border-radius: var(--radius-md);
		background: var(--bg-page);
	}
	.rr-note,
	.rr-body {
		margin: 0;
		font: 13px/1.45 var(--font-sans);
		color: var(--fg-3);
	}
	.rr-body {
		color: var(--fg-2);
	}
	.rr-dose-locked {
		padding: 0 16px;
	}
	.rr-back {
		display: flex;
		align-items: center;
		gap: 12px;
	}
	.rr-back > span {
		flex: 1;
	}
	.rr-back .rr-link {
		position: relative;
		font-weight: 600;
	}
	/* The touch area, 44 px high. */
	.rr-back .rr-link::before {
		content: '';
		position: absolute;
		inset: -6px -10px;
	}
	.rr-setting {
		display: flex;
		flex-wrap: wrap;
		gap: 2px 6px;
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
	.rr-scale-note > :global(svg) {
		flex: none;
		margin-top: 2px;
		font-size: 18px;
		color: var(--warning);
	}
	.rr-scale-note[data-kind='back'] > :global(svg) {
		color: var(--success);
	}
	.rr-armed {
		display: flex;
		align-items: center;
		gap: 8px;
	}
	.rr-actions {
		display: flex;
		flex-wrap: wrap;
		/* Two rows of 44 px touch areas don't meet. */
		gap: 14px 8px;
	}
	.rr-btn {
		position: relative;
		display: inline-flex;
		align-items: center;
		gap: 6px;
		font-family: var(--font-sans);
		font-size: 13px;
		padding: 6px 12px;
		border-radius: var(--radius-pill);
		border: 1px solid rgba(var(--tint-rgb), 0.2);
		background: transparent;
		color: var(--fg-1);
		cursor: pointer;
	}
	/* The touch area, 44 px high. */
	.rr-btn::before {
		content: '';
		position: absolute;
		inset: -7px -4px;
	}
	.rr-btn:focus-visible,
	.rr-link:focus-visible,
	.rr-close:focus-visible {
		outline: none;
		box-shadow: var(--shadow-focus);
	}
	.rr-btn[aria-disabled='true'] {
		opacity: 0.5;
		cursor: default;
	}
	.rr-stopped {
		margin: 0;
		font-family: var(--font-sans);
		font-size: 13px;
		color: var(--danger);
	}
</style>
