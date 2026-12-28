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
		/** Beside the stepper, after an arrow: "40 g", "1:2". */
		result?: { parts: string[]; changed: boolean };
		/** The hot water behind a shot, and when it is limited. */
		notes?: string[];
	}

	/** The hand brew's dose (#1215). */
	export function brewDoseEdit(d: BrewDoseView): DoseEdit {
		return { ...d, keep: d.waterAction && { label: d.waterAction.label, value: d.waterAction.keepWater } };
	}

	/** The core's "→ 40 g 1:2" without its arrow, the ratio apart. */
	function resultParts(result: string): string[] {
		const text = result.replace(/^→\s*/, '');
		const at = text.lastIndexOf(' 1:');
		return at < 0 ? [text] : [text.slice(0, at), text.slice(at + 1)];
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
			result: { parts: resultParts(s.result), changed: s.yieldChanged },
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
	import type { Snippet } from 'svelte';
	import QuickStepper from '../QuickStepper.svelte';

	let {
		dose,
		guard,
		testid = 'brew-dose',
		chip,
		onOpen,
		onSet,
		onKeep
	}: {
		dose: DoseEdit;
		/** Brew's press guard: the line's buttons come and go, and others move into their place. */
		guard: PressGuard;
		testid?: string;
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
		{#if chip}<div class="bd-chip">{@render chip()}</div>{/if}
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
		{#if dose.result}
			<div class={['bd-result', { 'is-changed': dose.result.changed }]}>
				<span class="bd-arrow" aria-hidden="true">→</span>
				<div>{#each dose.result.parts as part (part)}<span>{part}</span>{' '}{/each}</div>
			</div>
		{/if}
	</div>
	{#if dose.line}
		<div class="bd-line">
			<span class="bd-says" role="status">{dose.line}</span>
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
	.bd-edit {
		display: flex;
		align-items: center;
		gap: 12px;
	}
	/* One width whatever the result says: + stays under the finger. */
	.bd-edit > :global(.qcs) {
		flex: none;
		width: 176px;
	}
	.bd-result {
		display: flex;
		flex: 1;
		align-items: center;
		gap: 8px;
		min-width: 0;
		white-space: nowrap;
		font-family: var(--font-mono);
		font-size: 16px;
		font-weight: 500;
		font-variant-numeric: tabular-nums;
		line-height: 1.25;
		color: var(--fg-1);
	}
	.bd-result > div {
		display: flex;
		flex-wrap: wrap;
		column-gap: 10px;
	}
	/* A narrow card: a smaller stepper, the yield over its ratio, and the
	   line's buttons on their own row. */
	@container (max-width: 320px) {
		.bd-edit > :global(.qcs) {
			width: 148px;
		}
		.bd-edit > :global(.qcs .qcs-val) {
			padding-inline: 2px;
		}
		.bd-edit > :global(.qcs .qcs-num) {
			font-size: 18px;
		}
		.bd-edit {
			gap: 10px;
		}
		.bd-result > div {
			flex-direction: column;
			flex-wrap: nowrap;
		}
		.bd-says {
			flex-basis: 100%;
		}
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
