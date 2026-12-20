<script lang="ts">
	/**
	 * Import a recipe (recipes-unified §7.3, designs/recipes/model.html screen 3):
	 * what becomes of each thing the file names, before anything is written. The
	 * rows and their words are the core's. Apply writes the recipe and any profile
	 * it brought along. Import never loads anything (A32).
	 */
	import type { Component } from 'svelte';
	import CheckIcon from 'phosphor-svelte/lib/CheckIcon';
	import InfoIcon from 'phosphor-svelte/lib/InfoIcon';
	import PlusIcon from 'phosphor-svelte/lib/PlusIcon';
	import WarningIcon from 'phosphor-svelte/lib/WarningIcon';
	import XIcon from 'phosphor-svelte/lib/XIcon';
	import type { CremaProfile } from '#lib/profiles/model.js';
	import {
		importApply,
		importLibrary,
		importPreview,
		isProfileMatch,
		mintProfileId,
		mintRecipeId,
		type ImportMatch,
		type RecipeDocJson
	} from '#lib/brew/recipe-doc.js';
	import { getRecipeStore } from '#lib/brew/recipes.svelte.js';
	import { getBeanStore } from '#lib/bean/store.svelte.js';
	import { getProfileStore } from '#lib/profiles/store.svelte.js';
	import MethodMark from '#lib/components/brewlog/MethodMark.svelte';
	import { ImportRowKind, StepKindName } from '#lib/core/crema-core.js';
	import { phoneLayout } from '#lib/shell/phone.svelte.js';
	import PhoneSheet from '#lib/shell/PhoneSheet.svelte';
	import { stepIcon } from './step-glyph.js';
	import { toast } from '#lib/components/shared/toast.svelte.js';

	let {
		text,
		fileName,
		onImported,
		onClose
	}: {
		text: string;
		fileName: string;
		/** The imported recipe; the caller may open it in the editor. */
		onImported?: (doc: RecipeDocJson) => void;
		onClose: () => void;
	} = $props();

	const recipes = getRecipeStore();
	const profiles = getProfileStore();
	const beans = getBeanStore();

	const ICONS: Record<ImportRowKind, Component> = {
		[ImportRowKind.Ok]: CheckIcon,
		[ImportRowKind.New]: PlusIcon,
		[ImportRowKind.Warn]: WarningIcon,
		[ImportRowKind.Drop]: XIcon,
		[ImportRowKind.Info]: InfoIcon
	};
	const KINDS: ReadonlySet<unknown> = new Set(Object.values(StepKindName));

	// svelte-ignore state_referenced_locally
	const preview = (() => {
		// Every recipe here, one this build can't read included.
		const rows = recipes.detailRows ?? [];
		const names = rows.filter((r) => r.deletedAt == null).map((r) => r.name ?? '');
		const ids = rows.map((r) => r.id);
		try {
			return { ok: true as const, preview: importPreview(text, importLibrary(names, ids)) };
		} catch (e) {
			return { ok: false as const, error: e instanceof Error ? e.message : String(e) };
		}
	})();

	/** The recipe's steps as the library's chain shows them. */
	const chain = preview.ok
		? preview.preview.steps.map((s, i) => ({
				icon: stepIcon(KINDS.has(s.kind) ? (s.kind as StepKindName) : undefined),
				text: preview.preview.summary?.chain?.[i]?.text
			}))
		: [];

	/** The user's pick per reference: an id, `''` for none, absent for the suggestion. */
	let picks = $state<Record<string, string>>(
		preview.ok ? Object.fromEntries(preview.preview.matches.map((m) => [m.key, m.suggestedId ?? ''])) : {}
	);

	function labelFor(m: ImportMatch): string {
		if (isProfileMatch(m)) return 'Profile';
		if (m.key === 'coffee') return 'Coffee';
		if (m.key === 'grinder') return 'Grinder';
		return 'Vessel';
	}

	function candidateName(m: ImportMatch, id: string): string {
		if (isProfileMatch(m)) return profiles.get(id)?.name ?? id;
		if (m.key === 'grinder') return beans.allGrinders.find((g) => g.id === id)?.name ?? id;
		return beans.containers.find((c) => c.id === id)?.name ?? id;
	}

	function noneLabel(m: ImportMatch): string {
		return isProfileMatch(m) ? 'Its own profile (a copy when the file has one)' : 'None';
	}

	function apply(): void {
		if (!preview.ok) return;
		try {
			const result = importApply(preview.preview, {
				recipeId: mintRecipeId(),
				nowMs: Date.now(),
				newProfileIds: preview.preview.matches.filter(isProfileMatch).map(() => mintProfileId()),
				// Only what the person changed: the importer settles the rest as its rows say.
				references: Object.fromEntries(
					preview.preview.matches
						.filter((m) => picks[m.key] !== (m.suggestedId ?? ''))
						.map((m) => [m.key, picks[m.key] || null])
				)
			});
			for (const p of result.profiles) profiles.save(p as CremaProfile);
			for (const r of result.recipes) if (!recipes.putDoc(r)) throw new Error("Couldn't write the library");
			const doc = result.recipes[0];
			toast.success(`${preview.preview.name} imported`);
			// The editor can't open a recipe this build can't read.
			if (doc && !preview.preview.needsNewerCrema) onImported?.(doc);
			onClose();
		} catch (e) {
			toast.error(e instanceof Error ? e.message : String(e));
		}
	}
