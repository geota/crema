<script lang="ts">
	/**
	 * `PhoneReadyCard` — the phone Brew hero at rest (Android `RestingBody`):
	 * readiness + group temperature, the dose → yield target with its ratio, the
	 * loaded profile's plan curve, and the four shot parameters.
	 */
	import type { Snippet } from 'svelte';
	import ArrowRightIcon from 'phosphor-svelte/lib/ArrowRightIcon';
	import { readinessLabel, type BrewReadiness } from '#lib/brew/phone-brew.js';
	import { isHeating, ttrBar, ttrWarmed } from '#lib/brew/time-to-ready.js';
	import { ttrTicker } from '#lib/brew/ttr-ticker.svelte.js';
	import type { TimeToReadyView } from '#lib/core/crema-core.js';
	import type { TempUnit } from '#lib/settings/store.svelte.js';
	import type { ProfileSegment } from '#lib/profiles/index.js';
	import ProfilePreview from '#lib/components/profiles/ProfilePreview.svelte';
	import PhoneStat from './PhoneStat.svelte';

	type Measure = { value: string; unit: string };

	let {
		readiness,
		notReady,
		group,
		dose,
		yieldOut,
		ratio,
		doseFollow = null,
		segments,
		preinf,
		temp,
		preinfSeconds,
		pressure,
		estTime,
		ttr = null,
		ttrFromWallMs = null,
		tempUnit = 'C',
		amount = null,
		shotLine
	}: {
		readiness: BrewReadiness;
		/** The status line for `not-ready`. */
		notReady?: string;
		/**
		 * The core's time to ready (#671) while the DE1 heats after a wake, or
		 * for a minute after Ready; `null` otherwise.
		 */
		ttr?: TimeToReadyView | null;
		/** When `ttr` came, wall clock: the badge counts from here (#1485). */
		ttrFromWallMs?: number | null;
		/** For "Group still warming · 78° → 88°" (#1486). */
		tempUnit?: TempUnit;
		/** `Group 72.5 °C`, or `Group —`. */
		group: string;
		dose: Measure;
		yieldOut: Measure;
		ratio: string;
		/**
		 * The dose scale's state on the dose (#666, the DoseStates board): the
		 * badge and the line (with the live weight while weighing; the dose
		 * shown stays the cup's). Null: today's card.
		 */
		doseFollow?: { badge: string | null; line: string | null } | null;
		segments: ProfileSegment[] | undefined;
		/** The core's pre-infusion seconds for the plan curve. */
		preinf: number | undefined;
		temp: Measure;
		preinfSeconds: number;
		pressure: Measure | null;
		estTime: number | null;
		/** A recipe with no shot: the water or milk it starts with, in place of the shot. "250 g", "water at 95 °C". */
		amount?: { value: string; unit: string; of: string } | null;
		/** A recipe's own line, in place of the shot's numbers (X91). */
		shotLine?: Snippet;
	} = $props();

	const TONE: Record<BrewReadiness, string> = {
		'not-connected': 'var(--fg-3)',
		syncing: 'var(--fg-3)',
		asleep: 'var(--fg-3)',
		heating: 'var(--warning)',
		'not-ready': 'var(--warning)',
		ready: 'var(--success)'
	};
	const ticker = ttrTicker(
		() => ttr,
		() => ttrFromWallMs
	);
	const copy = $derived(ticker.current?.copy);
	const heatingCopy = $derived(readiness === 'heating' && isHeating(ttr) ? copy : undefined);
	const badge = $derived(
		heatingCopy?.phone ? { text: heatingCopy.phone, tone: TONE.heating } : { text: readinessLabel(readiness, notReady), tone: TONE[readiness] }
	);
	const warmed = $derived(ttr && copy ? ttrWarmed(ttr, copy, tempUnit) : '');
	const bar = $derived(readiness === 'heating' ? ttrBar(ttr) : null);
</script>

