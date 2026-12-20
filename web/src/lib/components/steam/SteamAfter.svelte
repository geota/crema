<script lang="ts">
	/**
	 * `SteamAfter` — the minute after a recipe steamed (#856, design sections 9
	 * to 11), on the Done card or under the next step: what was steamed, the
	 * wand, and Top up 5 s. Once the DE1 holds the 5 s, Start steam is here: the
	 * foot is the recipe's.
	 */
	import { SteamTopUp, type SteamStopRecord } from '#lib/core/crema-core.js';
	import { getSettingsStore } from '#lib/settings/index.js';
	import { secondsText } from '#lib/steam/copy.js';
	import { probeDone } from '#lib/steam/probe.js';
	import { getMilkProbeStore } from '#lib/steam/probe.svelte.js';

	let {
		topUp,
		lastStop,
		onTopUp,
		onStart
	}: {
		topUp: SteamTopUp;
		/** The steam that just ended. */
		lastStop: SteamStopRecord | null;
		onTopUp: () => void;
		onStart: () => void;
	} = $props();

	/** What a milk probe made of it (#857). */
	const stopped = $derived(probeDone(getMilkProbeStore().done, lastStop?.steamingS ?? null, getSettingsStore().current.tempUnit));
</script>

{#if topUp === SteamTopUp.Set}
	<div class="sm-set">Set to 5 s</div>
	<div class="sm-sub">Wand back in the milk.</div>
	<div class="sm-btns"><button type="button" class="sm-btn" onclick={onStart}>Start steam</button></div>
{:else}
	<div class="sm-note strip" role="status">
		<span class="sm-note-t">{stopped?.title ?? (lastStop ? `Steamed ${secondsText(lastStop.steamingS)}` : 'Steamed')}</span>
		{#if stopped?.sub}<span class="sm-sub">{stopped.sub}</span>{/if}
		<button type="button" class="sm-btn is-small" disabled={topUp !== SteamTopUp.Offered} onclick={onTopUp}>Top up 5 s</button>
		<span class="sm-do">Wipe the wand. The DE1 purged it.</span>
	</div>
{/if}

<style>
	.strip {
		padding: 0;
		background: none;
	}
</style>
