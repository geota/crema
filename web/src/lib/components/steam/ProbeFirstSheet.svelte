<script lang="ts">
	/**
	 * `ProbeFirstSheet` — asked once, the first time a milk probe reads: may it
	 * stop the steam? (#857 design section 1, decision X57). Until a yes the
	 * timer does. Closing it counts as "Only show the temperature"; the dot on
	 * Brew's Steam card changes it later. It waits while anything flows, so it
	 * never covers Stop.
	 */
	import PhoneSheet from '#lib/shell/PhoneSheet.svelte';
	import { phoneLayout } from '#lib/shell/phone.svelte.js';
	import BetaChip from '#lib/components/shared/BetaChip.svelte';
	import type { CremaApp } from '#lib/state/index.js';
	import { primeBrewCues } from '#lib/brew/cues.js';
	import { getSettingsStore } from '#lib/settings/index.js';
	import { tempText } from '#lib/steam/copy.js';
	import { probeName } from '#lib/steam/probe.js';
	import { getMilkProbeStore } from '#lib/steam/probe.svelte.js';

	let { app }: { app: CremaApp | null } = $props();

	const probe = getMilkProbeStore();
	const open = $derived(probe.asks && app !== null && !app.scaleAssignmentLocked);
	const at = $derived(tempText(probe.stopAtC, getSettingsStore().current.tempUnit));
</script>

<!-- A sound needs a tap first, and a group-head DE1 needs none on this page. -->
<svelte:window onpointerdown={() => probe.cueOnly && primeBrewCues()} />

<PhoneSheet
	{open}
	onClose={() => probe.allow(false)}
	dialog={!phoneLayout.current}
	title="{probeName(probe.view?.source)} is connected"
	subtitle="Milk probe"
>
	<div class="pf">
		<p class="lead">
			{#if probe.groupHead}
				Crema can say “Stop now” when the probe reads your temperature, {at} to start with. You stop it at the group head. The steam timer stays on as a backstop.
			{:else}
				Crema can stop steam when the probe reads your temperature, {at} to start with. The steam timer stays on as a backstop.
			{/if}
		</p>
		<p><BetaChip label="Alpha" /><span>Nobody has tried this on a real probe yet. Stay by the machine, ready to stop it yourself.</span></p>
		<button type="button" class="b prim" onclick={() => probe.allow(true)}>{probe.groupHead ? 'Say when to stop' : 'Stop steam with the probe'}</button>
		<button type="button" class="b" onclick={() => probe.allow(false)}>Only show the temperature</button>
		<p class="foot">You can change this on Brew’s Steam card.</p>
	</div>
</PhoneSheet>

<style>
	.pf {
		display: flex;
		flex-direction: column;
		gap: 12px;
		padding: 4px 0 12px;
		font-family: var(--font-sans);
	}
	p {
		display: flex;
		align-items: flex-start;
		gap: 10px;
		margin: 0;
		font-size: 14px;
		line-height: 1.5;
		color: var(--fg-2);
	}
	.lead {
		display: block;
		margin-bottom: 4px;
		font-size: 15.5px;
		color: var(--fg-1);
	}
	.foot {
		justify-content: center;
		font-size: 12.5px;
		color: var(--fg-3);
	}
	.b {
		min-height: 48px;
		border: 0;
		border-radius: var(--radius-pill);
		background: rgba(var(--tint-rgb), 0.08);
		color: var(--fg-1);
		font: 600 14.5px var(--font-sans);
		cursor: pointer;
	}
	.b.prim {
		margin-top: 6px;
		background: var(--copper-500);
		color: var(--fg-on-accent);
	}
	.b:focus-visible {
		outline: none;
		box-shadow: var(--shadow-focus);
	}
</style>
