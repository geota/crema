<script lang="ts">
	/**
	 * `ManualSteps` — a recipe's steps on Brew (brew modes §3,
	 * recipe-brew-page.md): each with its icon, or a tick once it is done, what
	 * it asks for or what was recorded at its end, and the current one
	 * highlighted ("Now"). A row whose amount can change for this cup is one
	 * button, with a pencil (#1494). The rows are made in `step-rows.ts`.
	 */
	import CheckIcon from 'phosphor-svelte/lib/CheckIcon';
	import PencilSimpleIcon from 'phosphor-svelte/lib/PencilSimpleIcon';
	import type { Snippet } from 'svelte';
	import { stepIcon } from '#lib/components/recipes/step-glyph.js';
	import type { StepRow } from './step-rows.js';

	let {
		items,
		current = null,
		follow = true,
		shown = null,
		head
	}: {
		items: readonly StepRow[];
		/** The current step's index; `null` = none (the brew finished). */
		current?: number | null;
		/** Keep the current step in view, inside the list. */
		follow?: boolean;
		/** How many rows show at a time, from the current one, however tall the text; null for all that fit. */
		shown?: number | null;
		/** Above the steps, in their card. */
		head?: Snippet;
	} = $props();

	/**
	 * Keep the current step in view as the brew moves on. Only the list
	 * scrolls: `scrollIntoView` would take the page along, and with it what the
	 * page shows over the list.
	 */
	function followCurrent(list: HTMLOListElement) {
		const rows = [...list.children].slice(0, items.length) as HTMLElement[];
		const i = Math.max(0, current ?? 0);
		const place = () => {
			const n = shown === null ? 1 : Math.min(shown, rows.length);
			const seen = rows.slice(Math.min(i, rows.length - n)).slice(0, n);
			if (seen.length === 0) return;
			const { paddingTop, paddingBottom } = getComputedStyle(list);
			const pad = [parseFloat(paddingTop) || 0, parseFloat(paddingBottom) || 0];
			if (shown !== null) list.style.maxHeight = `${seen.reduce((h, r) => h + r.getBoundingClientRect().height, pad[0] + pad[1])}px`;
			if (!follow || current === null || current < 0) return;
			const box = list.getBoundingClientRect();
			const top = seen[0].getBoundingClientRect().top - pad[0] - box.top;
			const bottom = seen[n - 1].getBoundingClientRect().bottom + pad[1] - box.bottom;
			if (top < 0) list.scrollTop += top;
			else if (bottom > 0) list.scrollTop += Math.min(bottom, top);
		};
		place();
		if (shown === null || typeof ResizeObserver === 'undefined') return;
		const sizes = new ResizeObserver(place);
		for (const row of rows) sizes.observe(row);
		return () => sizes.disconnect();
	}
</script>

{#snippet body(row: StepRow, now: boolean)}
	{@const Glyph = stepIcon(row.kind)}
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
	{#if row.amount}<span class={['ms-amount', { 'is-changed': row.changed }]}>{row.amount}</span>{/if}
{/snippet}

<section class="ms" aria-label="Recipe steps">
	{#if head}<div class="ms-head">{@render head()}</div>{/if}
	<ol class="ms-list" {@attach followCurrent}>
		{#each items as row, i (i)}
			{@const now = i === current}
			<li class={['ms-step', { 'is-now': now, 'is-done': row.done, 'is-edit': row.edit }]} aria-current={now ? 'step' : undefined}>
				{#if row.edit}
					{@const edit = row.edit}
					<button
						type="button"
						class="ms-edit"
						aria-label={edit.label}
						aria-haspopup="dialog"
						onclick={(e) => {
							// Safari gives a tapped button no focus, and the sheet hands it back here.
							e.currentTarget.focus();
							edit.open();
						}}
					>
						{@render body(row, now)}
						<PencilSimpleIcon class="ms-pencil" aria-hidden="true" />
					</button>
				{:else}
					{@render body(row, now)}
				{/if}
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
	.ms-head {
		flex: none;
		border-bottom: 1px solid rgba(var(--tint-rgb), 0.08);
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
	.ms-step.is-edit {
		padding: 0;
	}
	.ms-edit {
		display: flex;
		flex: 1;
		align-items: center;
		gap: 12px;
		min-width: 0;
		min-height: 48px;
		padding: 8px 16px;
		border: 0;
		background: none;
		color: inherit;
		font: inherit;
		text-align: left;
		cursor: pointer;
	}
	.ms-edit:hover {
		background: rgba(var(--tint-rgb), 0.04);
	}
	.ms-edit:focus-visible {
		outline: none;
		box-shadow: inset 0 0 0 2px var(--copper-500);
	}
	.ms-edit :global(.ms-pencil) {
		flex: none;
		font-size: 14px;
		color: var(--fg-3);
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
	.ms-amount.is-changed {
		font-style: italic;
		color: var(--fg-accent);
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
