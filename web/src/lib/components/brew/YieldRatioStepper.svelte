<script lang="ts">
	/**
	 * `YieldRatioStepper` — the Yield card, ported from the design's
	 * `YieldRatioStepper` in `quick-controls-v2.jsx`. The label row carries
	 * the `g | 1:x` toggle (#662), which sets this cup's mode in the core:
	 * in grams the stepper is in g with the ratio as the superscript; in
	 * ratio the stepper is in 1:x with "= 37.2 g" (the core's grams) as the
	 * superscript. Switching keeps the number (the core's rule).
	 */
	import { YieldMode } from '#lib/core/crema-core.js';
	import QuickSplitLabel from './QuickSplitLabel.svelte';
	import type { BrewParamState } from './brew-params.svelte';
	import { quickControlBounds } from '#lib/core/bounds.js';
	import QuickStepper from './QuickStepper.svelte';
	import QuickChipRow from './QuickChipRow.svelte';
	import { phoneLayout } from '#lib/shell/phone.svelte.js';
	import { getSettingsStore, formatWeight } from '#lib/settings/index.js';
	import { formatRatio } from '#lib/utils/ratio.js';

	let {
		params,
		dotOn = false,
		onDot,
		seedTip = true
	}: {
		params: BrewParamState;
		/**
		 * Whether the weight target is on: the label dot is lit. A click
		 * flips it via {@link onDot}; off lasts until another profile is
		 * picked (the parent pushes `applyWeightTargetDisabled(true)` to the
		 * core, which turns it back on).
		 */
		dotOn?: boolean;
		/** Called when the user clicks the dot. The parent flips state. */
		onDot?: () => void;
		/** Name the default on hover. A recipe's own yield isn't in {@link params}. */
		seedTip?: boolean;
	} = $props();
	/** The steppers' ranges, from the core's table (F8). */
	const b = quickControlBounds();

	const p = $derived(params.current);
	const prefs = $derived(getSettingsStore().current);
	/** Live yield-to-dose ratio (`1:N`, one decimal — canonical formatter). */
	const ratio = $derived(formatRatio(p.dose, p.yield));
	/** How this cup holds its yield: grams, or dose × ratio (the core's). */
	const target = $derived(params.yieldTarget());
	const inRatio = $derived(target.mode === YieldMode.Ratio);
	/**
	 * Whether the live yield differs from the active profile / brew-default
	 * seed — drives the italics + copper tint on the value, and the
	 * tooltip ("Overriding default 36 g") on hover.
	 */
	const yieldOverridden = $derived(params.isOverridden('yield'));
	const yieldTip = $derived(seedTip ? `Overriding default ${formatWeight(params.seedOf('yield'), prefs.weightUnit)}` : undefined);
</script>

<div>
	<div class="qcs-label-row">
		<span class="qcs-label">
			{#if onDot}
				<button
					type="button"
					class="qcs-dot"
					class:on={dotOn}
					onclick={onDot}
					aria-pressed={dotOn}
					aria-label={dotOn
						? 'Yield target on (tap to turn off until you pick another profile)'
						: 'Yield target off (tap to turn on)'}
				></button>
			{/if}
			<QuickSplitLabel
				prefix="Yield"
				options={[
					{ id: YieldMode.Grams, label: 'g' },
					{ id: YieldMode.Ratio, label: '1:x' }
				]}
				value={target.mode}
				onChange={(m) => params.setYieldMode(m as YieldMode)}
			/>
		</span>
		<span class="qcs-sup">{inRatio ? `= ${formatWeight(p.yield, prefs.weightUnit)}` : ratio}</span>
	</div>
	{#if inRatio}
		<QuickStepper
			value={target.value}
			name="Ratio"
			min={Math.min(b.ratio.min, target.value)}
			max={Math.max(b.ratio.max, target.value)}
			step={b.ratio.step}
			fmt={(v) => `1:${v.toFixed(1)}`}
			onChange={(v) => params.setRatio(v)}
			overridden={yieldOverridden}
			overriddenTooltip={yieldTip}
		/>
		<div style="height:6px"></div>
		<QuickChipRow
			options={[1.5, 2, 2.5, 3]}
			value={target.value}
			name="Ratio"
			fmt={(v) => `1:${v}`}
			onChange={(v) => params.setRatio(v)}
		/>
	{:else}
		<QuickStepper
			value={p.yield}
			name="Yield"
			dimension="weight"
			min={Math.min(b.yieldG.min, p.yield)}
			max={Math.max(b.yieldG.max, p.yield)}
			step={b.yieldG.step}
			onChange={(v) => params.set('yield', v)}
			overridden={yieldOverridden}
			overriddenTooltip={yieldTip}
		/>
		<div style="height:6px"></div>
		<QuickChipRow
			options={phoneLayout.current ? [32, 36, 40, 45] : [28, 32, 36, 40, 45]}
			value={p.yield}
			name="Yield"
			dimension="weight"
			onChange={(v) => params.set('yield', v)}
		/>
	{/if}
</div>

<style>
	/* Inline dot indicator on the Yield label — same convention as the
	   ProfileEditor (PeNumber) and SegmentRow volume dot. Visible only
	   when the parent passes an `onDot` callback. */
	.qcs-dot {
		display: inline-block;
		width: 8px;
		height: 8px;
		margin-right: 6px;
		vertical-align: middle;
		border: 1px solid rgba(var(--tint-rgb), 0.35);
		border-radius: 50%;
		background: transparent;
		padding: 0;
		cursor: pointer;
		transition:
			background 0.12s,
			border-color 0.12s;
	}
	.qcs-dot.on {
		background: var(--copper-400);
		border-color: var(--copper-400);
	}
	.qcs-dot:hover {
		border-color: rgba(var(--copper-rgb), 0.6);
	}
</style>
