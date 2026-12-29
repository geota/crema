<script lang="ts">
	/**
	 * `CupSheet` — a recipe's milk for this cup (#1494), opened from its step's
	 * row: Quick Controls' own stepper, with this cup's values only, in the
	 * app's sheet, a dialog on a wide page. It opens only while the value can
	 * still change, never over a Stop (`BrewDashboard`).
	 */
	import ArrowCounterClockwiseIcon from 'phosphor-svelte/lib/ArrowCounterClockwiseIcon';
	import PhoneSheet from '#lib/shell/PhoneSheet.svelte';
	import { phoneLayout } from '#lib/shell/phone.svelte.js';
	import type { CupSteam } from '#lib/steam/cup-steam.js';
	import type { BrewParamState } from '../brew-params.svelte';
	import SteamStepper from '../SteamStepper.svelte';

	let {
		open,
		steam,
		steamParams,
		resets,
		onReset,
		onClose
	}: {
		open: boolean;
		/** The Steam step the milk is of. */
		steam: CupSteam | null;
		/** Quick Controls' values: read here, never written. */
		steamParams: BrewParamState;
		/** This cup has its own value here. */
		resets: boolean;
		/** Back to the recipe's. */
		onReset: () => void;
		onClose: () => void;
	} = $props();

	const title = $derived(steam?.detail.milkG == null ? 'Steam time' : 'Steam milk');
</script>

<PhoneSheet {open} {onClose} {title} subtitle="For this cup only." dialog={!phoneLayout.current}>
	{#if steam}
		<SteamStepper params={steamParams} cup={steam} cupOnly />
	{/if}
	{#snippet foot()}
		<button type="button" class="cs-reset" aria-disabled={!resets} onclick={() => resets && onReset()}>
			<ArrowCounterClockwiseIcon aria-hidden="true" /> Reset
		</button>
	{/snippet}
</PhoneSheet>

<style>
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
