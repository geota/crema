<script lang="ts">
	/**
	 * `SteamStepCard` — a recipe's Steam step on the runner's step card, before
	 * it steams (#856, design sections 6, 7 and 11): the milk to pour, the time
	 * set for it, or why none is, then the wand. The foot's Start steam, or the
	 * group head, starts it.
	 */
	import CheckIcon from 'phosphor-svelte/lib/CheckIcon';
	import WarningIcon from 'phosphor-svelte/lib/WarningIcon';
	import BetaChip from '#lib/components/shared/BetaChip.svelte';
	import { getSettingsStore } from '#lib/settings/index.js';
	import type { StepCard } from '#lib/steam/copy.js';
	import { backstopText, milkTemp } from '#lib/steam/probe.js';
	import { getMilkProbeStore } from '#lib/steam/probe.svelte.js';

	let {
		card,
		poured,
		groupHead,
		onCalibrate
	}: {
		card: StepCard;
		/** How much of the recipe's milk is in the jug, 0 to 1. */
		poured: number;
		/** This DE1 starts steam only at its group head. */
		groupHead: boolean;
		onCalibrate: () => void;
	} = $props();

	const probe = getMilkProbeStore();
	const temp = $derived(getSettingsStore().current.tempUnit);
	/** The milk probe, when it stops this step's steam (#857): the core leaves it out of a step for a time. */
	const stops = $derived(probe.stopsNext && card.kind !== 'weigh' ? probe.view : null);
</script>

<div class="sm-set">
	{#if card.kind === 'set'}<CheckIcon class="sm-ok" aria-hidden="true" />{:else if card.kind === 'notSet'}<WarningIcon class="sm-no" aria-hidden="true" />{/if}<span>{stops && card.kind !== 'notSet' ? `Steam stops at ${milkTemp(stops.targetC, temp)}` : card.title}</span>
</div>
{#if card.kind === 'weigh'}
	{@const pct = Math.round(Math.min(1, Math.max(0, poured)) * 100)}
	<div class="crema-stopcond-bar pour" role="progressbar" aria-label="Milk in the jug" aria-valuemin={0} aria-valuemax={100} aria-valuenow={pct}>
		<span style="width:{pct}%;background:var(--tel-weight)"></span>
	</div>
{/if}
{#if card.sub}
	<div class="sm-sub">{card.sub}{#if card.calibrate}{' '}<button type="button" class="sm-link" onclick={onCalibrate}>Calibrate</button>{/if}</div>
{/if}
{#if stops}
	<div class="sm-sub">
		Milk {milkTemp(stops.milkC, temp)} · {card.kind === 'notSet' ? `the probe stops it at ${milkTemp(stops.targetC, temp)}` : backstopText(stops).toLowerCase()} <BetaChip label="Alpha" small />
	</div>
{/if}
{#if card.ready}<div class="sm-do">{groupHead ? 'Press Steam on the group head.' : 'Wand in the milk, then start steam.'}</div>{/if}

<style>
	.pour {
		margin: 4px 0;
	}
</style>
