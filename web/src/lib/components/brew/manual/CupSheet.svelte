<script lang="ts">
	/**
	 * `CupSheet` — a recipe's yield or milk for this cup (#1494), opened from its
	 * step's row: Quick Controls' own stepper, with this cup's values only, in the app's sheet, a dialog on a
	 * wide page. It opens only while the value can still change, never over a
	 * Stop (`BrewDashboard`).
	 */
	import ArrowCounterClockwiseIcon from 'phosphor-svelte/lib/ArrowCounterClockwiseIcon';
	import type { RecipeShotView } from '#lib/core/crema-core.js';
	import PhoneSheet from '#lib/shell/PhoneSheet.svelte';
	import { phoneLayout } from '#lib/shell/phone.svelte.js';
	import type { CupSteam } from '#lib/steam/cup-steam.js';
	import type { BrewParamState } from '../brew-params.svelte';
	import SteamStepper from '../SteamStepper.svelte';
	import YieldRatioStepper from '../YieldRatioStepper.svelte';

	let {
		open,
		what,
		shot,
		shotParams,
		steam,
		steamParams,
		resets,
		onReset,
		onClose
	}: {
		open: boolean;
		what: 'yield' | 'milk';
		/** The recipe's one shot in this cup. */
		shot: RecipeShotView | null;
		/** The yield stepper's values, which write to that shot. */
		shotParams: BrewParamState;
		/** The Steam step the milk is of. */
		steam: CupSteam | null;
		/** Quick Controls' values: read here, never written. */
		steamParams: BrewParamState;
		/** This cup has its own value here, or its own way of holding the yield. */
		resets: boolean;
		/** Back to the recipe's. */
		onReset: () => void;
		onClose: () => void;
	} = $props();

	const title = $derived(what === 'yield' ? 'Shot yield' : steam?.detail.milkG == null ? 'Steam time' : 'Steam milk');
</script>

<PhoneSheet {open} {onClose} {title} subtitle="For this cup only." dialog={!phoneLayout.current}>
	{#if what === 'yield'}
		<YieldRatioStepper params={shotParams} seedTip={false} />
		{#if shot?.water}
			<p class="cs-note" role="status">{shot.water.line}</p>
			{#if shot.water.limit}<p class="cs-note">{shot.water.limit}</p>{/if}
		{/if}
	{:else if steam}
		<SteamStepper params={steamParams} cup={steam} cupOnly />
	{/if}
	{#snippet foot()}
		<button type="button" class="cs-reset" aria-disabled={!resets} onclick={() => resets && onReset()}>
			<ArrowCounterClockwiseIcon aria-hidden="true" /> Reset
		</button>
	{/snippet}
</PhoneSheet>

<style>
	.cs-note {
		margin: 10px 0 0;
		font: 13px/1.45 var(--font-sans);
		color: var(--fg-3);
	}
	.cs-note + .cs-note {
		margin-top: 4px;
	}
	/* Quick Controls' Reset (`PhoneQuickSheet`). */
	.cs-reset {
		display: inline-flex;
		align-items: center;
		gap: 8px;
		min-height: 44px;
		padding: 0 20px;
		border: 0;
		border-radius: var(--radius-pill);
		background: rgba(var(--tint-rgb), 0.1);
		color: var(--fg-2);
		font: 600 14px var(--font-sans);
		cursor: pointer;
	}
	.cs-reset :global(svg) {
		font-size: 18px;
	}
	.cs-reset[aria-disabled='true'] {
		opacity: 0.45;
		cursor: default;
	}
	.cs-reset:focus-visible {
		outline: none;
		box-shadow: var(--shadow-focus);
	}
</style>
