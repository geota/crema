<script lang="ts">
	/**
	 * `SteamRunCard` — steaming (#848, design sections 2 and 3): the time
	 * against when it stops, −5 s and Stop; once the timer ends, "Lift the jug
	 * away" and Purge. No buttons where an app stop doesn't end steam.
	 *
	 * With a milk probe in charge (#857) the temperature leads and the seconds
	 * go underneath; a problem with the probe gives the card back to the timer.
	 */
	import type { SteamRunView } from '#lib/core/crema-core.js';
	import BetaChip from '#lib/components/shared/BetaChip.svelte';
	import { getSettingsStore, type WeightUnit } from '#lib/settings/index.js';
	import ModeCard from '#lib/components/brew/ModeCard.svelte';
	import PhoneModeBanner from '#lib/components/brew/PhoneModeBanner.svelte';
	import { milkText, runText, secondsText } from '#lib/steam/copy.js';
	import { probeRun } from '#lib/steam/probe.js';
	import { getMilkProbeStore } from '#lib/steam/probe.svelte.js';

	let {
		run,
		elapsedSec,
		unit,
		phone = false,
		bare = false,
		onSooner,
		onStop
	}: {
		run: SteamRunView;
		/** Seconds steam has flowed. */
		elapsedSec: number;
		unit: WeightUnit;
		phone?: boolean;
		/** Inside the recipe runner's step card (#856). */
		bare?: boolean;
		onSooner: () => void;
		onStop: () => void;
	} = $props();

	/** Null while the DE1's timer isn't known, as just after a dropped link. */
	const stopsAt = $derived(run.stopsAtS ?? null);
	const probe = $derived(run.puffing ? null : probeRun(getMilkProbeStore().view, stopsAt, getSettingsStore().current.tempUnit));
	/** The probe, while its temperature leads the card. */
	const lead = $derived(probe?.leads ? probe : null);
	const pct = $derived(lead ? lead.pct : stopsAt ? Math.min(100, (elapsedSec / stopsAt) * 100) : 0);
	const text = $derived(runText(run, unit));
	/** "142 g milk · 23 s so far · timer backstop at 44 s". */
	const behind = $derived(
		[
			run.milkG == null || phone || bare ? null : `${milkText(run.milkG, unit)} milk`,
			`${Math.floor(elapsedSec)} s so far`,
			stopsAt === null ? null : `${run.appStop || lead?.firmware ? 'timer backstop' : 'the timer stops it'} at ${secondsText(stopsAt)}`
		]
			.filter(Boolean)
			.join(' · ')
	);
</script>

{#snippet lines()}
	{#if run.puffing}
		{#if !phone}<div class="sm-set">Lift the jug away</div>{/if}
		<div class="sm-sub">The wand puffs until you purge it{run.appStop ? '.' : ' at the group head.'}</div>
	{:else}
		{#if lead?.stopNow}
			<div class="sm-do">{run.appStop ? 'Tap Stop.' : 'Stop at the group head.'} If you don’t, the timer stops it{stopsAt === null ? '' : ` at ${secondsText(stopsAt)}`}.</div>
		{:else if lead}
			{#if !lead.warn}<div class="sm-sub">{behind}{#if phone || bare}{' '}<BetaChip label="Alpha" small />{/if}</div>{/if}
			{#if lead.sooner}<div class="sm-sub">{lead.sooner}</div>{/if}
			{#if lead.note}<div class={['sm-sub', { warn: lead.warn }]}>{lead.note}</div>{/if}
			{#if !run.appStop}
				<div class="sm-do">{lead.firmware ? 'The Bengle stops itself. To stop sooner, use the group head.' : 'Crema says when. You stop it at the group head.'}</div>
			{/if}
		{:else}
			{#if probe?.note}<div class="sm-sub warn">{probe.note}</div>{:else if text}<div class="sm-sub">{text}</div>{/if}
			{#if !run.appStop}<div class="sm-do">Stop at the group head.</div>{/if}
		{/if}
	{/if}
{/snippet}

{#if phone}
	<PhoneModeBanner
		label={run.puffing ? 'Lift the jug away' : lead?.stopNow ? 'Stop now' : 'Steaming'}
		meta={lead ? (lead.stopNow ? lead.reading : `${lead.reading} → ${lead.to}`) : run.puffing ? secondsText(stopsAt ?? elapsedSec) : stopsAt === null ? `${elapsedSec.toFixed(1)} s` : `${elapsedSec.toFixed(1)} / ${secondsText(stopsAt)}`}
		color="var(--mc-steam)"
		{pct}
		sooner={run.appStop && !run.puffing ? { enabled: run.canStopSooner, onTap: onSooner } : null}
		onStop={run.appStop ? onStop : null}
		stopLabel={run.puffing ? 'Purge' : 'Stop'}
		children={lines}
	/>
{:else}
	<ModeCard label="Steam" icon="cloud" color="var(--mc-steam)" {elapsedSec} targetSec={stopsAt} {pct} {bare} alpha={probe !== null} cue={lead?.stopNow ? 'Stop now' : undefined} live={lead ? { now: lead.reading, to: lead.stopNow ? null : lead.to } : undefined}>
		<div class="wide">
			{@render lines()}
			{#if run.appStop}
				<div class="sm-btns">
					{#if run.puffing}
						<button type="button" class="sm-btn is-stop" onclick={onStop}>Purge</button>
					{:else}
						<button type="button" class="sm-btn" disabled={!run.canStopSooner} onclick={onSooner}>−5 s</button>
						<button type="button" class="sm-btn is-stop" onclick={onStop}>Stop</button>
					{/if}
				</div>
			{/if}
		</div>
	</ModeCard>
{/if}

<style>
	.warn {
		color: var(--warning);
	}
	.wide {
		margin-top: 10px;
	}
</style>
