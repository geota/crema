<script lang="ts">
	/**
	 * `BrewDose` — this cup's dose for a recipe's hand brew (#1215,
	 * designs/brew-dose). Quick Controls' stepper with its Typed / Weighed
	 * badge, and under it what follows the dose and the way back. The words,
	 * the range and the arithmetic are the core's (`BrewDoseView`).
	 */
	import type { PressGuard } from '#lib/brew/press-guard.js';
	import { CupDoseFrom, type BrewDoseView } from '#lib/core/crema-core.js';
	import type { Snippet } from 'svelte';
	import QuickStepper from '../QuickStepper.svelte';
	import DoseLine from './DoseLine.svelte';

	let {
		dose,
		guard,
		chip,
		onOpen,
		onSet,
		onKeep
	}: {
		dose: BrewDoseView;
		/** Brew's press guard: the line's buttons come and go, and others move into their place. */
		guard: PressGuard;
		/** The "This cup" chip, across from the label. */
		chip?: Snippet;
		/** A button of the editor was pressed: called before what it does. */
		onOpen?: () => void;
		/** Set it, grams; `null` goes back. */
		onSet: (g: number | null) => void;
		/** Keep what follows the dose as the recipe has it, or scale it. */
		onKeep: (keep: boolean) => void;
	} = $props();

	const badge = $derived(dose.from === CupDoseFrom.Typed ? 'Typed' : dose.from === CupDoseFrom.Scale ? 'Weighed' : null);
</script>

<div class="bd" data-testid="brew-dose" onclickcapture={onOpen}>
	<div class="bd-row">
		<span class="bd-label">{dose.label}</span>
		{#if badge}<span class={['bd-badge', { 'is-typed': dose.from === CupDoseFrom.Typed }]}>{badge}</span>{/if}
		{#if chip}<div class="bd-chip">{@render chip()}</div>{/if}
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
		<div class="bd-under">
			<DoseLine
				line={dose.line}
				keep={dose.waterAction && { label: dose.waterAction.label, value: dose.waterAction.keepWater }}
				backLabel={dose.backLabel}
				{guard}
				name="brew-dose"
				onBack={() => onSet(null)}
				{onKeep}
			/>
		</div>
	{/if}
</div>

<style>
	.bd {
		container-type: inline-size;
		max-width: 360px;
		margin: 8px 0 6px;
		font-family: var(--font-sans);
	}
	.bd-row {
		display: flex;
		align-items: center;
		gap: 8px;
		/* The chip's height, there or not. */
		height: 28px;
		margin-bottom: 4px;
	}
	.bd-label {
		font-size: 13px;
		font-weight: 600;
		color: var(--fg-1);
	}
	.bd-chip {
		display: flex;
		flex: 1;
		justify-content: flex-end;
		min-width: 0;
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
	.bd-under {
		margin-top: 8px;
	}
	/* A narrow card: the line's buttons on their own row. */
	@container (max-width: 320px) {
		.bd-under :global(.bd-says) {
			flex-basis: 100%;
		}
	}
</style>
