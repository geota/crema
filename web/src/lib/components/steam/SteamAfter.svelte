<script lang="ts">
	/**
	 * `SteamAfter` — the minute after a recipe steamed (#856, design sections 9
	 * to 11), on the Done card or under the next step: what was steamed, the
	 * wand, and Top up 5 s. Once the DE1 holds the 5 s, Start steam is here: the
	 * foot is the recipe's.
	 */
	import { untrack } from 'svelte';
	import { SteamTopUp, type SteamStopRecord } from '#lib/core/crema-core.js';
	import { PressGuard } from '#lib/brew/press-guard.js';
	import { getSettingsStore } from '#lib/settings/index.js';
	import { secondsText } from '#lib/steam/copy.js';
	import { probeDone } from '#lib/steam/probe.js';
	import { getMilkProbeStore } from '#lib/steam/probe.svelte.js';

	let {
		topUp,
		lastStop,
		onTopUp,
		onStart,
		pageGuard,
		plain = false
	}: {
		topUp: SteamTopUp;
		/** The steam that just ended. */
		lastStop: SteamStopRecord | null;
		onTopUp: () => void;
		onStart: () => void;
		/** Brew's press guard: the tap that closes a sheet over Start steam isn't its own. */
		pageGuard: PressGuard;
		/** Only the wand and the button: the card around it says what was steamed. */
		plain?: boolean;
	} = $props();

	/** Start steam takes Top up's place: a second tap on that one starts nothing. */
	const guard = new PressGuard(undefined, untrack(() => pageGuard));
	const start = { id: 'topUp|start', starts: true, hand: false };
	$effect.pre(() => guard.shows(topUp === SteamTopUp.Set ? start : { id: 'topUp', starts: false }));

	/** What a milk probe made of it (#857). */
	const stopped = $derived(probeDone(getMilkProbeStore().done, lastStop?.steamingS ?? null, getSettingsStore().current.tempUnit));
</script>

{#if topUp === SteamTopUp.Set}
	<div class="sm-set">Set to 5 s</div>
	<div class="sm-sub">Wand back in the milk.</div>
	<div class="sm-btns"><button
			type="button"
			class="sm-btn"
			onpointerdown={(e) => guard.down(start, e)}
			onkeydown={(e) => guard.key(e, start)}
			onblur={guard.blur}
			onclick={(e) => {
				if (guard.take(e, start)) onStart();
			}}>Start steam</button></div>
{:else if plain}
	<div class="sm-sub">Wipe the wand. The DE1 purged it.</div>
	<div class="sm-btns"><button type="button" class="sm-btn" disabled={topUp !== SteamTopUp.Offered} onclick={onTopUp}>Top up 5 s</button></div>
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
