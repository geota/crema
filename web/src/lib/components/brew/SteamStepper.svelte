<script lang="ts">
	/**
	 * `SteamStepper` — the Steam card. "Steam" prefix with a Time | Flow |
	 * Temp three-way toggle (Temp added 2026-05-22 — DE1 firmware target,
	 * mirrors the ShotSettings `steamTemp` field).
	 *
	 * While a milk probe reads (#857), Time is Stop at, the temperature it
	 * stops steam at, and the dot turns its stop on and off. Change shows the
	 * steam time behind it. Where Crema can only say when, Time stays and Change
	 * shows the temperature.
	 *
	 * While a recipe's Steam step sets the milk or the time (`cup`, #1207), the
	 * card edits this cup: a step by milk adds a Milk side, the value set is
	 * in italics with ↺, and the person's own steam time is never written.
	 */
	import ArrowCounterClockwiseIcon from 'phosphor-svelte/lib/ArrowCounterClockwiseIcon';
	import type { BrewParamState } from './brew-params.svelte';
	import { quickControlBounds, recipeEditorBounds } from '#lib/core/bounds.js';
	import QuickSplitLabel from './QuickSplitLabel.svelte';
	import QuickStepper from './QuickStepper.svelte';
	import QuickChipRow from './QuickChipRow.svelte';
	import SteamCardLine from '#lib/components/steam/SteamCardLine.svelte';
	import SteamProbeLine from '#lib/components/steam/SteamProbeLine.svelte';
	import { getMilkProbeStore, STOP_AT_C } from '#lib/steam/probe.svelte.js';
	import { getSettingsStore } from '#lib/settings/index.js';
	import { cupSteamLine, stepMilkG } from '#lib/steam/copy.js';
	import type { CupSteam } from '#lib/steam/cup-steam.js';
	import { getSteamMilkStore } from '#lib/steam/store.svelte.js';

	let {
		params,
		onCalibrate,
		cup = null,
		cupOnly = false
	}: {
		params: BrewParamState;
		onCalibrate?: () => void;
		/** The recipe's Steam step this card sets for the cup. */
		cup?: CupSteam | null;
		/** Only what is this cup's: the step's milk and time, and nothing that is kept (#1494). */
		cupOnly?: boolean;
	} = $props();
	/** The steppers' ranges, from the core's table (F8). */
	const b = quickControlBounds();

	const p = $derived(cupOnly ? { ...params.current, steamMode: 'time' as const } : params.current);
	const steam = getSteamMilkStore();
	/** The time set from milk while there is one, else the user's own (#848). */
	const time = $derived(cup?.step.time.seconds ?? steam.view?.appliedS ?? p.steamTime);
	const unit = $derived(getSettingsStore().current.weightUnit);
	/** Milk or Time, as tapped on this step; else the one that was set. */
	let side = $state<{ stepId: string; milk: boolean } | null>(null);
	const milkG = $derived(cup && p.steamMode === 'time' ? stepMilkG(cup.step, cup.detail) : undefined);
	const onMilk = $derived(milkG != null && (side?.stepId === cup?.step.stepId ? side?.milk === true : cup?.step.setS == null));
	const line = $derived(cup ? cupSteamLine(cup.step, cup.detail, cup.recipeName, unit) : null);
	const limits = $derived(cup ? recipeEditorBounds().steamS : b.steamTimeS);

	function setTime(seconds: number): void {
		if (cup) cup.set({ steamS: seconds });
		else params.set('steamTime', seconds);
	}
	const probe = getMilkProbeStore();
	/** Change was tapped: the stepper shows the number that isn't in charge. */
	let changing = $state(false);
	const stopAt = $derived(!cupOnly && p.steamMode === 'time' && !onMilk && (probe.on ? !changing : probe.cueOnly && changing));

	function dot(): void {
		if (p.steamMode === 'temp') params.set('steamTemp', p.steamTemp > 0 ? 0 : 148);
		else probe.allow(!probe.allowed);
		changing = false;
	}
</script>

