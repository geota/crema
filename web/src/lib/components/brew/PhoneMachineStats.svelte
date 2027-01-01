<script lang="ts">
	/**
	 * `PhoneMachineStats` — the compact group / steam / tank / scale row on the
	 * phone Brew screen (Android `MStat`). A tile's glyph turns green when that
	 * part is ready; the Scale tile tares when `onTare` is set.
	 */
	import CloudIcon from 'phosphor-svelte/lib/CloudIcon';
	import DropHalfIcon from 'phosphor-svelte/lib/DropHalfIcon';
	import ScalesIcon from 'phosphor-svelte/lib/ScalesIcon';
	import ThermometerIcon from 'phosphor-svelte/lib/ThermometerIcon';
	import { longPress } from '#lib/a11y/long-press.js';
	import VesselChip from '#lib/components/containers/VesselChip.svelte';
	import type { VesselReadout } from '#lib/scale/vessel.js';

	type Stat = { value: string; ok: boolean };

	let {
		group,
		steam,
		tank,
		scale,
		onTare,
		tarePulse = false,
		scaleLabel = 'Scale',
		scaleNote = null,
		vessel = null,
		onChip,
		onHold
	}: {
		group: Stat;
		steam: Stat;
		tank: Stat;
		scale: Stat;
		/** Tap-to-tare: set only while a scale is connected and no shot pulls. */
		onTare?: () => void;
		tarePulse?: boolean;
		/** The scale tile's label: "Dose" or "Cup" with a dose scale (#666). */
		scaleLabel?: string;
		/** A small line under the scale tile's value ("weighing…"), or null. */
		scaleNote?: string | null;
		/** The vessel on that scale (#670): its chip takes the line's place. */
		vessel?: VesselReadout | null;
		onChip?: () => void;
		/** A long press on the scale tile: the container picker. */
		onHold?: () => void;
	} = $props();

	// One attachment while the tile has a hold: a reading can bring a new callback
	// mid-press, and attaching again would lose the hold and let its click tare.
	const holds = $derived(onHold !== undefined);
	const hold = longPress(() => onHold?.());
</script>

{#snippet tile(label: string, Icon: typeof CloudIcon, stat: Stat, note: string | null = null)}
	<span class="pmstat-l">{label}</span>
	<span class="pmstat-v">
		<span class={['pmstat-i', { 'is-ok': stat.ok }]}><Icon aria-hidden="true" /></span>
		<span>{stat.value}</span>
	</span>
	{#if note}<span class="pmstat-n">{note}</span>{/if}
{/snippet}

<div class="pmstats">
	<div class="pmstat">{@render tile('Group', ThermometerIcon, group)}</div>
	<div class="pmstat">{@render tile('Steam', CloudIcon, steam)}</div>
	<div class="pmstat">{@render tile('Tank', DropHalfIcon, tank)}</div>
	<div class={['pmstat-scale', { 'is-pulse': tarePulse }]}>
	{#if onTare}
		<button
			type="button"
			class="pmstat"
			{@attach holds && hold}
			aria-label="Tare {scaleLabel === 'Dose' ? 'dose scale' : 'scale'}, {scale.value}"
			onclick={onTare}
		>
			{@render tile(scaleLabel, ScalesIcon, scale, vessel ? null : scaleNote)}
		</button>
	{:else}
		<div class="pmstat" {@attach holds && hold}>{@render tile(scaleLabel, ScalesIcon, scale, vessel ? null : scaleNote)}</div>
	{/if}
	{#if vessel}<div class="pmstat-chip"><VesselChip {vessel} onTap={onChip} /></div>{/if}
	</div>
</div>

<style>
	.pmstat-n {
		max-width: 100%;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
		font-size: 10px;
		color: var(--fg-3);
	}
	.pmstats {
		display: grid;
		grid-template-columns: repeat(4, minmax(0, 1fr));
		gap: 8px;
	}
	.pmstat {
		display: flex;
		flex-direction: column;
		align-items: center;
		justify-content: center;
		gap: 3px;
		min-width: 0;
		min-height: 44px;
		padding: 8px 2px;
		border: 0;
		border-radius: 11px;
		background: var(--bg-surface);
		font: inherit;
		transition: box-shadow var(--dur-1) var(--ease);
	}
	button.pmstat {
		cursor: pointer;
	}
	button.pmstat:focus-visible {
		outline: none;
		box-shadow: var(--shadow-focus);
	}
	/* The scale's cell: its tile, and the vessel chip under it. */
	.pmstat-scale {
		display: flex;
		flex-direction: column;
		min-width: 0;
		border-radius: 11px;
		background: var(--bg-surface);
	}
	.pmstat-scale .pmstat {
		flex: 1;
		width: 100%;
	}
	.pmstat-chip {
		display: flex;
		justify-content: center;
		min-width: 0;
		padding: 0 4px 7px;
	}
	.pmstat-chip :global(.vchip) {
		padding: 2px 7px;
		overflow: hidden;
		font-size: 10px;
	}
	.pmstat-scale.is-pulse {
		box-shadow: inset 0 0 0 1.5px var(--copper-500);
	}
	.pmstat-l {
		font-family: var(--font-sans);
		font-size: 8.5px;
		font-weight: 600;
		letter-spacing: 0.07em;
		text-transform: uppercase;
		color: var(--fg-3);
	}
	/* In large text the glyph goes above the value. */
	.pmstat-v {
		display: inline-flex;
		flex-wrap: wrap;
		align-items: center;
		justify-content: center;
		gap: 5px;
		min-width: 0;
		font-family: var(--font-mono);
		font-size: clamp(11px, 3.2vw, 12.5px);
		font-variant-numeric: tabular-nums;
		font-weight: 500;
		white-space: nowrap;
		color: var(--fg-1);
	}
	.pmstat-i {
		display: inline-flex;
		font-size: 15px;
		color: var(--fg-3);
	}
	.pmstat-i.is-ok {
		color: var(--success);
	}
	@media (max-width: 359px) {
		.pmstat-v {
			gap: 2px;
		}
		.pmstat-i {
			font-size: 13px;
		}
	}
</style>
