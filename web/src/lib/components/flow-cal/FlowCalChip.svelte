<script lang="ts">
	/**
	 * The Brew chip on the Flow readout (#674, spec §9.6.2): the multiplier
	 * the DE1 reads and the active profile's state. Hidden for "Machine
	 * default". A tap at rest opens the profile's sheet; during a shot it
	 * shows the shot's multiplier and does nothing.
	 */
	import { getFlowCalStore } from '#lib/flow-cal/store.svelte.js';

	let { compact = false }: { compact?: boolean } = $props();

	const flowCal = getFlowCalStore();
	/** The core's chip for the active profile, or none (hidden). */
	const label = $derived(flowCal.view?.copy?.chip ?? null);
	const inert = $derived(!(label?.tappable ?? false));

	function open(e: MouseEvent): void {
		e.stopPropagation();
		const id = flowCal.view?.activeProfileId;
		if (!inert && id) flowCal.open(id);
	}
</script>

{#if label}
	<button
		type="button"
		class="fc-chip"
		class:fc-chip-amber={label.amber}
		disabled={inert}
		aria-label={label.description}
		data-testid="flow-cal-chip"
		onclick={open}>{compact ? label.compact : label.full}</button
	>
{/if}

<style>
	.fc-chip {
		font-family: var(--font-mono);
		font-size: 11px;
		line-height: 1;
		padding: 3px 6px;
		border-radius: 999px;
		border: 1px solid rgba(var(--tint-rgb), 0.18);
		background: rgba(var(--tint-rgb), 0.04);
		color: var(--fg-2);
		cursor: pointer;
		white-space: nowrap;
	}
	.fc-chip:disabled {
		cursor: default;
	}
	.fc-chip-amber {
		color: var(--warning);
		border-color: rgba(var(--warning-rgb), 0.45);
	}
</style>
