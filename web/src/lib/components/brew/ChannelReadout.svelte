<script lang="ts">
	import type { Snippet } from 'svelte';
	import { longPress } from '#lib/a11y/long-press.js';
	import Icon from '#lib/icons/Icon.svelte';
	/**
	 * `ChannelReadout` — one telemetry-channel tile, ported from the design's
	 * `ChannelReadout` in `ds/web-components.jsx`. Reuses the `.crema-readout*`
	 * class names.
	 *
	 * Dual layout: primary (`label` / `value` / `color`) on the left with the
	 * Phosphor `icon` next to its label; secondary (`secondaryLabel` /
	 * `secondaryValue` / `secondaryColor`) on the right. Both values render at
	 * **the same font size** so they read as peers — the secondary is not
	 * "diminished UI", just another live reading the user can study.
	 *
	 * Wired to real data: the dashboard passes the latest pressure / flow /
	 * temp / weight value from `lib/state`.
	 */
	let {
		icon,
		label,
		value,
		unit,
		color,
		target,
		secondaryLabel,
		secondaryValue,
		secondaryUnit,
		secondaryColor,
		onclick,
		flash = false,
		labelExtra,
		note,
		line,
		onhold,
		dimmed = false
	}: {
		/** Phosphor icon name (e.g. 'gauge', 'drop', 'thermometer', 'scales'). */
		icon: string;
		/** Primary metric name — PRESSURE / FLOW / HEAD / WEIGHT. */
		label: string;
		/** The formatted primary value (a placeholder dash when idle). */
		value: string;
		/** Unit shown after the primary value. */
		unit: string;
		/** Primary hue — a `--tel-*` token. */
		color: string;
		/** Optional target line shown below the primary value. */
		target?: string;
		/** Secondary metric name — e.g. RESISTANCE / VOLUME / MIX / FLOW. */
		secondaryLabel?: string;
		/** Secondary value (already formatted). */
		secondaryValue?: string;
		/** Secondary unit shown after its value. */
		secondaryUnit?: string;
		/** Secondary hue — a `--tel-*-2` token. */
		secondaryColor?: string;
		/** Optional tap action — makes the whole tile a button (the weight
		 *  card taps to tare, issue #37). */
		onclick?: () => void;
		/** Brief copper pulse after the tap action fired (the tare flash). */
		flash?: boolean;
		/** Something at the end of the label row (the flow calibration chip). */
		labelExtra?: Snippet;
		/**
		 * A line under the value in place of the target (Brew's weight tile
		 * with two scales, #666: "Skale II · weighing…", "↻ now the cup").
		 */
		note?: string | null;
		/** That line as markup, in place of `note` and the target (the vessel line, #670). */
		line?: Snippet;
		/** A long press or right click on the tile (the container picker, #670). */
		onhold?: () => void;
		/** The value isn't live: greyed (a lifted vessel's). */
		dimmed?: boolean;
	} = $props();

	const hasSecondary = $derived(secondaryLabel != null && secondaryValue != null);
	const tappable = $derived(onclick != null);

	// One attachment while the tile has a hold: a reading can bring a new callback
	// mid-press, and attaching again would lose the hold and let its click tare.
	const holds = $derived(onhold !== undefined);
	const hold = longPress(() => onhold?.());
</script>

<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
<!-- role="button" + tabindex are set together, only when tappable — the
     static analyser can't see the conditional pairing. -->
<div
	class="crema-readout"
	class:has-secondary={hasSecondary}
	class:is-tappable={tappable}
	class:is-flash={flash}
	role={tappable ? 'button' : undefined}
	tabindex={tappable ? 0 : undefined}
	{onclick}
	{@attach holds && hold}
	onkeydown={(e) => {
		if (tappable && (e.key === 'Enter' || e.key === ' ')) {
			e.preventDefault();
			onclick?.();
		}
	}}
>
	<div class="crema-readout-side crema-readout-primary">
		<div class="crema-readout-head">
			<Icon
				cls={'ph-duotone ph-' + icon}
				style="font-size:14px;color:{color}"
				aria-hidden="true"
			 />
			<span class="crema-readout-label" style="color:{color}">{label}</span>
			{#if labelExtra}<span class="crema-readout-extra">{@render labelExtra()}</span>{/if}
		</div>
		<div class="crema-readout-val">
			<span class="crema-readout-num" style="color:{dimmed ? 'var(--fg-3)' : color}">{value}</span>
			<span class="crema-readout-unit">{unit}</span>
		</div>
		{#if line}
			<div class="crema-readout-target">{@render line()}</div>
		{:else if note}
			<div class="crema-readout-target">{note}</div>
		{:else if target != null}
			<div class="crema-readout-target">target {target} {unit}</div>
		{/if}
	</div>
	{#if hasSecondary}
		<div class="crema-readout-side crema-readout-secondary">
			<div class="crema-readout-head crema-readout-head-right">
				<span class="crema-readout-label" style="color:{secondaryColor}"
					>{secondaryLabel}</span
				>
			</div>
			<div class="crema-readout-val crema-readout-val-right">
				<span class="crema-readout-num" style="color:{secondaryColor}"
					>{secondaryValue}</span
				>
				<span class="crema-readout-unit">{secondaryUnit ?? ''}</span>
			</div>
		</div>
	{/if}
</div>

<style>
	.crema-readout-extra {
		min-width: 0;
		margin-left: auto;
	}
	.crema-readout.has-secondary {
		display: grid;
		grid-template-columns: 1fr 1fr;
		column-gap: 12px;
		align-items: start;
	}
	.crema-readout.is-tappable {
		cursor: pointer;
		transition: box-shadow 120ms ease;
	}
	.crema-readout.is-tappable:focus-visible {
		outline: 2px solid var(--copper, #b87333);
		outline-offset: 2px;
	}
	/* The tare pulse — a brief copper ring, the scale page's tare-flash. */
	.crema-readout.is-flash {
		box-shadow: 0 0 0 2px var(--copper, #b87333) inset;
	}
	.crema-readout-val-right {
		justify-content: flex-end;
	}
	.crema-readout-head-right {
		justify-content: flex-end;
	}
</style>
