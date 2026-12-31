<script lang="ts">
	/**
	 * `ProfileChooser` — the recipe Shot step's profile chooser, drawn inside
	 * the step sheet in place of its fields. A search box, one row of chips
	 * (All, Used lately, Pinned, then the library's facets), then "Used
	 * lately" and every other profile A to Z, each with its curve; the step's
	 * profile is ticked. What shows and in what order is the core's
	 * (`profile_chooser_view`): this component only draws it.
	 *
	 * On a phone a tap chooses. On a wide screen a tap (or ↑ ↓) highlights a
	 * row and the preview beside the list shows its curve and numbers; Use
	 * this profile (or Enter, or a double click) chooses.
	 */
	import CheckIcon from 'phosphor-svelte/lib/CheckIcon';
	import MagnifyingGlassIcon from 'phosphor-svelte/lib/MagnifyingGlassIcon';
	import StarIcon from 'phosphor-svelte/lib/StarIcon';
	import XCircleIcon from 'phosphor-svelte/lib/XCircleIcon';
	import FilterPills from '#lib/components/shared/FilterPills.svelte';
	import ProfilePreview from '#lib/components/profiles/ProfilePreview.svelte';
	import { profileChooserView, profileSubline as sub } from '#lib/profiles/library-view.js';
	import { preinfusionSeconds, type CremaProfile } from '#lib/profiles/index.js';

	let {
		profiles,
		selectedId,
		wide = false,
		onChoose
	}: {
		/** The library (`store.all`). */
		profiles: readonly CremaProfile[];
		/** The profile the step holds now. */
		selectedId: string | null;
		/** Two panes: the list and a preview of the highlighted profile. */
		wide?: boolean;
		onChoose: (profile: CremaProfile) => void;
	} = $props();

	let text = $state('');
	let chip = $state<string | null>(null);
	let highlighted = $state<string | null>(null);

	const view = $derived(profileChooserView(profiles, { chip: chip ?? undefined, text, selectedId: selectedId ?? undefined }));
	const byId = $derived(new Map(profiles.map((p) => [p.id, p])));
	const recent = $derived(view.recentIds.flatMap((id) => byId.get(id) ?? []));
	const rest = $derived(view.ids.flatMap((id) => byId.get(id) ?? []));
	/** Every row in display order, for ↑ ↓. */
	const rows = $derived([...recent, ...rest]);
	/** The previewed profile: the highlighted row, else the step's, else the first. */
	const previewed = $derived(
		(highlighted && byId.get(highlighted)) || (selectedId && rows.find((p) => p.id === selectedId)) || rows[0] || null
	);
	const restLabel = $derived(
		recent.length ? 'All profiles' : `${rest.length} ${text.trim() ? (rest.length === 1 ? 'match' : 'matches') : rest.length === 1 ? 'profile' : 'profiles'}`
	);

	function pick(p: CremaProfile): void {
		if (wide) highlighted = p.id;
		else onChoose(p);
	}

	function onSearchKey(e: KeyboardEvent): void {
		if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
			e.preventDefault();
			if (!rows.length) return;
			const at = rows.findIndex((p) => p.id === previewed?.id);
			const next = e.key === 'ArrowDown' ? Math.min(rows.length - 1, at + 1) : Math.max(0, at - 1);
			highlighted = rows[next].id;
			document.getElementById(`pc-row-${rows[next].id}`)?.scrollIntoView?.({ block: 'nearest' });
		} else if (e.key === 'Enter') {
			e.preventDefault();
			const p = wide ? previewed : (rows[0] ?? null);
			if (p) onChoose(p);
		}
	}

	/** Focus the search box when the chooser opens. */
	function autofocus(node: HTMLInputElement): void {
		node.focus();
	}
</script>

