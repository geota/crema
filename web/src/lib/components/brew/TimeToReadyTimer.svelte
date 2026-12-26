<script lang="ts">
	/**
	 * `TimeToReadyTimer` — the timer card while the DE1 heats after a wake
	 * (#671), in the `ExtractionTimer` slot: the core's eyebrow ("Heating ·
	 * ready in"), its readout ("3:12", a second at a time; the temperatures
	 * with no estimate), a 4 px bar, and after Ready "Warmed up in m:ss" or "Group still
	 * warming · 78° → 88°" (#1486).
	 * Android's `TimeToReadyCard`; the words are the core's
	 * (`time_to_ready_copy`).
	 */
	import type { TimeToReadyView } from '#lib/core/crema-core.js';
	import { ttrBar, ttrTemps, ttrWarmed } from '#lib/brew/time-to-ready.js';
	import { ttrTicker } from '#lib/brew/ttr-ticker.svelte.js';
	import type { TempUnit } from '#lib/settings/store.svelte.js';

	let {
		view,
		fromWallMs,
		tempUnit
	}: {
		view: TimeToReadyView;
		/** When `view` came, wall clock. */
		fromWallMs: number | null;
		tempUnit: TempUnit;
	} = $props();

	const ticker = ttrTicker(
		() => view,
		() => fromWallMs
	);
	const copy = $derived(ticker.current?.copy);
	const readout = $derived(copy?.value || (copy?.showTemps ? (ttrTemps(view, tempUnit) ?? '') : ''));
	const bar = $derived(ttrBar(view));
	const warmed = $derived(copy ? ttrWarmed(view, copy, tempUnit) : '');
</script>

<div class="crema-timer ttr" data-testid="ttr-timer">
	<div class="crema-timer-step">{copy?.eyebrow}</div>
	{#if copy?.hasEta}
		<!-- A screen reader gets the coarse words, and none of the ticking. -->
		<div class="crema-timer-val ttr-val" role="timer" aria-label={copy.foot}>{readout}</div>
	{:else if readout}
		<div class="crema-timer-val ttr-val">{readout}</div>
	{/if}
	{#if warmed}
		<div class="ttr-warmed">{warmed}</div>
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
		text-align: center;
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
