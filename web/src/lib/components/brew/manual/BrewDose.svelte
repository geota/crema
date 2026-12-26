<script lang="ts">
	/**
	 * `BrewDose` — this cup's dose for a recipe's hand brew (#1215, designs/brew-dose):
	 * Quick Controls' stepper with its Typed / Weighed badge and one line under
	 * it, what the water does and the way back. The words, the range and the
	 * arithmetic are the core's (`BrewDoseView`).
	 */
	import { CupDoseFrom, type BrewDoseView } from '#lib/core/crema-core.js';
	import QuickStepper from '../QuickStepper.svelte';

	let {
		dose,
		onSet
	}: {
		dose: BrewDoseView;
		/** Set it, grams; `null` goes back. `keepWater`: only the line's button says it. */
		onSet: (g: number | null, keepWater?: boolean) => void;
	} = $props();

	const badge = $derived(dose.from === CupDoseFrom.Typed ? 'Typed' : dose.from === CupDoseFrom.Scale ? 'Weighed' : null);
</script>

<div class="bd" data-testid="brew-dose">
	<div class="bd-row">
		<span class="bd-label">{dose.label}</span>
		{#if badge}<span class={['bd-badge', { 'is-typed': dose.from === CupDoseFrom.Typed }]}>{badge}</span>{/if}
	</div>
	<QuickStepper
		value={dose.g}
		name={dose.label}
		dimension="weight"
		min={dose.minG}
		max={dose.maxG}
		step={dose.stepG}
		onChange={(g) => onSet(g)}
		overridden={dose.from === CupDoseFrom.Typed}
	/>
	{#if dose.line}
		<div class="bd-line">
			<span role="status">{dose.line}</span>
			{#if dose.waterAction}
				{@const water = dose.waterAction}
				<button type="button" class="bd-act" onclick={() => onSet(dose.g, water.keepWater)}>{water.label}</button>
			{/if}
			{#if dose.backLabel}
				<button type="button" class="bd-act" onclick={() => onSet(null)}>{dose.backLabel}</button>
			{/if}
		</div>
	{/if}
</div>

<style>
	.bd {
		max-width: 360px;
		margin: 8px 0 6px;
		font-family: var(--font-sans);
	}
	.bd-row {
		display: flex;
		align-items: center;
		gap: 8px;
		margin-bottom: 6px;
	}
	.bd-label {
		font-size: 13px;
		font-weight: 600;
		color: var(--fg-1);
	}
	/* The Dose card's badge (`DoseGrindStepper`). */
	.bd-badge {
		padding: 1px 6px;
		border-radius: 999px;
		background: rgba(var(--copper-rgb), 0.16);
		color: var(--fg-accent);
		font-size: 10px;
		font-weight: 700;
		letter-spacing: var(--track-allcaps);
		text-transform: uppercase;
	}
	.bd-badge.is-typed {
		background: rgba(var(--tint-rgb), 0.08);
		color: var(--fg-3);
	}
	.bd-line {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 4px 14px;
		margin-top: 8px;
		font-size: 13px;
		line-height: 1.45;
		color: var(--fg-3);
	}
	.bd-act {
		padding: 4px 0;
		border: 0;
		background: none;
		font: inherit;
		font-weight: 600;
		color: var(--fg-accent);
		cursor: pointer;
	}
</style>
