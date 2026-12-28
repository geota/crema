<script lang="ts">
	import type { Snippet } from 'svelte';
	import WarningIcon from 'phosphor-svelte/lib/WarningIcon';
	import type { PourWords } from '#lib/brew/water-pour.js';
	/**
	 * `PhoneModeBanner` — the running service mode on the phone Brew screen
	 * (Android `ModeStatusBanner`): its name, live counter and temperature, a
	 * bar against the target when the mode has one, and Stop.
	 */
	let {
		label,
		meta,
		color,
		pct,
		onStop,
		stopLabel = 'Stop',
		sooner,
		pour = null,
		children
	}: {
		label: string;
		/** `3.2 / 12 s · 148.0 °C`. */
		meta: string;
		/** The mode's colour (CSS value). */
		color: string;
		/** Progress 0–100; a pour with no time target stays at 0. */
		pct: number;
		/** Same action as tapping the active mode chip; null where the app can't stop it. */
		onStop: (() => void) | null;
		stopLabel?: string;
		/** Steam's −5 s (#848). */
		sooner?: { enabled: boolean; onTap: () => void } | null;
		/** The hot water poured, on its own line, and what its stop goes by. */
		pour?: PourWords | null;
		/** Lines under the bar. */
		children?: Snippet;
	} = $props();
</script>

<section class="pmode" style:--mode={color} aria-label="{label} running">
	<div class="pmode-top">
		<span class="pmode-dot"></span>
		<span class="pmode-label">{label}</span>
		<span class="pmode-meta">{meta}</span>
		{#if sooner}
			<button type="button" class="pmode-stop" disabled={!sooner.enabled} onclick={sooner.onTap}>−5 s</button>
		{/if}
		{#if onStop}
			<!-- A new button for each label: a press begun on Stop never lands on Purge. -->
			{#key stopLabel}
				<button type="button" class="pmode-stop" onclick={onStop}>{stopLabel}</button>
			{/key}
		{/if}
	</div>
	{#if pour}
		<div class="pmode-amount" data-testid="water-amount">
			{#if pour.about}<span>about</span>{' '}{/if}<b>{pour.value}</b>{#if pour.unit}{' '}<span>{pour.unit}</span>{/if}{#if pour.of}{' '}<span>{pour.of}</span>{/if}
		</div>
	{/if}
	<div class="pmode-bar"><span style:width="{pct}%"></span></div>
	{#if pour?.status}
		<div class="pmode-status"><WarningIcon aria-hidden="true" /><span>{pour.status}</span></div>
	{/if}
	{#if pour}<div class="sr-only" role="status">{pour.status ?? ''}</div>{/if}
	{@render children?.()}
</section>

<style>
	.pmode {
		flex: none;
		display: flex;
		flex-direction: column;
		gap: 8px;
		padding: 10px 14px;
		border-radius: 14px;
		background: color-mix(in srgb, var(--mode) 16%, var(--bg-surface));
	}
	.pmode-top {
		display: flex;
		align-items: center;
		gap: 8px;
	}
	.pmode-dot {
		flex: none;
		width: 8px;
		height: 8px;
		border-radius: 50%;
		background: var(--mode);
	}
	.pmode-label {
		flex: 1 1 auto;
		font-family: var(--font-sans);
		font-size: 14px;
		font-weight: 600;
		white-space: nowrap;
		color: var(--fg-1);
	}
	.pmode-meta {
		flex: none;
		order: 1;
		font-family: var(--font-mono);
		font-size: 13px;
		font-variant-numeric: tabular-nums;
		font-weight: 500;
		white-space: nowrap;
		color: var(--fg-1);
	}
	.pmode-stop {
		position: relative;
		order: 2;
		flex: none;
		padding: 5px 12px;
		border: 0;
		border-radius: var(--radius-pill);
		background: rgba(var(--tint-rgb), 0.12);
		color: var(--fg-1);
		font-family: var(--font-sans);
		font-size: 12px;
		font-weight: 500;
		cursor: pointer;
	}
	.pmode-stop:disabled {
		opacity: 0.45;
		cursor: default;
	}
	.pmode-stop::before {
		content: '';
		position: absolute;
		inset: -8px -4px;
	}
	/* The counter and temperature don't fit beside the label: they take a row. */
	@media (max-width: 389px) {
		.pmode-top {
			flex-wrap: wrap;
		}
		.pmode-stop {
			order: 0;
		}
		.pmode-meta {
			flex-basis: 100%;
		}
	}
	.pmode-stop:focus-visible {
		outline: none;
		box-shadow: var(--shadow-focus);
	}
	.pmode-amount {
		display: flex;
		align-items: baseline;
		gap: 6px;
		font-family: var(--font-sans);
		font-size: 14px;
		color: var(--fg-2);
	}
	.pmode-amount b {
		font-family: var(--font-mono);
		font-size: 28px;
		font-weight: 500;
		font-variant-numeric: tabular-nums;
		line-height: 1.1;
		color: var(--fg-1);
	}
	.pmode-status {
		display: flex;
		gap: 8px;
		font: 13px/1.45 var(--font-sans);
		color: var(--warning);
	}
	.pmode-status > :global(svg) {
		flex: none;
		margin-top: 2px;
		font-size: 15px;
	}
	.pmode-bar {
		height: 5px;
		overflow: hidden;
		border-radius: var(--radius-pill);
		background: rgba(var(--tint-rgb), 0.1);
	}
	.pmode-bar span {
		display: block;
		height: 100%;
		border-radius: inherit;
		background: var(--mode);
	}
</style>
