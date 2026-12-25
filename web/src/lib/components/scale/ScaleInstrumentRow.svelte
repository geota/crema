<script lang="ts">
	/**
	 * One scale in Devices › Scale's table (#988, direction C): the row is the
	 * instrument. A head line (status dot, role, model · id · battery or the
	 * link's next step, the cog), the live weight, one status line, and Tare.
	 * The brew scale adds the timer when the scale reports one.
	 *
	 * `hero` is the one-scale case: the row takes the page's full width and
	 * the large digits, so a lone scale reads as a scale, not a list item.
	 *
	 * Tapping the weight tares too (`onTapWeight`, which the page refuses while
	 * the brew scale is busy), and a long press picks the container on the scale
	 * (#670), whose chip and line the row then carries.
	 * Presentational: the page owns the app calls, so Tare and the timer are
	 * sent exactly as before.
	 */
	import type { Snippet } from 'svelte';
	import ArrowCounterClockwiseIcon from 'phosphor-svelte/lib/ArrowCounterClockwiseIcon';
	import GearSixIcon from 'phosphor-svelte/lib/GearSixIcon';
	import TimerIcon from 'phosphor-svelte/lib/TimerIcon';
	import { longPress } from '#lib/a11y/long-press.js';
	import VesselChip from '#lib/components/containers/VesselChip.svelte';
	import VesselLine from '#lib/components/containers/VesselLine.svelte';
	import type { RailStatus } from '#lib/components/rail-status.js';
	import type { VesselReadout } from '#lib/scale/vessel.js';
	import { ROLE_LABEL, rowLinkAction, type RowStatus, type ScaleRole } from '#lib/scale/scale-rows.js';

	let {
		role,
		status,
		hero = false,
		name,
		shortId,
		battery,
		value,
		unit,
		stale,
		weighing = false,
		pulse = false,
		line,
		selected = false,
		timer = null,
		below,
		vessel = null,
		onChip,
		onLedger,
		onPick,
		onTapWeight,
		onTare,
		onRetry,
		onReconnect,
		onSettings
	}: {
		role: ScaleRole;
		status: RailStatus;
		/** The only assigned scale: full width, large digits. */
		hero?: boolean;
		name: string;
		shortId: string | null;
		battery: number | null;
		/** The number as shown ("18.1", "-0.2", "--.-"). */
		value: string;
		unit: string;
		/** Not a live reading: greyed. */
		stale: boolean;
		/** The dose scale is settling: dimmed until it holds. */
		weighing?: boolean;
		/** The copper flash after a tare. */
		pulse?: boolean;
		line: RowStatus;
		/** Its settings are open beside the table. */
		selected?: boolean;
		/** The scale's own timer, for a scale that reports one. */
		timer?: { label: string; running: boolean; onToggle: () => void; onReset: () => void } | null;
		/** Under the status line: the brew scale's dose bar. */
		below?: Snippet;
		/** The container on this scale, or null. */
		vessel?: VesselReadout | null;
		onChip?: () => void;
		onLedger?: () => void;
		/** A long press on the weight: the container picker. */
		onPick?: () => void;
		onTapWeight: () => void;
		onTare: () => void;
		onRetry: () => void;
		onReconnect: () => void;
		onSettings: () => void;
	} = $props();

	const label = $derived(ROLE_LABEL[role]);
	const live = $derived(status === 'connected');
	const link = $derived(rowLinkAction(status));
	const meta = $derived([name, shortId, live && battery != null ? `${Math.round(battery)}%` : null].filter((p) => p != null).join(' · '));
	const lead = $derived(line.lead != null && line.text.startsWith(line.lead) ? line.lead : null);
</script>

<section
	class={['sir', `is-${status}`, { 'is-hero': hero, 'is-selected': selected }]}
	aria-label={label}
	data-role={role}
