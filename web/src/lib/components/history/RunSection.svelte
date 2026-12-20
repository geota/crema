<script lang="ts">
	/**
	 * A history row's Recipe section (recipes-unified §4.6,
	 * designs/recipes/history.html): each step of its run asked against
	 * measured. Every line is the core's (`run_detail_view`). Make again only
	 * picks the recipe in Brew; nothing here starts anything.
	 */
	import ArrowRightIcon from 'phosphor-svelte/lib/ArrowRightIcon';
	import CaretRightIcon from 'phosphor-svelte/lib/CaretRightIcon';
	import CopyIcon from 'phosphor-svelte/lib/CopyIcon';
	import InfoIcon from 'phosphor-svelte/lib/InfoIcon';
	import PlayIcon from 'phosphor-svelte/lib/PlayIcon';
	import SplitButton, { type SplitButtonItem } from '#lib/components/shared/SplitButton.svelte';
	import { stepIcon } from '#lib/components/recipes/step-glyph.js';
	import type { RunDetailView } from '#lib/core/crema-core.js';

	let {
		view,
		rowId,
		phone = false,
		shotTime,
		onOpenShot,
		onMakeAgain,
		update = null,
		onSave = null,
		menu = []
	}: {
		view: RunDetailView;
		/** The open row: its own shot says "this shot". */
		rowId: string;
		phone?: boolean;
		/** When the run's shot `id` was pulled, "18:04"; null = not in the history. */
		shotTime: (id: string) => string | null;
		onOpenShot: (id: string) => void;
		onMakeAgain: () => void;
		/** "Update … from this"; null = not offered. */
		update?: { name: string; open: () => void } | null;
		/** Save as recipe, shown when Make again can't be. */
		onSave?: (() => void) | null;
		/** The wide ⋯; a phone keeps these in its bar's ⋮. */
		menu?: SplitButtonItem[];
	} = $props();

	/** A number stays on its unit's line: "29 s". */
	const unbroken = (text: string): string => text.replace(/(\d) (?=\S)/g, '$1\u00a0');
	const name = $derived(view.name || 'This recipe');
	const sub = $derived([view.partial ? null : view.status, ...view.facts].filter(Boolean).join(' · '));
	const deletedOn = $derived(
		view.deletedAt != null
			? ` on ${new Date(view.deletedAt).toLocaleDateString('en-GB', { day: 'numeric', month: 'short' })}`
			: ''
	);
	const save = $derived(view.makeAgain == null ? onSave : null);
	const wideMenu = $derived(phone ? [] : menu);
</script>

