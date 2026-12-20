<script lang="ts">
	/**
	 * `SteamRestCard` — steam on Brew at rest (#848, design sections 1 and 3):
	 * for a minute after a steam, what was steamed, the wand and Top up 5 s;
	 * else the last milk weigh, "Steam set · 34 s" or "Steam time not set" and
	 * why. Draws nothing when {@link steamAtRest} is false.
	 */
	import CheckIcon from 'phosphor-svelte/lib/CheckIcon';
	import WarningIcon from 'phosphor-svelte/lib/WarningIcon';
	import { SteamTopUp, type SteamMilkView, type SteamStopRecord } from '#lib/core/crema-core.js';
	import type { WeightUnit } from '#lib/settings/index.js';
	import { milkText, noteText, secondsText } from '#lib/steam/copy.js';
	import { jugName } from '#lib/steam/jug.js';

	let {
		view,
		lastStop,
		unit,
		phone = false,
		onTopUp,
		onCalibrate
	}: {
		view: SteamMilkView;
		/** The steam that just ended. */
		lastStop: SteamStopRecord | null;
		unit: WeightUnit;
		phone?: boolean;
		onTopUp: () => void;
		onCalibrate: () => void;
	} = $props();

	const note = $derived(view.note);
	const jug = $derived(jugName(note?.containerId));
	const text = $derived(note ? noteText(note, jug, view.flowMlS, unit) : null);
	const milk = $derived(
		view.topUp
			? lastStop?.milkG == null
				? null
				: `${milkText(lastStop.milkG, unit)} milk`
			: note
				? `${milkText(note.milkG, unit)} milk`
				: null
	);
</script>

{#snippet icon()}
	{#if text && !text.reason}<CheckIcon class="sm-ok" aria-hidden="true" />{:else}<WarningIcon class="sm-no" aria-hidden="true" />{/if}
{/snippet}
{#snippet reason()}
	{text?.reason}{#if text?.calibrate}{' · '}<button type="button" class="sm-link" onclick={onCalibrate}>Calibrate</button>{/if}
{/snippet}

{#if view.topUp || text}
	{#if phone}
		<section class="sm-note" role="status">
			{#if view.topUp === SteamTopUp.Set}
				<span class="sm-note-t">Set to 5 s</span>
				<span class="sm-note-m">Wand back in the milk · press Steam</span>
			{:else if view.topUp}
				<span class="sm-note-t">{lastStop ? `Steamed ${secondsText(lastStop.steamingS)}` : 'Steamed'}</span>
				{#if milk}<span class="sm-note-m">{milk}</span>{/if}
				<button type="button" class="sm-btn is-small" disabled={view.topUp !== SteamTopUp.Offered} onclick={onTopUp}>Top up 5 s</button>
				<span class="sm-do">Wipe the wand. The DE1 purged it.</span>
			{:else if text}
				{@render icon()}
				<span class="sm-note-t">{text.title}</span>
				<span class="sm-note-m">{milk}</span>
				{#if text.reason}<span class="sm-sub">{@render reason()}</span>{/if}
			{/if}
		</section>
	{:else}
		<div class="crema-target crema-stopcond" role="status">
			<div class="sm-head"><span class="t-eyebrow">Steam</span></div>
			{#if view.topUp === SteamTopUp.Set}
				<div class="sm-set">Set to 5 s</div>
				<div class="sm-sub">Wand back in the milk · press Steam</div>
			{:else if view.topUp}
				<div class="sm-set">{lastStop ? `Steamed ${secondsText(lastStop.steamingS)}` : 'Steamed'}</div>
				{#if milk}<div class="sm-sub">{milk}</div>{/if}
				<div class="sm-do">Wipe the wand. The DE1 purged it.</div>
				<div class="sm-btns">
					<button type="button" class="sm-btn" disabled={view.topUp !== SteamTopUp.Offered} onclick={onTopUp}>Top up 5 s</button>
				</div>
			{:else if text}
				<div class="sm-set">{@render icon()}<span>{text.title}</span></div>
				{#if text.reason}
					<div class="sm-sub">{@render reason()}</div>
				{:else}
					<div class="sm-sub">{milk}{jug ? ` in ${jug}` : ''}</div>
				{/if}
			{/if}
		</div>
	{/if}
{/if}
