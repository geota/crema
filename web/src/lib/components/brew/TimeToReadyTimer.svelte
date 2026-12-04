<script lang="ts">
	/**
	 * `TimeToReadyTimer` — the timer card while the DE1 heats after a wake
	 * (#671), in the `ExtractionTimer` slot: the core's eyebrow ("Heating ·
	 * ready in"), its readout ("~4 min", "1:45"; the temperatures with no
	 * estimate), a 4 px bar, and "Warmed up in m:ss" for a minute after Ready.
	 * Android's `TimeToReadyCard`; the words are the core's
	 * (`time_to_ready_copy`).
	 */
	import type { TimeToReadyView, TtrCopy } from '#lib/core/crema-core.js';
	import { ttrBar, ttrTemps } from '#lib/brew/time-to-ready.js';
	import type { TempUnit } from '#lib/settings/store.svelte.js';

	let {
		view,
		copy,
		tempUnit
	}: {
		view: TimeToReadyView;
		copy: TtrCopy;
		tempUnit: TempUnit;
	} = $props();

	const readout = $derived(copy.value || (copy.showTemps ? (ttrTemps(view, tempUnit) ?? '') : ''));
	const bar = $derived(ttrBar(view));
</script>

<div class="crema-timer ttr" data-testid="ttr-timer">
	<div class="crema-timer-step">{copy.eyebrow}</div>
	{#if readout}
		<div class="crema-timer-val ttr-val">{readout}</div>
	{/if}
	{#if copy.warmed}
		<div class="ttr-warmed">{copy.warmed}</div>
	{:else if bar != null}
		<div class="ttr-bar" role="progressbar" aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(bar * 100)} aria-label="Warm-up">
			<span style:width="{bar * 100}%"></span>
		</div>
	{/if}
</div>

<style>
	.ttr-val {
		font-size: 48px;
	}
	.ttr-warmed {
		font-family: var(--font-sans);
		font-size: 12px;
		color: var(--fg-3);
	}
	.ttr-bar {
		width: 100%;
		height: 4px;
		margin-top: 8px;
		overflow: hidden;
		border-radius: 999px;
		background: var(--bg-page);
	}
	.ttr-bar span {
		display: block;
		height: 100%;
		border-radius: 999px;
		background: var(--warning);
	}
</style>
