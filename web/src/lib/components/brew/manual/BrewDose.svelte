<script lang="ts" module>
	import { CupDoseFrom, type BrewDoseView, type RecipeShotView } from '#lib/core/crema-core.js';

	/** A dose as `BrewDose` draws it: a hand brew's, or a recipe's one shot's. */
	export interface DoseEdit {
		label: string;
		/** The number's whole name for a screen reader, where the core has one. */
		editLabel?: string;
		g: number;
		from: CupDoseFrom;
		minG: number;
		maxG: number;
		stepG: number;
		/** What follows the dose, or stays. */
		line?: string;
		/** Keep or scale it. */
		keep?: { label: string; value: boolean };
		backLabel?: string;
		/** Beside the stepper: "→ 40 g 1:2". */
		result?: { text: string; changed: boolean };
		/** The hot water behind a shot, and when it is limited. */
		notes?: string[];
	}

	/** The hand brew's dose (#1215). */
	export function brewDoseEdit(d: BrewDoseView): DoseEdit {
		return { ...d, keep: d.waterAction && { label: d.waterAction.label, value: d.waterAction.keepWater } };
	}

	/** The dose of a recipe's one shot (#1494). The water shows once the shot is this cup's own, or when it is limited. */
	export function shotDoseEdit(s: RecipeShotView): DoseEdit {
		const { water, yieldAction } = s;
		return {
			...s,
			label: 'Dose',
			editLabel: s.doseLabel,
			g: s.doseG,
			keep: yieldAction && { label: yieldAction.label, value: yieldAction.keepYield },
			result: { text: s.result, changed: s.yieldChanged },
			notes: water && (s.line || water.limit) ? [water.line, ...(water.limit ? [water.limit] : [])] : []
		};
	}
</script>

<script lang="ts">
	/**
	 * `BrewDose` — this cup's dose for a recipe: its hand brew's (#1215,
	 * designs/brew-dose) or its one shot's (#1494, designs/recipe-this-cup).
	 * Quick Controls' stepper with its Typed / Weighed badge, and under it what
	 * follows the dose and the way back. The words, the range and the
	 * arithmetic are the core's (`BrewDoseView`, `RecipeShotView`).
	 */
	import type { Control, PressGuard } from '#lib/brew/press-guard.js';
	import QuickStepper from '../QuickStepper.svelte';

	let {
		dose,
		guard,
		testid = 'brew-dose',
		onOpen,
		onSet,
		onKeep
	}: {
		dose: DoseEdit;
		/** Brew's press guard: the line's buttons come and go, and others move into their place. */
		guard: PressGuard;
		testid?: string;
		/** A button of the editor was pressed: called before what it does. */
		onOpen?: () => void;
		/** Set it, grams; `null` goes back. */
		onSet: (g: number | null) => void;
		/** Keep what follows the dose as the recipe has it, or scale it. */
		onKeep: (keep: boolean) => void;
	} = $props();

	const badge = $derived(dose.from === CupDoseFrom.Typed ? 'Typed' : dose.from === CupDoseFrom.Scale ? 'Weighed' : null);
	const control = (label: string): Control => ({ id: `${testid}|${label}`, starts: false, hand: true });
</script>

{#snippet action(label: string, act: () => void)}
	<button
		type="button"
		class="bd-act"
		onpointerdown={(e) => guard.down(control(label), e)}
		onkeydown={(e) => guard.key(e, control(label))}
		onblur={guard.blur}
		onclick={(e) => {
			if (guard.take(e, control(label))) act();
		}}>{label}</button
	>
{/snippet}

<div class="bd" data-testid={testid} onclickcapture={onOpen}>
	<div class="bd-row">
		<span class="bd-label">{dose.label}</span>
		{#if badge}<span class={['bd-badge', { 'is-typed': dose.from === CupDoseFrom.Typed }]}>{badge}</span>{/if}
	</div>
	<div class={{ 'bd-edit': dose.result }}>
		<QuickStepper
			value={dose.g}
			name={dose.label}
			editLabel={dose.editLabel}
			dimension="weight"
			min={dose.minG}
			max={dose.maxG}
			step={dose.stepG}
			onChange={(g) => onSet(g)}
			overridden={dose.from === CupDoseFrom.Typed}
		/>
		{#if dose.result}<span class={['bd-result', { 'is-changed': dose.result.changed }]}>{dose.result.text}</span>{/if}
	</div>
	{#if dose.line}
		<div class="bd-line">
			<span role="status">{dose.line}</span>
			{#if dose.keep}
				{@const keep = dose.keep}
				{@render action(keep.label, () => onKeep(keep.value))}
			{/if}
			{#if dose.backLabel}{@render action(dose.backLabel, () => onSet(null))}{/if}
		</div>
	{/if}
	{#each dose.notes as note (note)}<p class="bd-note">{note}</p>{/each}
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
	.bd-edit {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 6px 12px;
	}
	/* One width whatever the result says: + stays under the finger. */
	.bd-edit > :global(.qcs) {
		flex: none;
		width: 176px;
	}
	.bd-result {
		flex: 1 1 84px;
		font-family: var(--font-mono);
		font-size: 16px;
		font-weight: 500;
		font-variant-numeric: tabular-nums;
		line-height: 1.25;
		color: var(--fg-1);
	}
	.bd-result.is-changed {
		font-style: italic;
		color: var(--fg-accent);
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
	.bd-note {
		margin: 4px 0 0;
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
