<script lang="ts">
	/**
	 * `LeadCard` — the one card that leads a recipe on Brew
	 * (recipe-brew-page.md §3): what to do now, one large figure against its
	 * target, and what makes it move on. Its words are `lead-card.ts`'s.
	 *
	 * What to do, the status line and the step's own notes are said aloud, each
	 * once, when they appear or the step changes. The figure is there to read,
	 * and never announced.
	 */
	import type { Snippet } from 'svelte';
	import WarningIcon from 'phosphor-svelte/lib/WarningIcon';
	import BetaChip from '#lib/components/shared/BetaChip.svelte';
	import type { StepCueKind } from '#lib/brew/cues.js';
	import type { LeadCardView } from '#lib/brew/lead-card.js';

	let {
		card,
		flash = null,
		stepId = null,
		said = [],
		onCalibrate,
		notes,
		children
	}: {
		card: LeadCardView;
		/** The step cue to flash on. */
		flash?: StepCueKind | null;
		/** The step it is for: another step says its lines again, even in the same words. */
		stepId?: string | null;
		/** What `notes` shows that must be heard: how to prepare, a refusal, the scale. */
		said?: readonly string[];
		onCalibrate?: () => void;
		/** The step's own words, between its title and its figure's lines. */
		notes?: Snippet;
		children?: Snippet;
	} = $props();

	const label = $derived(card.title ?? card.eyebrow);
	const paused = $derived(card.tone === 'paused');
	const sentence = (s: string): string => (/[.!?]$/.test(s) ? s : `${s}.`);
	/** Each line by the step it belongs to: a new one is a new node, which alone is read. */
	const spoken = $derived.by(() => {
		const own = [paused && card.title ? 'Paused' : '', card.say ?? label, card.status].filter(Boolean).map((s) => [`${stepId}|${paused}|${s}`, sentence(s)] as const);
		const notes = said.map((s) => [`${stepId}|note|${s}`, sentence(s)] as const);
		return [...new Map([...own, ...notes])];
	});
</script>

<section
	class={['rr-card', `is-${card.tone}`, { 'is-cue-step': flash === 'step' || flash === 'boundary', 'is-cue-approach': flash === 'approach' }]}
	data-cue={flash ?? undefined}
	data-testid="recipe-lead"
	aria-label="Now"
>
	<div class="rr-top">
		<span class="t-eyebrow rr-eyebrow">{#if card.tone === 'water' && card.figure}<span class="rr-mode-dot" aria-hidden="true"></span>{/if}{card.eyebrow}</span>
		{#if card.side}<span class="rr-side">{card.side}</span>{/if}
	</div>
	{#if card.title}<h2 class="sm-set rr-do">{card.title}</h2>{/if}
	{#if card.figure}
		{@const f = card.figure}
		<div class="rr-figure" data-testid="recipe-figure">
			{#if f.about}<span class="rr-of">about</span>{' '}{/if}<span class="rr-total">{f.value}</span>{#if f.unit}{' '}<span class="rr-unit">{f.unit}</span>{/if}{#if f.of}{' '}<span class="rr-of">{f.of}</span>{/if}
		</div>
	{/if}
	{#if card.pct !== null}
		<div class="rr-progress" role="progressbar" aria-label={label} aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(card.pct)}>
			<span style:width="{card.pct}%"></span>
		</div>
	{/if}
	{@render notes?.()}
	{#each card.lines as line, i (i)}
		<p class={['sm-sub', 'rr-line', { 'is-warn': line.warn }]}>
			{#if line.warn}<WarningIcon aria-hidden="true" />{/if}
			<span>{line.text}{#if line.alpha}{' '}<BetaChip label="Alpha" small />{/if}{#if line.calibrate}{' '}<button type="button" class="sm-link" onclick={onCalibrate}>Calibrate</button>{/if}</span>
		</p>
	{/each}
	{@render children?.()}
	<div class="sr-only" role="status" aria-live="polite" aria-atomic="false" aria-relevant="additions">
		{#each spoken as [key, text] (key)}<p>{text}</p>{/each}
	</div>
</section>

<style>
	.rr-card {
		--lead: var(--fg-accent);
		display: flex;
		flex-direction: column;
		gap: 6px;
		padding: 14px 16px;
		border-radius: var(--radius-md);
		background: var(--bg-surface);
		font-family: var(--font-sans);
	}
	.rr-card.is-weight {
		--lead: var(--tel-weight);
	}
	.rr-card.is-water {
		--lead: var(--mc-water);
	}
	.rr-card.is-steam {
		--lead: var(--mc-steam);
	}
	.rr-card.is-paused {
		--lead: var(--fg-muted);
	}
	.rr-top {
		display: flex;
		flex-wrap: wrap;
		align-items: baseline;
		justify-content: space-between;
		gap: 2px 10px;
	}
	.rr-eyebrow {
		color: var(--fg-accent);
	}
	.rr-mode-dot {
		display: inline-block;
		width: 8px;
		height: 8px;
		margin-right: 8px;
		border-radius: 50%;
		background: var(--lead);
	}
	.rr-side {
		font: 500 13px var(--font-mono);
		font-variant-numeric: tabular-nums;
		color: var(--fg-1);
	}
	.rr-do {
		margin: 0;
	}
	.rr-figure {
		display: flex;
		flex-wrap: wrap;
		align-items: baseline;
		column-gap: 6px;
		line-height: 1.1;
	}
	.rr-total {
		font-family: var(--font-mono);
		font-size: 40px;
		font-weight: 500;
		font-variant-numeric: tabular-nums;
		letter-spacing: -1.5px;
		color: var(--fg-1);
	}
	.rr-unit {
		font-size: 16px;
		color: var(--fg-3);
	}
	.rr-of {
		font-size: 14px;
		color: var(--fg-3);
	}
	.rr-progress {
		height: 4px;
		border-radius: 2px;
		background: rgba(var(--tint-rgb), 0.12);
		overflow: hidden;
	}
	.rr-progress > span {
		display: block;
		height: 100%;
		background: var(--lead);
	}
	.rr-line {
		display: flex;
		gap: 8px;
		margin: 0;
	}
	.rr-line.is-warn {
		color: var(--warning);
	}
	.rr-line > :global(svg) {
		flex: none;
		margin-top: 2px;
		font-size: 15px;
	}
	/* Visual cues: always on, whatever the sound and vibration settings. */
	.rr-card.is-cue-step {
		animation: rr-cue-flash 900ms var(--ease) 1;
	}
	.rr-card.is-cue-approach {
		animation: rr-cue-approach 900ms var(--ease) 1;
	}
	@keyframes rr-cue-flash {
		20% {
			background: color-mix(in srgb, var(--copper-500) 22%, var(--bg-surface));
			box-shadow: 0 0 0 4px color-mix(in srgb, var(--copper-500) 45%, transparent);
		}
	}
	@keyframes rr-cue-approach {
		30% {
			box-shadow: 0 0 0 3px color-mix(in srgb, var(--tel-weight) 55%, transparent);
		}
	}
	/* The same colours, held still until the cue ends. */
	@media (prefers-reduced-motion: reduce) {
		.rr-card.is-cue-step,
		.rr-card.is-cue-approach {
			animation: none;
		}
		.rr-card.is-cue-step {
			background: color-mix(in srgb, var(--copper-500) 22%, var(--bg-surface));
			box-shadow: 0 0 0 4px color-mix(in srgb, var(--copper-500) 45%, transparent);
		}
		.rr-card.is-cue-approach {
			box-shadow: 0 0 0 3px color-mix(in srgb, var(--tel-weight) 55%, transparent);
		}
	}
</style>
