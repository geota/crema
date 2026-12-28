<script lang="ts">
	/**
	 * `ManualSteps` — a recipe's steps on Brew (brew modes §3,
	 * recipe-brew-page.md): each with its icon, or a tick once it is done, what
	 * it asks for or what was recorded at its end, and the current one
	 * highlighted ("Now"). The rows are made in `step-rows.ts`.
	 */
	import CheckIcon from 'phosphor-svelte/lib/CheckIcon';
	import { stepIcon } from '#lib/components/recipes/step-glyph.js';
	import type { StepRow } from './step-rows.js';

	let {
		items,
		current = null,
		follow = true
	}: {
		items: readonly StepRow[];
		/** The current step's index; `null` = none (the brew finished). */
		current?: number | null;
		/** Keep the current step in view. Off under the step's card, where it would scroll that card away. */
		follow?: boolean;
	} = $props();

	/** Keep the current step in view as the brew moves on. */
	function followCurrent(list: HTMLOListElement) {
		if (!follow) return;
		const i = current;
		const el = i == null ? null : list.children[i];
		if (el instanceof HTMLElement && typeof el.scrollIntoView === 'function') {
			el.scrollIntoView({ block: 'nearest' });
		}
	}
</script>

<section class="ms" aria-label="Recipe steps">
	<ol class="ms-list" {@attach followCurrent}>
		{#each items as row, i (i)}
			{@const now = i === current}
			{@const Glyph = stepIcon(row.kind)}
			<li class={['ms-step', { 'is-now': now, 'is-done': row.done }]} aria-current={now ? 'step' : undefined}>
				<span class="ms-i">
					{#if row.done}<CheckIcon aria-hidden="true" /><span class="sr-only">Done</span>{:else}<Glyph aria-hidden="true" />{/if}
				</span>
				<span class="ms-body">
					<b>{row.label}</b>
					{#if row.note}{' '}<span class="ms-note">{row.note}</span>{/if}
				</span>
				{#if row.status}
					<span class={['ms-badge', { 'is-quiet': !now }]}>{row.status}</span>
				{:else if now}
					<span class="ms-badge">Now</span>
				{/if}
				{#if row.amount}<span class="ms-amount">{row.amount}</span>{/if}
			</li>
		{/each}
	</ol>
</section>

<style>
	.ms {
		display: flex;
		flex-direction: column;
		min-height: 0;
		flex: 0 1 auto;
		background: var(--bg-surface);
		border-radius: 16px;
		box-shadow: inset 0 1px 0 rgba(var(--tint-rgb), 0.04);
		overflow: hidden;
	}
	.ms-list {
		list-style: none;
		margin: 0;
		padding: 8px 0;
		overflow-y: auto;
		min-height: 0;
		flex: 1 1 auto;
	}
	.ms-step {
		display: flex;
		align-items: center;
		gap: 12px;
		padding: 8px 16px;
		font-family: var(--font-sans);
		font-size: 13px;
		color: var(--fg-1);
	}
	.ms-step.is-now {
		background: rgba(var(--copper-rgb), 0.14);
		box-shadow: inset 3px 0 0 var(--copper-500);
	}
	.ms-i {
		flex: none;
		display: inline-flex;
		font-size: 18px;
		color: var(--fg-3);
	}
	.is-now .ms-i {
		color: var(--fg-accent);
	}
	.is-done .ms-i {
		color: var(--success);
	}
	.ms-body {
		flex: 1;
		min-width: 0;
		overflow-wrap: anywhere;
	}
	.ms-body b {
		font-weight: 600;
	}
	.ms-note {
		display: block;
		font-size: 12px;
		color: var(--fg-3);
		margin-top: 2px;
	}
	.ms-amount {
		flex: none;
		font-family: var(--font-mono);
		font-size: 13px;
		font-weight: 500;
		font-variant-numeric: tabular-nums;
		white-space: nowrap;
	}
	.is-done .ms-amount {
		color: var(--fg-2);
	}
	.ms-badge {
		flex: none;
		font-family: var(--font-sans);
		font-size: 10px;
		font-weight: 600;
		letter-spacing: 0.1em;
		text-transform: uppercase;
		color: var(--fg-accent);
	}
	.ms-badge.is-quiet {
		color: var(--fg-muted);
	}
</style>