<section class={['rsec', { 'is-phone': phone }]} aria-label="Recipe" data-testid="run-section">
	<div class="rsec-head">
		<span class="t-eyebrow">Recipe</span>
		{#if view.name}
			<span class="rsec-name">
				<span class="rsec-name-text" title={view.name}>{view.name}</span>{#if view.status || sub}<span class="rsec-sub">·</span>{/if}
			</span>
		{/if}
		<span class="rsec-sub">
			{#if view.status && view.partial}<span class="rsec-partial">{view.status}</span>{/if}
			{sub}
		</span>
	</div>
	<div class="rsec-card">
		{#if view.parts.length > 0}
			<ol class="rsec-parts">
				{#each view.parts as p (p.number)}
					{@const Glyph = stepIcon(p.kind)}
					{@const time = p.shotId && p.shotId !== rowId ? shotTime(p.shotId) : null}
					<li class="rsec-part" data-testid="run-part">
						<span class="rsec-n">{p.number}</span>
						<span class="rsec-ic"><Glyph aria-hidden="true" /></span>
						<div class="rsec-text">
							<div class="rsec-t">{p.title}</div>
							<div class="rsec-v">{#each p.value as t, i (i)}<span class={{ quiet: t.quiet }}>{unbroken(t.text)}</span>{/each}</div>
							{#if p.note}<div class="rsec-s">{p.note}</div>{/if}
						</div>
						{#if p.shotId === rowId}
							<span class="rsec-this">this shot</span>
						{:else if p.shotId && time}
							{@const id = p.shotId}
							<button type="button" class="rsec-open" aria-label="Open the shot at {time}" onclick={() => onOpenShot(id)}>
								{time}<CaretRightIcon aria-hidden="true" />
							</button>
						{/if}
					</li>
				{/each}
			</ol>
		{/if}
		{#if view.deleted}
			<div class="rsec-notice" data-testid="run-deleted">
				<InfoIcon aria-hidden="true" />
				<span>
					<b>{name} was deleted</b>{deletedOn}. This run keeps a frozen copy{#if view.madeAs && !phone}{' '}of the recipe as it was made: {view.madeAs}{/if}.
				</span>
			</div>
		{/if}
		{#if view.makeAgain || update || save || wideMenu.length > 0}
			<div class="rsec-actions">
				{#if view.makeAgain}
					<button
						type="button"
						class="st-btn st-btn-secondary"
						onclick={onMakeAgain}
						title="Picks {name} in Brew. Nothing starts until you press Start."
						data-testid="make-again"
					>
						<PlayIcon aria-hidden="true" /> Make again
					</button>
				{/if}
				{#if update}
					<button
						type="button"
						class="st-btn st-btn-secondary"
						onclick={() => update.open()}
						aria-label="Update {update.name} from this"
						title="Choose what this cup should change in the recipe"
						data-testid="update-recipe-btn"
					>
						<ArrowRightIcon aria-hidden="true" />
						{phone ? 'Update…' : `Update ${update.name} from this`}
					</button>
				{/if}
				{#if save}
					<button
						type="button"
						class={['st-btn', view.deleted ? 'st-btn-primary' : 'st-btn-secondary']}
						onclick={() => save()}
						data-testid="run-save-as-recipe"
					>
						<CopyIcon aria-hidden="true" /> Save as recipe
					</button>
					{#if view.deleted && !phone}
						<span class="rsec-src">from the frozen copy · Make again needs the recipe</span>
					{/if}
				{/if}
				{#if wideMenu.length > 0}
					<span class="rsec-menu">
						<SplitButton menuOnly icon="" caretAriaLabel="Recipe options" title="Recipe options" menuHead="Recipe" onPrimary={() => {}} items={wideMenu} />
					</span>
				{/if}
			</div>
		{/if}
	</div>
</section>

<style>
	.rsec {
		display: flex;
		flex-direction: column;
		gap: 10px;
		min-width: 0;
	}
	.rsec-head {
		display: flex;
		flex-wrap: wrap;
		align-items: baseline;
		gap: 4px 5px;
	}
	.rsec-head .t-eyebrow {
		margin-right: 7px;
	}
	/* The dot stays on the name's line when the status wraps. */
	.rsec-name {
		display: inline-flex;
		align-items: baseline;
		gap: 5px;
		min-width: 0;
		max-width: 100%;
		font-size: 13.5px;
		font-weight: 600;
		color: var(--fg-1);
	}
	.rsec-name-text {
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.rsec-sub,
	.rsec-src {
		font-size: 12px;
		color: var(--fg-3);
	}
	.rsec-partial {
		margin-right: 4px;
		padding: 1px 8px;
		border-radius: var(--radius-pill);
		background: rgba(var(--warning-rgb), 0.14);
		color: var(--warning);
		font-size: 11px;
		font-weight: 600;
	}
	.rsec-card {
		border: 1px solid rgba(var(--tint-rgb), 0.05);
		border-radius: var(--radius-md);
		background: var(--bg-page);
	}
	.rsec-parts {
		margin: 0;
		padding: 0;
		list-style: none;
	}
	.rsec-part {
		display: grid;
		grid-template-columns: 16px 34px minmax(0, 1fr) auto;
		gap: 12px;
		align-items: start;
		padding: 12px 16px;
	}
	.rsec-part + .rsec-part,
	.rsec-parts + .rsec-notice,
	.rsec-parts + .rsec-actions,
	.rsec-notice + .rsec-actions {
		border-top: 1px solid rgba(var(--tint-rgb), 0.05);
	}
	.rsec-n {
		padding-top: 9px;
		font: 600 12px var(--font-mono);
		color: var(--fg-3);
	}
	.rsec-ic {
		display: grid;
		place-items: center;
		width: 34px;
		height: 34px;
		border-radius: 10px;
		background: rgba(var(--tint-rgb), 0.06);
		color: var(--fg-accent);
		font-size: 16px;
	}
	.rsec-t {
		font-size: 13.5px;
		font-weight: 600;
	}
	.rsec-v {
		margin-top: 3px;
		font-family: var(--font-mono);
		font-size: 12.5px;
		overflow-wrap: anywhere;
		white-space: pre-wrap;
	}
	.rsec-v .quiet {
		font-family: var(--font-sans);
		color: var(--fg-3);
	}
	.rsec-s {
		margin-top: 3px;
		font-size: 11.5px;
		color: var(--fg-3);
	}
	.rsec-this {
		padding-top: 9px;
		font-size: 11px;
		color: var(--fg-3);
	}
	.rsec-open {
		display: inline-flex;
		align-items: center;
		gap: 4px;
		min-height: 34px;
		padding: 0 6px;
		border: 0;
		border-radius: 10px;
		background: transparent;
		color: var(--fg-2);
		font-family: var(--font-mono);
		font-size: 12px;
		cursor: pointer;
	}
	.rsec-open:hover {
		background: rgba(var(--tint-rgb), 0.06);
	}
	.rsec-open:focus-visible {
		outline: none;
		box-shadow: var(--shadow-focus);
	}
	.rsec-notice {
		display: flex;
		gap: 10px;
		align-items: flex-start;
		padding: 12px 16px;
		font-size: 12.5px;
		line-height: 1.45;
		color: var(--fg-2);
	}
	.rsec-notice :global(svg) {
		flex: none;
		margin-top: 2px;
		color: var(--fg-3);
	}
	.rsec-actions {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 8px;
		padding: 12px 16px;
	}
	.rsec-menu {
		margin-left: auto;
	}
	.is-phone .rsec-card {
		border: 0;
		border-radius: 16px;
		background: var(--bg-surface);
	}
	.is-phone .rsec-part {
		gap: 10px;
		padding: 12px 14px;
	}
	.is-phone .rsec-open,
	.is-phone .st-btn {
		min-height: 48px;
	}
</style>
