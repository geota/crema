<script lang="ts">
	/**
	 * Import a recipe (recipes-unified §7.3): a Crema share file, a DSx2
	 * favourite or a Decenza recipe. The core's preview names the recipe
	 * (a clash gets "(2)"), what it couldn't map, and each reference with
	 * this library's candidates; the profile is the one that matters. Apply
	 * writes the recipe and any profile it brought along. Import never
	 * loads anything (A32).
	 */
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

	const FORMATS: Record<string, string> = {
		crema: 'Crema format',
		dsx2: 'DSx2 favourite',
		decenza: 'Decenza recipe',
		decaid: 'decaid workflow',
		xbloom: 'xBloom recipe'
	};

	// svelte-ignore state_referenced_locally
	const preview = (() => {
		const names = [...recipes.all.map((r) => r.name), ...recipes.docOnlyRows.map((r) => r.name), ...recipes.builtins.map((r) => r.name)];
		const ids = [...recipes.all.map((r) => r.id), ...recipes.docOnlyRows.map((r) => r.id), ...recipes.builtins.map((r) => r.id)];
		try {
			return { ok: true as const, preview: importPreview(text, importLibrary(names, ids)) };
		} catch (e) {
			return { ok: false as const, error: e instanceof Error ? e.message : String(e) };
		}
	})();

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
				references: Object.fromEntries(Object.entries(picks).map(([k, v]) => [k, v === '' ? null : v]))
			});
			for (const p of result.profiles) profiles.save(p as CremaProfile);
			for (const r of result.recipes) recipes.putDoc(r);
			const doc = result.recipes[0];
			toast.success(`${preview.preview.name} imported`);
			if (doc) onImported?.(doc);
			onClose();
		} catch (e) {
			toast.error(e instanceof Error ? e.message : String(e));
		}
	}

	function onKey(e: KeyboardEvent): void {
		if (e.key === 'Escape') {
			e.preventDefault();
			onClose();
		}
	}
</script>

<svelte:window onkeydown={onKey} />

<div class="im-scrim" onclick={onClose} onkeydown={onKey} role="button" tabindex="-1" aria-label="Close"></div>
<div class="im" role="dialog" aria-modal="true" aria-labelledby="im-title" tabindex="-1" data-testid="recipe-import">
	<header class="im-head">
		<h3 id="im-title">Import recipe</h3>
		<button class="im-x" onclick={onClose} aria-label="Close"><XIcon aria-hidden="true" /></button>
	</header>
	<div class="im-body">
		<div class="im-file">{fileName}</div>
		{#if !preview.ok}
			<p class="im-error" data-testid="import-error">{preview.error}</p>
		{:else}
			{@const p = preview.preview}
			<div class="im-name">{p.name}</div>
			<div class="im-meta">{FORMATS[p.format] ?? p.format} · {p.steps.length} {p.steps.length === 1 ? 'step' : 'steps'}</div>
			{#if p.clashes.length}
				<p class="im-note">You already have "{p.clashes[0]}", so this one is "{p.name}".</p>
			{/if}
			{#if p.needsNewerCrema}
				<p class="im-warn">Needs a newer Crema to run. It is kept whole and listed, but can't be picked yet.</p>
			{/if}
			{#if p.skipNote}
				<p class="im-warn" data-testid="import-skips">{p.skipNote}</p>
			{/if}
			{#if p.unknownParts.length}
				<p class="im-note">Not used: {p.unknownParts.join(', ')}.</p>
			{/if}
			{#if p.matches.length}
				<div class="im-eyebrow">Match to yours</div>
				{#each p.matches as m (m.key)}
					<label class="im-row">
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
			<p class="im-note">Importing adds it to Recipes. Nothing loads on the machine.</p>
		{/if}
	</div>
	<footer class="im-foot">
		<button class="im-btn" onclick={onClose}>Cancel</button>
		<button class="im-btn im-primary" onclick={apply} disabled={!preview.ok} data-testid="import-apply">Import</button>
	</footer>
</div>

<style>
	.im-scrim {
		position: fixed;
		inset: 0;
		background: rgba(var(--scrim-rgb, 0, 0, 0), 0.55);
		z-index: 74;
	}
	.im {
		position: fixed;
		top: 50%;
		left: 50%;
		transform: translate(-50%, -50%);
		width: min(560px, calc(100vw - 24px));
		max-height: calc(100dvh - 48px);
		background: var(--bg-page);
		border: 1px solid rgba(var(--tint-rgb), 0.14);
		border-radius: var(--radius-lg);
		z-index: 75;
		display: flex;
		flex-direction: column;
		box-shadow: var(--shadow-lg);
	}
	.im-head {
		display: flex;
		align-items: center;
		justify-content: space-between;
		padding: 18px 20px 6px;
	}
	.im-head h3 {
		margin: 0;
		font-family: var(--font-serif);
		font-weight: 500;
		font-size: 22px;
	}
	.im-x {
		background: transparent;
		border: 0;
		color: var(--fg-3);
		font-size: 18px;
		cursor: pointer;
	}
	.im-body {
		overflow-y: auto;
		padding: 4px 20px 12px;
		display: flex;
		flex-direction: column;
		gap: 8px;
	}
	.im-file {
		font-family: var(--font-mono);
		font-size: 12px;
		color: var(--fg-3);
	}
	.im-name {
		font-family: var(--font-serif);
		font-size: 24px;
	}
	.im-meta {
		font-size: 13px;
		color: var(--fg-2);
	}
	.im-eyebrow {
		margin-top: 8px;
		font-size: 10px;
		letter-spacing: 0.12em;
		text-transform: uppercase;
		color: var(--fg-2);
	}
	.im-row {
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
	.im-row select {
		flex: 1;
		min-width: 0;
		font: inherit;
		color: var(--fg-1);
		background: rgba(var(--tint-rgb), 0.05);
		border: 1px solid rgba(var(--tint-rgb), 0.14);
		border-radius: var(--radius-sm);
		padding: 8px;
	}
	.im-note {
		margin: 0;
		font-size: 13px;
		color: var(--fg-3);
	}
	.im-warn {
		margin: 0;
		font-size: 13px;
		color: var(--warning);
	}
	.im-error {
		color: var(--danger);
	}
	.im-foot {
		display: flex;
		justify-content: flex-end;
		gap: 10px;
		padding: 12px 20px 18px;
	}
	.im-btn {
		font: inherit;
		font-size: 14px;
		padding: 8px 16px;
		border-radius: 999px;
		border: 1px solid rgba(var(--tint-rgb), 0.18);
		background: transparent;
		color: var(--fg-1);
		cursor: pointer;
	}
	.im-btn:disabled {
		opacity: 0.45;
		cursor: default;
	}
	.im-primary {
		background: var(--copper-500);
		border-color: var(--copper-500);
		color: var(--fg-on-accent);
	}
</style>