>
	<div class="sir-head">
		<span class={['sir-dot', `is-${status}`]} aria-hidden="true"></span>
		<span class="sir-role">{label}</span>
		<span class="sir-meta">{meta}</span>
		{#if link === 'connecting'}
			<span class="sir-busy" role="status">Connecting…</span>
		{:else if link === 'retry'}
			<button type="button" class="sir-link" aria-label="Retry {label.toLowerCase()} now" onclick={onRetry}>Retry now</button>
		{:else if link === 'reconnect'}
			<button type="button" class="sir-link" aria-label="Reconnect {label.toLowerCase()}" onclick={onReconnect}>Reconnect</button>
		{/if}
		<button
			type="button"
			class="sir-cog"
			aria-label="{label} settings"
			aria-expanded={selected}
			onclick={onSettings}
		>
			<GearSixIcon aria-hidden="true" />
		</button>
	</div>
	<div class="sir-body">
		<div class="sir-reading">
			<button
				type="button"
				class={['sir-num', { 'is-stale': stale || vessel?.muted, 'is-weighing': weighing, 'is-pulse': pulse }]}
				aria-label="Tare {label.toLowerCase()}, {vessel?.number ?? value} {vessel?.unit ?? unit}"
				disabled={!live}
				onclick={onTapWeight}
				{@attach longPress(live ? onPick : undefined)}
			>
				<span class="sir-n">{vessel?.number ?? value}</span><span class="sir-u">{vessel?.unit ?? unit}</span>
			</button>
			{#if vessel}
				<div class="sir-vessel">
					<VesselChip {vessel} onTap={onChip} />
					<div class="sir-line"><VesselLine {vessel} line={vessel.doseLine ?? vessel.line} {onLedger} /></div>
				</div>
			{/if}
			<div class="sir-line" role="status">
				{#if lead}<span class={['sir-lead', line.tone && `is-${line.tone}`]}>{lead}</span>{line.text.slice(lead.length)}{:else}{line.text}{/if}
			</div>
		</div>
		<div class="sir-actions">
			<button type="button" class={['sir-tare', { 'is-filled': hero }]} disabled={!live} onclick={onTare}>Tare</button>
			{#if timer}
				<button
					type="button"
					class="sir-icon"
					disabled={!live}
					aria-label={timer.running ? 'Stop scale timer' : 'Start scale timer'}
					aria-pressed={timer.running}
					onclick={timer.onToggle}
				>
					<TimerIcon aria-hidden="true" /><span class="sir-clock">{timer.label}</span>
				</button>
				<button type="button" class="sir-icon is-square" disabled={!live} aria-label="Reset scale timer" onclick={timer.onReset}>
					<ArrowCounterClockwiseIcon aria-hidden="true" />
				</button>
			{/if}
		</div>
	</div>
	{#if below}{@render below()}{/if}
</section>

<style>
	.sir {
		container-type: inline-size;
		display: flex;
		flex-direction: column;
		gap: 6px;
		min-width: 0;
		padding: 14px 8px 16px 18px;
		font-family: var(--font-sans);
	}
	.sir.is-selected {
		background: rgba(var(--copper-rgb), 0.07);
	}
	.sir-head {
		display: flex;
		align-items: center;
		gap: 8px;
		min-height: 40px;
		min-width: 0;
	}
	.sir-dot {
		flex: none;
		width: 8px;
		height: 8px;
		border-radius: 50%;
		background: rgba(var(--tint-rgb), 0.25);
	}
	.sir-dot.is-connected {
		background: var(--success);
	}
	.sir-dot.is-reconnecting {
		background: var(--warning);
		animation: sir-blink 1.4s ease-in-out infinite;
	}
	.sir-dot.is-connecting {
		background: var(--copper-400);
		animation: sir-blink 1s ease-in-out infinite;
	}
	@keyframes sir-blink {
		50% {
			opacity: 0.35;
		}
	}
	.sir-role {
		flex: none;
		font-size: 14px;
		font-weight: 600;
		color: var(--fg-1);
	}
	.sir-meta {
		flex: 1 1 auto;
		min-width: 0;
		overflow: hidden;
		font-size: 12.5px;
		color: var(--fg-3);
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.sir-busy {
		flex: none;
		font-size: 12.5px;
		color: var(--copper-400);
	}
	.sir-link {
		flex: none;
		min-height: 36px;
		padding: 0 10px;
		border: 0;
		border-radius: var(--radius-pill);
		background: transparent;
		color: var(--fg-accent);
		font: 600 13px var(--font-sans);
		cursor: pointer;
	}
	.is-reconnecting .sir-link {
		color: var(--warning);
	}
	.sir-cog {
		flex: none;
		display: inline-flex;
		align-items: center;
		justify-content: center;
		width: 44px;
		height: 44px;
		border: 0;
		border-radius: 50%;
		background: transparent;
		color: var(--fg-2);
		font-size: 20px;
		cursor: pointer;
	}
	.sir-cog:hover,
	.sir-link:hover {
		background: rgba(var(--tint-rgb), 0.06);
	}
	.sir-cog[aria-expanded='true'] {
		color: var(--copper-400);
	}
	.sir-body {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 12px;
		padding-right: 10px;
	}
	.sir-reading {
		flex: 1 1 180px;
		min-width: 0;
		display: flex;
		flex-direction: column;
		gap: 6px;
	}
	.sir-vessel {
		display: flex;
		flex-direction: column;
		align-items: flex-start;
		gap: 6px;
		min-width: 0;
		max-width: 100%;
	}
	.is-hero .sir-vessel {
		align-items: center;
	}
	.sir-num {
		padding: 0;
		border: 0;
		border-radius: 8px;
		background: transparent;
		cursor: pointer;
		display: flex;
		align-items: baseline;
		gap: 4px;
		font-family: var(--font-mono);
		font-variant-numeric: tabular-nums;
		line-height: 1;
		white-space: nowrap;
		color: var(--fg-1);
		transition: color 0.5s var(--ease);
	}
	.sir-n {
		font-size: clamp(36px, 15cqi, 88px);
		font-weight: 500;
		letter-spacing: -0.02em;
	}
	.sir-u {
		font-size: 18px;
		color: var(--fg-3);
	}
	.sir-num:disabled {
		cursor: default;
	}
	.sir-num.is-stale {
		color: var(--fg-disabled, rgba(var(--tint-rgb), 0.3));
	}
	.sir-num.is-weighing {
		color: var(--fg-3);
	}
	.sir-num.is-pulse {
		color: var(--copper-400);
	}
	.sir-line {
		min-height: 18px;
		font-size: 13px;
		line-height: 1.35;
		color: var(--fg-3);
	}
	.sir-lead.is-ok {
		color: var(--success);
		font-weight: 600;
	}
	.sir-lead.is-warn {
		color: var(--warning);
	}
	.sir-actions {
		flex: none;
		display: flex;
		align-items: center;
		gap: 8px;
	}
	.sir-tare,
	.sir-icon {
		display: inline-flex;
		align-items: center;
		justify-content: center;
		gap: 6px;
		min-height: 44px;
		padding: 0 18px;
		border: 0;
		border-radius: var(--radius-pill);
		background: rgba(var(--copper-rgb), 0.18);
		color: var(--fg-1);
		font: 600 14px var(--font-sans);
		cursor: pointer;
	}
	.sir-tare.is-filled {
		background: var(--copper-500);
		color: var(--fg-on-accent);
	}
	.sir-icon {
		padding: 0 14px;
		background: transparent;
		box-shadow: inset 0 0 0 1px rgba(var(--tint-rgb), 0.16);
		color: var(--fg-2);
	}
	.sir-icon.is-square {
		width: 44px;
		padding: 0;
	}
	.sir-icon[aria-pressed='true'] {
		color: var(--copper-400);
	}
	.sir-icon :global(svg) {
		font-size: 18px;
	}
	.sir-clock {
		font-family: var(--font-mono);
		font-size: 13px;
	}
	.sir-tare:disabled,
	.sir-icon:disabled {
		opacity: 0.38;
		cursor: default;
	}
	button:focus-visible {
		outline: none;
		box-shadow: var(--shadow-focus);
	}

	/* The one-scale hero: the number is the page. */
	.sir.is-hero {
		gap: 10px;
		padding: 16px 10px 20px 20px;
	}
	.is-hero .sir-body {
		flex-direction: column;
		align-items: stretch;
		gap: 16px;
	}
	.is-hero .sir-reading {
		align-items: center;
		padding: 18px 0 4px;
	}
	.is-hero .sir-n {
		font-size: clamp(56px, 24cqi, 168px);
	}
	.is-hero .sir-u {
		font-size: 24px;
	}
	.is-hero .sir-line {
		text-align: center;
	}
	.is-hero .sir-actions {
		align-self: stretch;
	}
	.is-hero .sir-tare {
		flex: 1 1 auto;
		min-height: 48px;
	}

	/* Wide two-column rows: room for bigger digits. */
	@container (min-width: 440px) {
		.sir:not(.is-hero) .sir-n {
			font-size: clamp(56px, 17cqi, 112px);
		}
	}
	@media (prefers-reduced-motion: reduce) {
		.sir-dot.is-reconnecting,
		.sir-dot.is-connecting {
			animation: none;
		}
		.sir-num {
			transition: none;
		}
		.sir-num.is-pulse {
			color: var(--fg-1);
		}
	}
</style>
