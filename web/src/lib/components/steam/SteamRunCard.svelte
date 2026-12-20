<script lang="ts">
	/**
	 * `SteamRunCard` — steaming (#848, design sections 2 and 3): the time
	 * against when it stops, −5 s and Stop; once the timer ends, "Lift the jug
	 * away" and Purge. No buttons where an app stop doesn't end steam.
	 */
	import type { SteamRunView } from '#lib/core/crema-core.js';
	import type { WeightUnit } from '#lib/settings/index.js';
	import ModeCard from '#lib/components/brew/ModeCard.svelte';
	import PhoneModeBanner from '#lib/components/brew/PhoneModeBanner.svelte';
	import { runText, secondsText } from '#lib/steam/copy.js';

	let {
		run,
		elapsedSec,
		timeoutSec,
		unit,
		phone = false,
		onSooner,
		onStop
	}: {
		run: SteamRunView;
		/** Seconds steam has flowed. */
		elapsedSec: number;
		/** The steam time on the DE1, until the core knows when this one stops. */
		timeoutSec: number;
		unit: WeightUnit;
		phone?: boolean;
		onSooner: () => void;
		onStop: () => void;
	} = $props();

	const stopsAt = $derived(run.stopsAtS ?? timeoutSec);
	const pct = $derived(stopsAt > 0 ? Math.min(100, (elapsedSec / stopsAt) * 100) : 0);
</script>

{#snippet lines()}
	{#if run.puffing}
		{#if !phone}<div class="sm-set">Lift the jug away</div>{/if}
		<div class="sm-sub">The wand puffs until you purge it{run.appStop ? '.' : ' at the group head.'}</div>
	{:else}
		<div class="sm-sub">{runText(run, stopsAt, unit)}</div>
		{#if !run.appStop}<div class="sm-do">Stop at the group head.</div>{/if}
	{/if}
{/snippet}

{#if phone}
	<PhoneModeBanner
		label={run.puffing ? 'Lift the jug away' : 'Steaming'}
		meta={run.puffing ? secondsText(stopsAt) : `${elapsedSec.toFixed(1)} / ${secondsText(stopsAt)}`}
		color="var(--mc-steam)"
		{pct}
		sooner={run.appStop && !run.puffing ? { enabled: run.canStopSooner, onTap: onSooner } : null}
		onStop={run.appStop ? onStop : null}
		stopLabel={run.puffing ? 'Purge' : 'Stop'}
		children={lines}
	/>
{:else}
	<ModeCard label="Steam" icon="cloud" color="var(--mc-steam)" {elapsedSec} targetSec={stopsAt} {pct}>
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
	.wide {
		margin-top: 10px;
	}
</style>