{#snippet row(p: CremaProfile)}
	<button
		type="button"
		id={`pc-row-${p.id}`}
		class="pc-row"
		class:is-hi={wide && previewed?.id === p.id}
		aria-current={p.id === selectedId ? 'true' : undefined}
		data-testid="profile-chooser-row"
		onclick={() => pick(p)}
		ondblclick={() => onChoose(p)}
	>
		<span class="pc-spark"><ProfilePreview segments={p.segments} active={p.id === selectedId} compact /></span>
		<span class="pc-tx">
			<span class="pc-nm">{#if p.pinned}<StarIcon class="pc-pin" weight="fill" aria-label="Favorite" />{/if}<span class="pc-nm-tx">{p.name}</span></span>
			<span class="pc-sub">{sub(p)}</span>
		</span>
		{#if p.id === selectedId}<CheckIcon class="pc-ck" aria-label="In this step" />{/if}
	</button>
{/snippet}

<div class="pc" class:is-wide={wide} data-testid="profile-chooser">
	<div class="pc-list">
		<label class="pc-search">
			<MagnifyingGlassIcon aria-hidden="true" />
			<input
				use:autofocus
				bind:value={text}
				onkeydown={onSearchKey}
				placeholder="Search profiles, authors, notes"
				aria-label="Search profiles"
				aria-controls="pc-rows"
			/>
			{#if text}
				<button type="button" class="pc-clear" aria-label="Clear search" onclick={() => (text = '')}><XCircleIcon aria-hidden="true" /></button>
			{/if}
		</label>
		{#if view.chips.length}
			<div class="pc-chips">
				<FilterPills
					pills={view.chips.map((c) => ({ id: c.id, label: c.label, count: c.count, selected: c.selected }))}
					onclick={(id) => {
						chip = id === 'all' ? null : id;
						highlighted = null;
					}}
				/>
			</div>
		{/if}
		<div class="pc-rows" id="pc-rows">
			{#if recent.length}
				<h4 class="pc-sec">Used lately</h4>
				{#each recent as p (p.id)}{@render row(p)}{/each}
			{/if}
			{#if rest.length}
				<h4 class="pc-sec">{restLabel}{#if recent.length}<span>A–Z</span>{/if}</h4>
				{#each rest as p (p.id)}{@render row(p)}{/each}
			{:else if !recent.length}
				<p class="pc-empty">
					{text.trim() ? `No profile matches “${text.trim()}”.` : 'No profiles here.'}
					{#if text}<button type="button" onclick={() => (text = '')}>Clear search</button>{/if}
				</p>
			{/if}
		</div>
	</div>
	{#if wide && previewed}
		<aside class="pc-preview" aria-label="Preview">
			<span class="pc-psub">{sub(previewed)}</span>
			<h4 class="pc-pname">{previewed.name}</h4>
			<div class="pc-chart"><ProfilePreview segments={previewed.segments} preinf={preinfusionSeconds(previewed)} active /></div>
			<dl class="pc-facts">
				<div><dt>Pre-infusion</dt><dd>{Math.round(preinfusionSeconds(previewed))} s</dd></div>
				<div><dt>Temperature</dt><dd>{previewed.brewTemp.toFixed(1)} °C</dd></div>
				<div><dt>Dose</dt><dd>{previewed.dose.toFixed(1)} g</dd></div>
				<div><dt>Yield</dt><dd>{previewed.yieldOut.toFixed(1)} g</dd></div>
			</dl>
			<button type="button" class="pc-use" onclick={() => onChoose(previewed)}>
				{previewed.id === selectedId ? 'Keep this profile' : 'Use this profile'}
			</button>
		</aside>
	{/if}
</div>

<style>
	.pc {
		display: flex;
		flex-direction: column;
		min-height: 0;
		flex: 1;
	}
	.pc.is-wide {
		display: grid;
		grid-template-columns: minmax(0, 1fr) 340px;
		gap: 18px;
	}
	.pc-list {
		display: flex;
		flex-direction: column;
		min-height: 0;
	}
	.pc-search {
		display: flex;
		align-items: center;
		gap: 8px;
		height: 44px;
		padding: 0 6px 0 12px;
		border-radius: var(--radius-sm);
		background: rgba(var(--tint-rgb), 0.05);
		border: 1px solid rgba(var(--tint-rgb), 0.14);
		color: var(--fg-3);
		flex: none;
	}
	.pc-search:focus-within {
		border-color: var(--copper-500);
	}
	.pc-search input {
		flex: 1;
		min-width: 0;
		font: inherit;
		font-size: 15px;
		color: var(--fg-1);
		background: transparent;
		border: 0;
		outline: none;
	}
	.pc-search input:focus-visible {
		outline: none;
		box-shadow: none;
	}
	.pc-clear {
		display: grid;
		place-items: center;
		width: 32px;
		height: 32px;
		background: transparent;
		border: 0;
		color: var(--fg-3);
		font-size: 18px;
		cursor: pointer;
	}
	.pc-chips {
		padding: 10px 0 4px;
		flex: none;
	}
	.pc-rows {
		overflow-y: auto;
		min-height: 0;
		display: flex;
		flex-direction: column;
	}
	.pc-sec {
		display: flex;
		justify-content: space-between;
		margin: 12px 2px 4px;
		font-size: 11.5px;
		font-weight: 600;
		letter-spacing: 0.06em;
		text-transform: uppercase;
		color: var(--fg-3);
	}
	.pc-sec span {
		text-transform: none;
		letter-spacing: 0;
		font-weight: 500;
	}
	.pc-row {
		display: flex;
		align-items: center;
		gap: 12px;
		padding: 8px;
		border: 0;
		border-radius: var(--radius-sm);
		background: transparent;
		color: inherit;
		font: inherit;
		text-align: left;
		cursor: pointer;
		min-height: 52px;
	}
	.pc-row:hover,
	.pc-row.is-hi {
		background: rgba(var(--tint-rgb), 0.07);
	}
	.pc-spark {
		width: 64px;
		height: 32px;
		flex: none;
	}
	.pc-tx {
		flex: 1;
		min-width: 0;
		display: flex;
		flex-direction: column;
	}
	.pc-nm {
		display: flex;
		align-items: center;
		gap: 5px;
		min-width: 0;
		font-size: 15px;
		font-weight: 500;
		color: var(--fg-1);
	}
	.pc-nm-tx {
		white-space: nowrap;
		overflow: hidden;
		text-overflow: ellipsis;
	}
	.pc-sub {
		font-size: 12.5px;
		color: var(--fg-3);
		white-space: nowrap;
		overflow: hidden;
		text-overflow: ellipsis;
	}
	.pc-row :global(.pc-pin) {
		color: var(--copper-400);
		font-size: 13px;
		flex: none;
	}
	.pc-row :global(.pc-ck) {
		color: var(--copper-400);
		font-size: 18px;
		flex: none;
	}
	.pc-empty {
		margin: 18px 4px;
		color: var(--fg-2);
		font-size: 14px;
	}
	.pc-empty button {
		background: transparent;
		border: 0;
		color: var(--copper-400);
		font: inherit;
		text-decoration: underline;
		cursor: pointer;
	}
	.pc-preview {
		display: flex;
		flex-direction: column;
		gap: 10px;
		padding: 16px;
		border-radius: var(--radius-lg);
		background: rgba(var(--tint-rgb), 0.05);
		min-height: 0;
	}
	.pc-psub {
		font-size: 13px;
		color: var(--fg-3);
	}
	.pc-pname {
		margin: 0;
		font-family: var(--font-serif);
		font-size: 21px;
		font-weight: 500;
	}
	.pc-chart {
		height: 150px;
	}
	.pc-facts {
		display: grid;
		grid-template-columns: 1fr 1fr;
		gap: 10px 16px;
		margin: 0;
	}
	.pc-facts dt {
		font-size: 11.5px;
		letter-spacing: 0.05em;
		text-transform: uppercase;
		color: var(--fg-3);
	}
	.pc-facts dd {
		margin: 2px 0 0;
		font-family: var(--font-mono);
		font-size: 16px;
		color: var(--fg-1);
	}
	.pc-use {
		margin-top: auto;
		height: 46px;
		border: 0;
		border-radius: 999px;
		background: var(--copper-500);
		color: var(--fg-on-accent);
		font: inherit;
		font-weight: 600;
		cursor: pointer;
	}
</style>
