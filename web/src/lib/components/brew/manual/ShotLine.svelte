<script lang="ts">
	/**
	 * `ShotLine` — a recipe's one shot for this cup, as text: "18 g → 36 g ·
	 * 1:2", this cup's own numbers in copper italics (X91,
	 * planning/specs/recipe-this-cup.md). A tap opens Quick Controls while the
	 * shot can still change.
	 */
	import { targetText } from '#lib/brew/lead-card.js';
	import { CupDoseFrom, type RecipeShotView } from '#lib/core/crema-core.js';
	import { getSettingsStore } from '#lib/settings/index.js';

	let {
		shot,
		large = false,
		onOpen
	}: {
		shot: RecipeShotView;
		/** The phone ready card's size; else a step row's. */
		large?: boolean;
		/** Absent while nothing can be changed. */
		onOpen?: () => void;
	} = $props();

	const dose = $derived(targetText(shot.doseG, getSettingsStore().current.weightUnit));
	/** The core's "→ 40 g 1:2" without its arrow, the ratio apart. */
	const made = $derived.by(() => {
		const text = shot.result.replace(/^→\s*/, '');
		const at = text.lastIndexOf(' 1:');
		return at < 0 ? [text] : [text.slice(0, at), text.slice(at + 1)];
	});
</script>

{#snippet amount(text: string, changed: boolean)}
	{@const [value, unit] = text.split(' ')}
	<span class={['sl-num', { 'is-changed': changed }]}>{value}{' '}<em>{unit}</em></span>
{/snippet}
{#snippet line()}
	<!-- Weighed beans are no change of the person's: upright. -->
	{@render amount(dose, shot.from === CupDoseFrom.Typed)}
	<span class="sl-sep">→</span>
	{@render amount(made[0], shot.yieldChanged)}
	{#if made[1]}
		<span class="sl-sep">·</span>
		<span class={['sl-ratio', { 'is-changed': shot.yieldChanged }]}>{made[1]}</span>
	{/if}
	{#if shot.from === CupDoseFrom.Scale}<span class="sl-weighed">Weighed</span>{/if}
{/snippet}

{#if onOpen}
	<button
		type="button"
		class={['sl', { 'is-large': large }]}
		data-testid="shot-line"
		aria-label={shot.doseLabel}
		aria-haspopup="dialog"
		onclick={(e) => {
			// Safari gives a tapped button no focus, and the sheet hands it back here.
			e.currentTarget.focus();
			onOpen();
		}}>{@render line()}</button
	>
{:else}
	<p class={['sl', { 'is-large': large }]} data-testid="shot-line">{@render line()}</p>
{/if}

<style>
	.sl {
		display: flex;
		flex: none;
		flex-wrap: wrap;
		align-items: baseline;
		align-content: center;
		gap: 0 8px;
		width: 100%;
		min-height: 48px;
		margin: 0;
		padding: 0 16px;
		border: 0;
		background: none;
		font-family: var(--font-mono);
		font-size: 16px;
		font-weight: 500;
		font-variant-numeric: tabular-nums;
		line-height: 1.25;
		text-align: left;
		color: var(--fg-1);
	}
	button.sl {
		cursor: pointer;
	}
	button.sl:hover {
		background: rgba(var(--tint-rgb), 0.04);
	}
	button.sl:focus-visible {
		outline: none;
		box-shadow: inset 0 0 0 2px var(--copper-500);
	}
	.sl-num,
	.sl-ratio {
		white-space: nowrap;
	}
	.sl-num em {
		font-style: inherit;
	}
	.sl-sep {
		color: var(--fg-3);
	}
	.is-changed {
		font-style: italic;
		color: var(--fg-accent);
	}
	.sl-weighed {
		margin-left: auto;
		font-family: var(--font-sans);
		font-size: 12px;
		font-weight: 400;
		color: var(--fg-3);
	}
	/* The profile page's target (`PhoneReadyCard`), in its row's height. */
	.sl.is-large {
		gap: 0 10px;
		margin: -4px 0;
		padding: 0;
	}
	.is-large .sl-num {
		font-size: clamp(30px, 10.2vw, 40px);
		letter-spacing: -1.5px;
		/* The unit sits close, as there. */
		word-spacing: -0.5em;
		line-height: 1;
	}
	.is-large .sl-num em {
		font-family: var(--font-sans);
		font-size: 16px;
		font-weight: 400;
		letter-spacing: 0;
	}
	.is-large .sl-num:not(.is-changed) em {
		color: var(--fg-3);
	}
	.is-large .sl-sep,
	.is-large .sl-ratio {
		font-size: 20px;
	}
</style>
