<script lang="ts">
	/**
	 * `SteamProbeLine` — under the Steam card's stepper while a milk probe reads
	 * (#857 design sections 2 and 6): the milk's temperature, and what stops the
	 * next steam. Change shows the other number: the steam time behind a Stop
	 * at, or the temperature where Crema only says when.
	 */
	import BetaChip from '#lib/components/shared/BetaChip.svelte';
	import { MilkProbeStatus } from '#lib/core/crema-core.js';
	import { getSettingsStore } from '#lib/settings/index.js';
	import { milkText, secondsText, tempText } from '#lib/steam/copy.js';
	import { milkTemp, probeName } from '#lib/steam/probe.js';
	import { getMilkProbeStore } from '#lib/steam/probe.svelte.js';
	import { getSteamMilkStore } from '#lib/steam/store.svelte.js';

	let {
		what,
		changing,
		onChange
	}: {
		/** Say what stops the steam too: not under Flow or Temp. */
		what: boolean;
		/** The stepper shows the other number now. */
		changing: boolean;
		onChange: () => void;
	} = $props();

	const probe = getMilkProbeStore();
	const steam = getSteamMilkStore();
	const prefs = $derived(getSettingsStore().current);
	const view = $derived(probe.view);
	const timer = $derived(view?.timerS == null ? null : secondsText(view.timerS));
	/** The milk the timer was worked out from. */
	const milk = $derived(view?.timerFromMilk && steam.view?.appliedMilkG != null ? `${milkText(steam.view.appliedMilkG, prefs.weightUnit)} milk` : null);
</script>

{#snippet change()}
	<button type="button" class="sm-link" onclick={onChange}>{changing ? 'Done' : 'Change'}</button>
{/snippet}

{#if view}
	<div class="line"><b>Milk {milkTemp(view.milkC, prefs.tempUnit)}</b><span>{probeName(view.source)}</span><BetaChip label="Alpha" small /></div>
	{#if what}
		{#if !probe.allowed}
			<div class="sub">The probe only shows the temperature. The timer stops steam.</div>
		{:else if probe.cueOnly}
			<div class="sub">{milk ? `Timer set for ${milk}. ` : ''}Crema says “Stop now” at {tempText(probe.stopAtC, prefs.tempUnit)}. {@render change()}</div>
		{:else if view.status === MilkProbeStatus.ProbeHot}
			<div class="sub warn">Put the probe in cold milk first. Until then steam stops on the timer{timer ? `, at ${timer}` : ''}.</div>
		{:else}
			<div class="sub">
				Backstop: the timer{timer ? `, at ${timer}` : ''}{milk ? ` for ${milk}` : timer && view.timerFromMilk !== true ? '. That’s your own time, so it may stop first' : ''}. {@render change()}
			</div>
		{/if}
	{/if}
{/if}

<style>
	.line {
		display: flex;
		align-items: center;
		flex-wrap: wrap;
		gap: 2px 8px;
		margin-top: 10px;
		font: 13px/1.4 var(--font-sans);
		white-space: nowrap;
		color: var(--fg-3);
	}
	.line b {
		font-weight: 600;
		color: var(--fg-1);
	}
	.sub {
		margin-top: 3px;
		font: 12.5px/1.4 var(--font-sans);
		color: var(--fg-3);
	}
	.sub.warn {
		color: var(--warning);
	}
</style>
