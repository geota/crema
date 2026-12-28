<script lang="ts">
	import type { Snippet } from 'svelte';
	import WarningIcon from 'phosphor-svelte/lib/WarningIcon';
	import type { PourWords } from '#lib/brew/water-pour.js';
	import BetaChip from '#lib/components/shared/BetaChip.svelte';
	import Icon from '#lib/icons/Icon.svelte';
	/**
	 * `ModeCard` — the Phase card's stand-in while a service mode runs.
	 *
	 * Steam / hot water / flush run no profile, so `PhaseIndicatorCard` has
	 * nothing to say while one is active: it sits on "Ready" above a "No profile"
	 * row for the whole session. Handing the slot to the mode costs no vertical
	 * space, which is the point — this replaces a header banner
	 * (`ModeHeadStatus`) that pushed the whole main grid down. On the Android
	 * tablet the same banner cost the chart nearly half its height on a 600dp
	 * display; the web layout is roomier but the trade was the same one, paying
	 * layout to repeat what the screen already showed (geota/crema#57).
	 *
	 * Built from the `MaxStopConditionsCard` row idiom — channel-coloured glyph,
	 * label, `live / target unit` readout, full-width bar — because that card
	 * sits directly above this one in the left column and the two should read as
	 * a pair. It deliberately does NOT repeat the mode name and clock (the
	 * extraction timer carries those), nor the live temperature (the temperature
	 * channel promotes it during a mode): progress against the firmware timeout
	 * is the one thing that had nowhere else to go.
	 */

	let {
		label,
		icon,
		color,
		elapsedSec,
		targetSec,
		pct,
		targetValue,
		targetUnit,
		alpha = false,
		live,
		cue,
		pour = null,
		children
	}: {
		/** Mode noun — "Steam" | "Hot water" | "Flush", matching the foot chips. */
		label: string;
		/** Phosphor icon name without the `ph-` prefix. */
		icon: string;
		/** Mode colour (CSS value) for the glyph and the bar fill. */
		color: string;
		/** Live elapsed seconds in the mode. */
		elapsedSec: number;
		/** The firmware timeout this mode runs against, seconds; null when it isn't known. */
		targetSec: number | null;
		/** Progress 0–100 toward [targetSec]. */
		pct: number;
		/** The mode's configured target, already in display units. */
		targetValue?: string;
		/** Unit suffix for [targetValue], e.g. `°C`, `ml`. */
		targetUnit?: string;
		/** An "Alpha" chip on the card's head (a milk probe, #857). */
		alpha?: boolean;
		/** In place of the seconds: what is read now, and where it stops. */
		live?: { now: string; to: string | null };
		/** In place of the label, and louder: "Stop now". */
		cue?: string;
		/** The hot water poured, in place of the seconds, which go under the bar. */
		pour?: PourWords | null;
		/** Under the bar, in place of the target (steam's lines and buttons, #848). */
		children?: Snippet;
	} = $props();
</script>

<div class="crema-target crema-stopcond">
	<div class="crema-stopcond-head"><span class="t-eyebrow">Mode</span>{#if alpha}<BetaChip label="Alpha" small />{/if}</div>
	<div class="crema-stopcond-row">
		<div class={['crema-stopcond-top', { 'is-pour': pour }]}>
			<span class="crema-stopcond-label">
				<Icon cls={'ph ph-' + icon} style="color:{color}" aria-hidden="true" />
				{#if cue}<b class="cue">{cue}</b>{:else}{label}{/if}
			</span>
			<span class={['crema-stopcond-val', { big: live || pour }]}>
				{#if pour}{#if pour.about}about{' '}{/if}<span class="crema-stopcond-live">{pour.value}</span>{#if pour.unit}{' '}{pour.unit}{/if}{#if pour.of}{' '}{pour.of}{/if}{:else if live}<span class="crema-stopcond-live">{live.now}</span>{#if live.to}{' '}→ {live.to}{/if}{:else}<span class="crema-stopcond-live">{elapsedSec.toFixed(1)}</span>
				{#if targetSec !== null}/ {targetSec.toFixed(0)}{/if}<em>s</em>{/if}
			</span>
		</div>
		<div class="crema-stopcond-bar">
			<span style="width:{Math.min(100, pct)}%; background:{color}"></span>
		</div>
	</div>
	{#if pour}
		{#if pour.side}<div class="crema-stopcond-top mode-target"><span class="crema-stopcond-val">{pour.side}</span></div>{/if}
		{#if pour.status}<div class="sm-sub status"><WarningIcon aria-hidden="true" /><span>{pour.status}</span></div>{/if}
		<div class="sr-only" role="status">{pour.status ?? ''}</div>
	{:else if children}
		{@render children()}
	{:else}
	<!-- The mode's configured target, unlabelled and right-aligned under the
	     live value it is the ceiling for. "Target" spelled out earned nothing:
	     the number sits directly beneath `elapsed / total` in a card headed by
	     the mode, which is all the context it needs. -->
	<div class="crema-stopcond-top mode-target">
		<span class="crema-stopcond-val">{targetValue}<em>{targetUnit}</em></span>
	</div>
	{/if}
</div>

<style>
	.crema-stopcond-head {
		display: flex;
		align-items: center;
		justify-content: space-between;
	}
	.cue {
		font: 600 21px/1.2 var(--font-sans);
		color: var(--fg-1);
	}
	.big {
		font-size: 19px;
		white-space: nowrap;
		color: var(--fg-1);
	}
	.status {
		display: flex;
		gap: 8px;
		margin-top: 6px;
		color: var(--warning);
	}
	.status > :global(svg) {
		flex: none;
		margin-top: 2px;
		font-size: 15px;
	}
	/* In a narrow column the amount goes under the label. */
	.is-pour {
		flex-wrap: wrap;
	}
	.is-pour .crema-stopcond-label {
		white-space: nowrap;
	}
	.is-pour .big {
		margin-left: auto;
	}
	/* `.crema-stopcond-top` is `space-between` for its label/value pair; with
	   the label gone the lone value would sit left. */
	.mode-target {
		justify-content: flex-end;
	}
</style>