<div class={{ wraps: stopAt || cup?.detail.milkG != null }}>
	<QuickSplitLabel
		prefix="Steam"
		options={[
			...(cup?.detail.milkG != null ? [{ id: 'milk', label: 'milk' }] : []),
			{ id: 'time', label: stopAt ? 'stop at' : 'time' },
			...(cupOnly ? [] : [{ id: 'flow', label: 'flow' }, { id: 'temp', label: 'temp' }])
		]}
		value={onMilk ? 'milk' : p.steamMode}
		onChange={(v) => {
			changing = false;
			if (cup) side = { stepId: cup.step.stepId, milk: v === 'milk' };
			if (!cupOnly) params.set('steamMode', v === 'milk' ? 'time' : (v as 'time' | 'flow' | 'temp'));
		}}
		dot={!cupOnly && (p.steamMode === 'temp' || (p.steamMode === 'time' && probe.view !== null))}
		dotOn={p.steamMode === 'temp' ? p.steamTemp > 0 : probe.allowed}
		onDot={dot}
	/>
	{#if stopAt}
		<QuickStepper
			value={probe.stopAtC}
			name="Stop steam at"
			dimension="temp"
			min={STOP_AT_C.min}
			max={STOP_AT_C.max}
			step={STOP_AT_C.step}
			onChange={(c) => probe.setStopAt(c)}
			fmt={(v) => v.toFixed(0)}
		/>
		<div style="height:6px"></div>
		<QuickChipRow options={[50, 55, 60, 65, 70]} value={probe.stopAtC} name="Stop steam at" dimension="temp" onChange={(c) => probe.setStopAt(c)} fmt={(v) => v.toFixed(0)} />
	{:else if onMilk && milkG != null}
		{@const g = recipeEditorBounds().milkG}
		<QuickStepper
			value={milkG}
			name="Milk"
			dimension="weight"
			min={g.min}
			max={g.max}
			step={g.step}
			onChange={(v) => cup?.set({ milkG: v })}
			fmt={unit === 'g' ? (v) => v.toFixed(0) : undefined}
			overridden={cup?.step.setMilkG != null}
		/>
		<div style="height:6px"></div>
		<QuickChipRow options={[100, 130, 150, 200, 250]} value={milkG} name="Milk" dimension="weight" onChange={(v) => cup?.set({ milkG: v })} fmt={unit === 'g' ? (v) => v.toFixed(0) : undefined} />
	{:else if p.steamMode === 'time'}
		<QuickStepper
			value={time}
			name="Steam time"
			unit="s"
			min={limits.min}
			max={limits.max}
			step={limits.step}
			onChange={setTime}
			fmt={(v) => v.toFixed(0)}
			overridden={cup?.step.setS != null}
		/>
		<div style="height:6px"></div>
		<QuickChipRow
			options={[5, 10, 15, 20, 30]}
			value={time}
			name="Steam time"
			unit="s"
			onChange={setTime}
		/>
	{:else if p.steamMode === 'flow'}
		<QuickStepper
			value={p.steamFlow}
			name="Steam flow"
			unit="ml/s"
			min={b.steamFlowMlS.min}
			max={b.steamFlowMlS.max}
			step={b.steamFlowMlS.step}
			onChange={(v) => params.set('steamFlow', v)}
			fmt={(v) => v.toFixed(1)}
		/>
		<div style="height:6px"></div>
		<QuickChipRow
			options={[0.6, 0.9, 1.2, 1.6, 2.0]}
			value={p.steamFlow}
			name="Steam flow"
			onChange={(v) => params.set('steamFlow', v)}
			fmt={(v) => v.toFixed(1)}
		/>
	{:else}
		<!-- steamTemp === 0 disables the steam heater (DE1 firmware: a target
		     below 135 °C snaps to 0 = off). The dot on the "Steam" label is the
		     enable toggle; dialling/chipping a temp re-arms it. Floor is 135 so
		     the user can't land in the silent 120–134 snap-to-off band. -->
		<div class="sts-temp" class:is-off={p.steamTemp === 0}>
			<QuickStepper
				value={p.steamTemp}
				name="Steam temperature"
				dimension="temp"
				min={b.steamTempC.min}
				max={b.steamTempC.max}
				step={b.steamTempC.step}
				onChange={(v) => params.set('steamTemp', v)}
			/>
			<div style="height:6px"></div>
			<QuickChipRow
				options={[140, 145, 148, 150, 155]}
				value={p.steamTemp}
				name="Steam temperature"
				dimension="temp"
				onChange={(v) => params.set('steamTemp', v)}
			/>
		</div>
	{/if}
	{#if line && cup && p.steamMode === 'time'}
		<div class="cup-line" role="status">
			<span>{line.text}</span>
			{#if line.backTo}
				<button type="button" onclick={() => cup?.set(null)} aria-label="Back to {line.backTo}" title="Back to {line.backTo}"><ArrowCounterClockwiseIcon aria-hidden="true" /></button>
			{/if}
		</div>
	{/if}
	{#if !cupOnly}
	<SteamProbeLine what={p.steamMode === 'time' && !onMilk} {changing} onChange={() => (changing = !changing)} />
	<SteamCardLine {onCalibrate} problemsOnly={probe.view !== null && p.steamMode === 'time'} />
	{/if}
</div>

<style>
	.wraps :global(.qsplit) {
		flex-wrap: wrap;
		row-gap: 2px;
	}
	.wraps :global(.qsplit button) {
		white-space: nowrap;
	}
	.cup-line {
		display: flex;
		align-items: center;
		gap: 4px;
		margin-top: 8px;
		font: 12.5px/1.4 var(--font-sans);
		color: var(--fg-3);
	}
	.cup-line button {
		position: relative;
		display: flex;
		flex: none;
		padding: 4px;
		border: 0;
		border-radius: 6px;
		background: none;
		color: var(--fg-accent);
		font-size: 14px;
		cursor: pointer;
	}
	/* A 44 px target around the icon. */
	.cup-line button::before {
		content: '';
		position: absolute;
		inset: -11px;
	}
	.cup-line button:focus-visible {
		outline: none;
		box-shadow: var(--shadow-focus);
	}
	/* Mirror SegmentRow's .pe-seg-cell-input.is-off: dim the temp controls when
	   the steam heater is disabled (steamTemp === 0). */
	.sts-temp {
		transition: opacity var(--dur-1) var(--ease);
	}
	.sts-temp.is-off {
		opacity: 0.4;
	}
</style>
