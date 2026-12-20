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
	 */
	import type { BrewParamState } from './brew-params.svelte';
	import { quickControlBounds } from '#lib/core/bounds.js';
	import QuickSplitLabel from './QuickSplitLabel.svelte';
	import QuickStepper from './QuickStepper.svelte';
	import QuickChipRow from './QuickChipRow.svelte';
	import SteamCardLine from '#lib/components/steam/SteamCardLine.svelte';
	import SteamProbeLine from '#lib/components/steam/SteamProbeLine.svelte';
	import { getMilkProbeStore, STOP_AT_C } from '#lib/steam/probe.svelte.js';
	import { getSteamMilkStore } from '#lib/steam/store.svelte.js';

	let { params, onCalibrate }: { params: BrewParamState; onCalibrate?: () => void } = $props();
	/** The steppers' ranges, from the core's table (F8). */
	const b = quickControlBounds();

	const p = $derived(params.current);
	const steam = getSteamMilkStore();
	/** The time set from milk while there is one, else the user's own (#848). */
	const time = $derived(steam.view?.appliedS ?? p.steamTime);
	const probe = getMilkProbeStore();
	/** Change was tapped: the stepper shows the number that isn't in charge. */
	let changing = $state(false);
	const stopAt = $derived(p.steamMode === 'time' && (probe.on ? !changing : probe.cueOnly && changing));

	function dot(): void {
		if (p.steamMode === 'temp') params.set('steamTemp', p.steamTemp > 0 ? 0 : 148);
		else probe.allow(!probe.allowed);
		changing = false;
	}
</script>

<div class={{ stopat: stopAt }}>
	<QuickSplitLabel
		prefix="Steam"
		options={[
			{ id: 'time', label: stopAt ? 'stop at' : 'time' },
			{ id: 'flow', label: 'flow' },
			{ id: 'temp', label: 'temp' }
		]}
		value={p.steamMode}
		onChange={(v) => {
			changing = false;
			params.set('steamMode', v as 'time' | 'flow' | 'temp');
		}}
		dot={p.steamMode === 'temp' || (p.steamMode === 'time' && probe.view !== null)}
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
	{:else if p.steamMode === 'time'}
		<QuickStepper
			value={time}
			name="Steam time"
			unit="s"
			min={b.steamTimeS.min}
			max={b.steamTimeS.max}
			step={b.steamTimeS.step}
			onChange={(v) => params.set('steamTime', v)}
			fmt={(v) => v.toFixed(0)}
		/>
		<div style="height:6px"></div>
		<QuickChipRow
			options={[5, 10, 15, 20, 30]}
			value={time}
			name="Steam time"
			unit="s"
			onChange={(v) => params.set('steamTime', v)}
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
	<SteamProbeLine what={p.steamMode === 'time'} {changing} onChange={() => (changing = !changing)} />
	<SteamCardLine {onCalibrate} problemsOnly={probe.view !== null && p.steamMode === 'time'} />
</div>

<style>
	.stopat :global(.qsplit) {
		flex-wrap: wrap;
		row-gap: 2px;
	}
	.stopat :global(.qsplit button) {
		white-space: nowrap;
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