<section class="pcard pready" aria-label={amount ? 'Next drink' : 'Next shot'}>
	<div class="pready-top">
		<span class="pready-badge" style:color={badge.tone}><span></span>{#if heatingCopy?.hasEta}<b role="timer" aria-label={heatingCopy.foot}>{badge.text}</b>{:else}{badge.text}{/if}</span>
		<span class="pready-group">{group}</span>
	</div>
	{#if bar != null}
		<div class="pready-bar" role="progressbar" aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(bar * 100)} aria-label="Warm-up">
			<span style:width="{bar * 100}%"></span>
		</div>
	{/if}
	{#if warmed}
		<p class="pready-warmed">{warmed}</p>
	{/if}
	{#if amount}
		<div class="pready-target is-amount">
			<span class="pready-num">{amount.value}<em>{amount.unit}</em></span>
			<span class="pready-of">{amount.of}</span>
		</div>
	{:else}
	{#if shotLine}
		{@render shotLine()}
	{:else}
	<div class="pready-target">
		<span class="pready-num">{dose.value}<em>{dose.unit}</em></span>
		<ArrowRightIcon aria-hidden="true" />
		<span class="pready-num">{yieldOut.value}<em>{yieldOut.unit}</em></span>
		<span class="pready-ratio">{ratio}</span>
	</div>
	{/if}
	{#if doseFollow?.badge || doseFollow?.line}
		<!-- The badge is here, not beside the dose: that row has no room for it on a phone. -->
		<p class="pready-dose">
			{#if doseFollow.badge}<span class="pready-tag">{doseFollow.badge}</span>{/if}
			<span data-testid="ready-dose-line">{doseFollow.line}</span>
		</p>
	{/if}
	<div class="pready-plan">
		{#if segments && segments.length > 0}
			<ProfilePreview {segments} {preinf} plan />
		{:else}
			<p>No profile loaded — pick one above.</p>
		{/if}
	</div>
	<div class="pready-params">
		<PhoneStat label="Temp" value={temp.value} unit={temp.unit} />
		<PhoneStat label="Pre-inf" value={String(preinfSeconds)} unit="s" />
		<PhoneStat label="Pressure" value={pressure?.value ?? '—'} unit={pressure?.unit ?? ''} />
		<PhoneStat
			label="Est. time"
			value={estTime != null ? `~${estTime}` : '—'}
			unit={estTime != null ? 's' : ''}
		/>
	</div>
	{/if}
</section>

<style>
	.pready {
		display: flex;
		flex-direction: column;
		gap: 11px;
		padding: 14px 16px 12px;
	}
	.pready-top {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 8px;
	}
	.pready-badge {
		display: inline-flex;
		align-items: center;
		gap: 7px;
		min-width: 0;
		font-family: var(--font-sans);
		font-size: 13px;
		font-weight: 600;
	}
	.pready-badge b {
		font-weight: inherit;
		font-variant-numeric: tabular-nums;
	}
	.pready-badge span {
		flex: none;
		width: 8px;
		height: 8px;
		border-radius: 50%;
		background: currentColor;
	}
	.pready-group {
		flex: none;
		font-family: var(--font-mono);
		font-size: 12px;
		font-variant-numeric: tabular-nums;
		color: var(--fg-3);
	}
	.pready-bar {
		height: 4px;
		overflow: hidden;
		border-radius: 999px;
		background: var(--bg-page);
	}
	.pready-bar span {
		display: block;
		height: 100%;
		border-radius: 999px;
		background: var(--warning);
	}
	.pready-warmed {
		margin: 0;
		font-family: var(--font-sans);
		font-size: 12px;
		color: var(--fg-3);
	}
	.pready-target {
		display: flex;
		flex-wrap: wrap;
		align-items: flex-end;
		gap: 12px;
		color: var(--fg-3);
	}
	.pready-target > :global(svg) {
		flex: none;
		margin-bottom: 8px;
		font-size: 18px;
	}
	.pready-num {
		font-family: var(--font-mono);
		font-size: clamp(30px, 10.2vw, 40px);
		font-variant-numeric: tabular-nums;
		font-weight: 500;
		letter-spacing: -1.5px;
		line-height: 1;
		white-space: nowrap;
		color: var(--fg-1);
	}
	.is-amount {
		align-items: baseline;
		gap: 8px;
	}
	.pready-of {
		font-family: var(--font-sans);
		font-size: 14px;
	}
	.pready-tag {
		margin-right: 4px;
		padding: 1px 6px;
		border-radius: 999px;
		background: rgba(var(--copper-rgb), 0.16);
		color: var(--fg-accent);
		font-size: 10px;
		font-weight: 700;
		letter-spacing: var(--track-allcaps);
		text-transform: uppercase;
	}
	.pready-dose {
		margin: -4px 0 0;
		font-size: 12px;
		color: var(--fg-3);
	}
	.pready-num em {
		margin-left: 1px;
		font-family: var(--font-sans);
		font-size: 16px;
		font-style: normal;
		font-weight: 400;
		letter-spacing: 0;
		color: var(--fg-3);
	}
	.pready-ratio {
		margin-left: auto;
		margin-bottom: 6px;
		font-family: var(--font-mono);
		font-size: 20px;
		font-variant-numeric: tabular-nums;
		font-weight: 500;
		color: var(--fg-accent);
	}
	.pready-plan {
		position: relative;
		height: 108px;
		overflow: hidden;
		border-radius: var(--radius-md);
		background: var(--bg-page);
	}
	.pready-plan p {
		display: flex;
		align-items: center;
		justify-content: center;
		height: 100%;
		margin: 0;
		padding: 0 12px;
		font-family: var(--font-sans);
		font-size: 12px;
		color: var(--fg-3);
	}
	.pready-params {
		display: grid;
		grid-template-columns: repeat(4, minmax(min-content, 1fr));
		gap: 6px;
	}
</style>
