<script lang="ts">
	/**
	 * `SteamFromMilkRows` — Settings › Brew defaults › Steam from milk weight
	 * (#848, design section 7): the switch, each calibrated flow with Edit,
	 * Calibrate for another, learning from stops, and how many are recorded.
	 */
	import type { CalibrationPoint } from '#lib/core/crema-core.js';
	import StGroup from '#lib/components/settings/StGroup.svelte';
	import StRow from '#lib/components/settings/StRow.svelte';
	import StToggle from '#lib/components/settings/StToggle.svelte';
	import type { WeightUnit } from '#lib/settings/index.js';
	import { addFlowSub, flowSub, flowText } from '#lib/steam/copy.js';
	import SteamPointsSheet from './SteamPointsSheet.svelte';

	let {
		on,
		onToggle,
		flows,
		exampleG,
		unit,
		learn,
		onLearn,
		stops,
		onCalibrate,
		onDeletePoint
	}: {
		on: boolean;
		onToggle: (on: boolean) => void;
		/** The connected DE1's calibrated flows; `seconds` is the time for `exampleG`. */
		flows: { flowMlS: number; seconds: number | null; points: CalibrationPoint[] }[];
		/** The milk the rows' example times are for. */
		exampleG: number | null;
		unit: WeightUnit;
		learn: boolean;
		onLearn: (on: boolean) => void;
		/** Stops recorded for the connected DE1. */
		stops: number;
		onCalibrate: () => void;
		onDeletePoint: (atMs: number) => void;
	} = $props();

	let editing = $state<number | null>(null);
	const edited = $derived(flows.find((f) => f.flowMlS === editing));
</script>

<StGroup title="Steam from milk weight">
	<StRow title="Steam from milk weight" sub="Sets the steam time when milk settles on a scale. Off puts your own time back.">
		{#snippet control()}<StToggle {on} onChange={onToggle} label="Steam from milk weight" />{/snippet}
	</StRow>
	{#each flows as flow (flow.flowMlS)}
		<StRow title={flowText(flow.flowMlS)} sub={flowSub(flow.points.length, flow.seconds, exampleG, unit)}>
			{#snippet control()}
				<button type="button" class="st-btn" aria-label="Edit {flowText(flow.flowMlS)}" onclick={() => (editing = flow.flowMlS)}>Edit</button>
			{/snippet}
		</StRow>
	{/each}
	<StRow title="Add a flow" sub={addFlowSub(flows.map((f) => f.flowMlS))}>
		{#snippet control()}<button type="button" class="st-btn" onclick={onCalibrate}>Calibrate</button>{/snippet}
	</StRow>
	<StRow title="Learn from my stops" sub="When you stop steam before the timer, add that time at a quarter weight.">
		{#snippet control()}<StToggle on={learn} onChange={onLearn} label="Learn from my stops" />{/snippet}
	</StRow>
	<StRow
		title="Recorded stops"
		sub="Kept on this device for this DE1. It keeps the newest 500; after that each new stop drops the oldest."
	>
		{#snippet control()}<span class="count">{stops}</span>{/snippet}
	</StRow>
</StGroup>

{#if edited}
	<SteamPointsSheet flowMlS={edited.flowMlS} points={edited.points} onDelete={onDeletePoint} onClose={() => (editing = null)} />
{/if}

<style>
	.count {
		font: 500 15px var(--font-mono);
		color: var(--fg-1);
	}
</style>
