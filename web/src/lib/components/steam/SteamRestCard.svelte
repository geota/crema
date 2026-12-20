<script lang="ts">
	/**
	 * `SteamRestCard` — steam on Brew at rest (#848, design sections 1 and 3):
	 * for a minute after a steam, what was steamed, the wand and Top up 5 s;
	 * else the last milk weigh, "Steam set · 34 s" or "Steam time not set" and
	 * why. A milk probe adds what it read, and where it stops the next one (#857).
	 */
	import CheckIcon from 'phosphor-svelte/lib/CheckIcon';
	import WarningIcon from 'phosphor-svelte/lib/WarningIcon';
	import { SteamTopUp, type SteamMilkView, type SteamStopRecord } from '#lib/core/crema-core.js';
	import BetaChip from '#lib/components/shared/BetaChip.svelte';
	import { getSettingsStore, type WeightUnit } from '#lib/settings/index.js';
	import { milkText, noteText, secondsText } from '#lib/steam/copy.js';
	import { jugName } from '#lib/steam/jug.js';
	import { backstopText, milkTemp, probeDone } from '#lib/steam/probe.js';
	import { getMilkProbeStore } from '#lib/steam/probe.svelte.js';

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
	const probe = getMilkProbeStore();
	const temp = $derived(getSettingsStore().current.tempUnit);
	/** What the probe made of the steam just ended. */
	const stopped = $derived(view.topUp ? probeDone(probe.done, lastStop?.steamingS ?? null, temp) : null);
	/** The probe, when it stops the steam this milk is for. */
	const planned = $derived(text && !text.reason && probe.stopsNext ? probe.view : null);
	const title = $derived(stopped?.title ?? (lastStop ? `Steamed ${secondsText(lastStop.steamingS)}` : 'Steamed'));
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
				<span class="sm-note-t">{title}</span>
				{#if stopped?.sub}<span class="sm-sub">{stopped.sub}</span>{:else if milk && !stopped}<span class="sm-note-m">{milk}</span>{/if}
				<button type="button" class="sm-btn is-small" disabled={view.topUp !== SteamTopUp.Offered} onclick={onTopUp}>Top up 5 s</button>
				<span class="sm-do">Wipe the wand. The DE1 purged it.</span>
			{:else if text}
				{@render icon()}
				<span class="sm-note-t">{planned ? `Steam stops at ${milkTemp(planned.targetC, temp)}` : text.title}</span>
				<span class="sm-note-m">{planned ? `milk ${milkTemp(planned.milkC, temp)}` : milk}</span>
				{#if planned}<span class="sm-sub">{milk} · {backstopText(planned).toLowerCase()} <BetaChip label="Alpha" small /></span>{/if}
				{#if text.reason}<span class="sm-sub">{@render reason()}</span>{/if}
			{/if}
		</section>
	{:else}
		<div class="crema-target crema-stopcond" role="status">
			<div class="sm-head"><span class="t-eyebrow">Steam</span>{#if planned}<BetaChip label="Alpha" small />{/if}</div>
			{#if view.topUp === SteamTopUp.Set}
				<div class="sm-set">Set to 5 s</div>
				<div class="sm-sub">Wand back in the milk · press Steam</div>
			{:else if view.topUp}
				<div class={['sm-set', { tight: stopped }]}>{title}</div>
				{#if stopped?.sub}<div class="sm-sub">{stopped.sub}</div>
				{:else if stopped}<div class="sm-sub">{[lastStop && `${secondsText(lastStop.steamingS)} of steam`, milk].filter(Boolean).join(' · ')}</div>
				{:else if milk}<div class="sm-sub">{milk}</div>{/if}
				<div class="sm-do">Wipe the wand. The DE1 purged it.</div>
				<div class="sm-btns">
					<button type="button" class="sm-btn" disabled={view.topUp !== SteamTopUp.Offered} onclick={onTopUp}>Top up 5 s</button>
				</div>
			{:else if text}
				<div class="sm-set">{@render icon()}<span>{planned ? `Steam stops at ${milkTemp(planned.targetC, temp)}` : text.title}</span></div>
				{#if text.reason}
					<div class="sm-sub">{@render reason()}</div>
				{:else if planned}
					<div class="sm-sub">Milk {milkTemp(planned.milkC, temp)} · {milk}</div>
					<div class="sm-sub">{backstopText(planned)}</div>
				{:else}
					<div class="sm-sub">{milk}{jug ? ` in ${jug}` : ''}</div>
				{/if}
			{/if}
		</div>
	{/if}
{/if}

<style>
	.sm-head {
		display: flex;
		align-items: center;
		justify-content: space-between;
	}
	.tight {
		font-size: 17px;
	}
</style>