</script>

{#snippet foot()}
	<div class="im-foot">
		<span class="im-never">Import never loads it on Brew</span>
		<button type="button" class="st-btn st-btn-secondary" onclick={onClose}>Cancel</button>
		<button type="button" class="st-btn st-btn-primary" onclick={apply} disabled={!preview.ok} data-testid="import-apply">Import</button>
	</div>
{/snippet}

<PhoneSheet
	open
	{onClose}
	title="Import recipe"
	subtitle={preview.ok ? `${fileName} · ${preview.preview.formatLabel}` : fileName}
	dialog={!phoneLayout.current}
	{foot}
>
	<div class="im" data-testid="recipe-import">
		{#if !preview.ok}
			<p class="im-error" role="alert" data-testid="import-error">{preview.error}</p>
		{:else}
			{@const p = preview.preview}
			<div class="im-top">
				<span class="im-icon"><MethodMark method={p.summary?.method || 'espresso'} size={26} /></span>
				<div>
					<div class="im-name" data-testid="import-name">{p.name}</div>
					<div class="im-chain">
						{#each chain as link, i (i)}
							{@const StepIcon = link.icon}
							<span class="im-link"><StepIcon aria-hidden="true" />{link.text ?? ''}</span>
						{/each}
					</div>
				</div>
			</div>
			<div class="im-head">
				<span class="im-eyebrow">How it matched</span>
				<span class="im-sub">Nothing is written until you import</span>
			</div>
			<ul class="im-rows">
				{#each p.rows as row, i (i)}
					{@const RowIcon = ICONS[row.kind]}
					<li class="im-row" data-kind={row.kind} data-testid="import-row">
						<span class="im-mark"><RowIcon aria-hidden="true" /></span>
						<span class="im-what">{row.what}</span>
						<span class="im-theirs">{row.theirs}</span>
						<span class="im-ours">{row.ours}</span>
					</li>
				{/each}
			</ul>
			{#if p.matches.length}
				<div class="im-eyebrow">Match to yours</div>
				{#each p.matches as m (m.key)}
					<label class="im-pick">
						<span class="im-l">{labelFor(m)}<span class="im-src">{m.name ?? ''}</span></span>
						<select bind:value={picks[m.key]} data-testid={`import-pick-${m.key}`}>
							<option value="">{noneLabel(m)}</option>
							{#each m.candidates as id (id)}
								<option value={id}>{candidateName(m, id)}{id === m.suggestedId ? ' (same)' : ''}</option>
							{/each}
						</select>
					</label>
				{/each}
			{/if}
		{/if}
	</div>
</PhoneSheet>

<style>
	.im {
		display: flex;
		flex-direction: column;
		gap: 10px;
		font-family: var(--font-sans);
		color: var(--fg-1);
	}
	.im-top {
		display: flex;
		align-items: center;
		gap: 14px;
		margin-bottom: 6px;
	}
	.im-icon {
		flex: none;
		display: flex;
		align-items: center;
		justify-content: center;
		width: 48px;
		height: 48px;
		border-radius: var(--radius-md);
		background: rgba(var(--tint-rgb), 0.05);
		color: var(--fg-accent);
	}
	.im-name {
		font-family: var(--font-serif);
		font-size: 24px;
		line-height: 1.2;
		overflow-wrap: anywhere;
	}
	.im-chain {
		display: flex;
		flex-wrap: wrap;
		gap: 2px 14px;
		margin-top: 4px;
		font-size: 12.5px;
		color: var(--fg-2);
	}
	.im-link {
		display: inline-flex;
		align-items: center;
		gap: 5px;
	}
	.im-head {
		display: flex;
		flex-wrap: wrap;
		align-items: baseline;
		gap: 2px 10px;
	}
	.im-eyebrow {
		font-size: 11px;
		font-weight: 700;
		letter-spacing: 0.12em;
		text-transform: uppercase;
		color: var(--fg-3);
	}
	.im-sub {
		font-size: 12px;
		color: var(--fg-3);
	}
	.im-rows {
		margin: 0;
		padding: 0;
		list-style: none;
		border: 1px solid rgba(var(--tint-rgb), 0.08);
		border-radius: var(--radius-md);
		background: rgba(var(--tint-rgb), 0.03);
	}
	.im-row {
		display: grid;
		grid-template-columns: 20px 96px 1fr minmax(0, 230px);
		gap: 4px 12px;
		align-items: start;
		padding: 11px 16px;
		font-size: 13px;
		line-height: 1.4;
	}
	.im-row + .im-row {
		border-top: 1px solid rgba(var(--tint-rgb), 0.06);
	}
	.im-mark {
		display: flex;
		margin-top: 1px;
		font-size: 16px;
		color: var(--fg-3);
	}
	.im-row[data-kind='ok'] .im-mark {
		color: var(--success);
	}
	.im-row[data-kind='new'] .im-mark {
		color: var(--fg-2);
	}
	.im-what {
		font-size: 12px;
		font-weight: 600;
		color: var(--fg-3);
	}
	.im-theirs {
		font-weight: 500;
		overflow-wrap: anywhere;
	}
	.im-ours {
		font-size: 12px;
		text-align: right;
		overflow-wrap: anywhere;
		color: var(--fg-2);
	}
	.im-row[data-kind='warn'] :is(.im-mark, .im-ours) {
		color: var(--warning);
	}
	/* Too narrow for four columns: what becomes of it goes under what it is. */
	@media (max-width: 600px) {
		.im-row {
			grid-template-columns: 20px 76px 1fr;
		}
		.im-ours {
			grid-column: 3;
			text-align: left;
		}
	}
	.im-pick {
		display: flex;
		align-items: center;
		gap: 12px;
	}
	.im-l {
		width: 140px;
		flex: none;
		display: flex;
		flex-direction: column;
		font-size: 14px;
	}
	.im-src {
		font-size: 11px;
		color: var(--fg-3);
	}
	.im-pick select {
		flex: 1;
		min-width: 0;
		font: inherit;
		color: var(--fg-1);
		background: rgba(var(--tint-rgb), 0.05);
		border: 1px solid rgba(var(--tint-rgb), 0.14);
		border-radius: var(--radius-sm);
		padding: 8px;
	}
	.im-error {
		margin: 0;
		color: var(--danger);
	}
	.im-foot {
		display: flex;
		align-items: center;
		gap: 10px;
	}
	.im-never {
		flex: 1;
		font-size: 12px;
		color: var(--fg-3);
	}
	.im-foot .st-btn {
		min-height: 40px;
		font-size: 13px;
	}
	.im-foot .st-btn:disabled {
		opacity: 0.45;
		cursor: default;
	}
</style>
