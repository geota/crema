<script lang="ts">
	/**
	 * `PhoneReadyCard` — the phone Brew hero at rest (Android `RestingBody`):
	 * readiness + group temperature, the dose → yield target with its ratio, the
	 * loaded profile's plan curve, and the four shot parameters.
	 */
	import ArrowRightIcon from 'phosphor-svelte/lib/ArrowRightIcon';
	import type { BrewReadiness } from '#lib/brew/phone-brew.js';
	import type { TtrCopy } from '#lib/core/crema-core.js';
	import type { ProfileSegment } from '#lib/profiles/index.js';
	import ProfilePreview from '#lib/components/profiles/ProfilePreview.svelte';
	import PhoneStat from './PhoneStat.svelte';

	type Measure = { value: string; unit: string };

	let {
		readiness,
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
		ttrBar = null
	}: {
		readiness: BrewReadiness;
		/**
		 * The core's time-to-ready words (#671) while the DE1 heats after a
		 * wake, or for a minute after Ready; `null` otherwise.
		 */
		ttr?: TtrCopy | null;
		/** The warm-up bar's fill, 0–1, or `null` for none. */
		ttrBar?: number | null;
		/** `Group 72.5 °C`, or `Group —`. */
		group: string;
		dose: Measure;
		yieldOut: Measure;
		ratio: string;
		/**
		 * The dose scale's state on the dose (#666, the DoseStates board): the
		 * live weight greyed while weighing, the badge, and the line. Null:
		 * today's card.
		 */
		doseFollow?: { live: Measure | null; badge: string | null; line: string | null } | null;
		segments: ProfileSegment[] | undefined;
		/** The core's pre-infusion seconds for the plan curve. */
		preinf: number | undefined;
		temp: Measure;
		preinfSeconds: number;
		pressure: Measure | null;
		estTime: number | null;
	} = $props();

	const BADGE: Record<BrewReadiness, { text: string; tone: string }> = {
		'not-connected': { text: 'Not connected', tone: 'var(--fg-3)' },
		syncing: { text: 'Syncing with the DE1…', tone: 'var(--fg-3)' },
		asleep: { text: 'Asleep', tone: 'var(--fg-3)' },
		heating: { text: 'Heating…', tone: 'var(--warning)' },
		ready: { text: 'Ready to brew', tone: 'var(--success)' }
	};
	const badge = $derived(
		readiness === 'heating' && ttr?.phone
			? { text: ttr.phone, tone: BADGE.heating.tone }
			: BADGE[readiness]
	);
</script>

<section class="pcard pready" aria-label="Next shot">
	<div class="pready-top">
		<span class="pready-badge" style:color={badge.tone}><span></span>{badge.text}</span>
		<span class="pready-group">{group}</span>
	</div>
	{#if readiness === 'heating' && ttrBar != null}
		<div class="pready-bar" role="progressbar" aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(ttrBar * 100)} aria-label="Warm-up">
			<span style:width="{ttrBar * 100}%"></span>
		</div>
	{/if}
	{#if ttr?.warmed}
		<p class="pready-warmed">{ttr.warmed}</p>
	{/if}
	<div class="pready-target">
		{#if doseFollow?.live}
			<span class="pready-num is-live">{doseFollow.live.value}<em>{doseFollow.live.unit}</em></span>
		{:else}
			<span class="pready-num">{dose.value}<em>{dose.unit}</em></span>
		{/if}
		{#if doseFollow?.badge}<span class="pready-tag">{doseFollow.badge}</span>{/if}
		<ArrowRightIcon aria-hidden="true" />
		<span class="pready-num">{yieldOut.value}<em>{yieldOut.unit}</em></span>
		<span class="pready-ratio">{ratio}</span>
	</div>
	{#if doseFollow?.line}
		<p class="pready-dose" data-testid="ready-dose-line">{doseFollow.line}</p>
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
	.pready-num.is-live {
		color: var(--fg-muted);
	}
	.pready-tag {
		align-self: center;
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
		grid-template-columns: repeat(4, minmax(0, 1fr));
		gap: 6px;
	}
</style>
