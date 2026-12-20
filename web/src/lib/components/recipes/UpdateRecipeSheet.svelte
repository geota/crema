<script lang="ts">
	/**
	 * "Update … from this" (recipes-unified §4.6, designs/recipes/history.html):
	 * what one run did differently from its recipe. The rows, their ticks and
	 * the edit are the core's. Nothing is written until Update recipe, which is
	 * one save with one Undo.
	 */
	import { untrack } from 'svelte';
	import ArrowRightIcon from 'phosphor-svelte/lib/ArrowRightIcon';
	import InfoIcon from 'phosphor-svelte/lib/InfoIcon';
	import XIcon from 'phosphor-svelte/lib/XIcon';
	import {
		applyRecipeUpdate,
		editRecipe,
		recipeUpdateDiff,
		refusalText,
		runShotIds,
		type RunRecordJson
	} from '#lib/brew/recipe-doc.js';
	import { getRecipeStore } from '#lib/brew/recipes.svelte.js';
	import type { RecipeUpdateDiff } from '#lib/core/crema-core.js';
	import { toast } from '#lib/components/shared/toast.svelte.js';

	let {
		run,
		shots,
		from,
		onClose
	}: {
		run: RunRecordJson;
		/** The run's shot rows that are still in the history. */
		shots: readonly unknown[];
		/** When it was made: "07:41". */
		from: string;
		onClose: () => void;
	} = $props();

	const recipes = getRecipeStore();
	const gone = 'This recipe was deleted';
	const message = (e: unknown): string => (e instanceof Error ? e.message : String(e));

	function differences(): RecipeUpdateDiff {
		const doc = recipes.doc(run.recipeId);
		if (!doc) throw new Error(gone);
		return recipeUpdateDiff(doc, run, shots);
	}

	let error = $state<string | null>(null);
	let diff = $state.raw<RecipeUpdateDiff>({ rows: [] });
	let ticked = $state<boolean[]>([]);
	function show(next: RecipeUpdateDiff): void {
		diff = next;
		ticked = next.rows.map((r) => r.defaultTicked);
	}
	untrack(() => {
		try {
			show(differences());
		} catch (e) {
			error = message(e);
		}
	});

	const name = $derived(String(recipes.doc(run.recipeId)?.name || run.recipeName || 'recipe'));
	const shotGone = $derived.by(() => {
		const here = new Set(shots.map((s) => (s as { id?: unknown } | null)?.id));
		return runShotIds(run).some((id) => !here.has(id));
	});

	function update(): void {
		try {
			const now = differences();
			// Edited on another screen or tab since: show what differs now first.
			if (JSON.stringify(now) !== JSON.stringify(diff)) {
				show(now);
				toast.info(`${name} has changed. Check the list again.`);
				return;
			}
			const id = run.recipeId;
			const label = name;
			const edit = applyRecipeUpdate(recipes.doc(id)!, diff, ticked);
			if (edit.refused) throw new Error(refusalText(edit.refused));
			if (!recipes.putDoc(edit.doc)) throw new Error("Couldn't write the library");
			const savedAt = recipes.doc(id)?.updatedAt;
			const undo = edit.undo;
			if (undo) {
				toast.action(`${label} updated`, 'Undo', () => {
					const doc = recipes.doc(id);
					if (!doc) return toast.error(`${label} was deleted`);
					// Putting the old values back would lose the later edit.
					if (doc.updatedAt !== savedAt) return toast.error(`${label} was changed after that, so it wasn't undone`);
					const back = editRecipe(doc, undo);
					if (back.refused || !recipes.putDoc(back.doc)) toast.error("Couldn't undo the update");
				});
			}
			onClose();
		} catch (e) {
			toast.error(message(e));
		}
	}

	let panel = $state<HTMLElement | null>(null);
	$effect(() => {
		const opener = document.activeElement instanceof HTMLElement ? document.activeElement : null;
		panel?.focus();
		return () => {
			if (opener?.isConnected) opener.focus();
		};
	});
	function onKey(e: KeyboardEvent): void {
		if (e.key === 'Escape') {
			e.preventDefault();
			onClose();
		}
	}
</script>

<svelte:window onkeydown={onKey} />

<div class="up-scrim" onclick={onClose} role="presentation"></div>
<div class="up" role="dialog" aria-modal="true" aria-labelledby="up-title" tabindex="-1" bind:this={panel} data-testid="update-recipe">
	<header class="up-head">
		<h3 id="up-title">Update {name} <span>from {from}</span></h3>
		<button type="button" class="up-x" onclick={onClose} aria-label="Close"><XIcon aria-hidden="true" /></button>
	</header>
	<div class="up-body">
		{#if error}
			<p class="up-error">{error}</p>
		{:else}
			<div>
				<div class="up-title">What changes</div>
				<div class="up-sub">Tick what this cup should teach the recipe</div>
			</div>
			{#if diff.rows.length > 0}
				<div class="up-rows">
					{#each diff.rows as row, i (i)}
						<label class="up-row" data-testid="update-row">
							<input type="checkbox" bind:checked={ticked[i]} />
							<span class="up-k">{row.label}</span>
							<span class="up-v">
								<s>{row.from}</s>
								<ArrowRightIcon aria-label="to" />
								<b>{row.to}</b>
								<span class="up-note">{row.note}</span>
							</span>
						</label>
					{/each}
				</div>
			{:else}
				<p class="up-none">Nothing to change from this cup.</p>
			{/if}
			{#if shotGone}
				<div class="up-info"><InfoIcon aria-hidden="true" /><span>A shot of this run isn’t in History any more, so its dose and yield aren’t listed.</span></div>
			{/if}
			{#if diff.note}
				<div class="up-info" data-testid="update-note"><InfoIcon aria-hidden="true" /><span>{diff.note}</span></div>
			{/if}
		{/if}
	</div>
	<footer class="up-foot">
		<button type="button" class="st-btn st-btn-secondary" onclick={onClose}>Cancel</button>
		<button type="button" class="st-btn st-btn-primary" onclick={update} disabled={!ticked.some(Boolean)} data-testid="update-recipe-save">
			Update recipe
		</button>
	</footer>
</div>

<style>
	.up-scrim {
		position: fixed;
		inset: 0;
		background: rgba(var(--scrim-rgb, 0, 0, 0), 0.55);
		z-index: 74;
	}
	.up {
		position: fixed;
		top: 50%;
		left: 50%;
		transform: translate(-50%, -50%);
		width: min(600px, calc(100vw - 24px));
		max-height: calc(100dvh - 48px);
		background: var(--bg-page);
		border: 1px solid rgba(var(--tint-rgb), 0.14);
		border-radius: var(--radius-lg);
		z-index: 75;
		display: flex;
		flex-direction: column;
		box-shadow: var(--shadow-lg);
		outline: none;
	}
	.up-head {
		display: flex;
		align-items: center;
		justify-content: space-between;
		padding: 18px 20px 6px;
	}
	.up-head h3 {
		margin: 0;
		font-family: var(--font-serif);
		font-weight: 500;
		font-size: 22px;
	}
	.up-head h3 span {
		font-family: var(--font-sans, inherit);
		font-size: 12px;
		color: var(--fg-3);
		margin-left: 6px;
	}
	.up-x {
		background: transparent;
		border: 0;
		color: var(--fg-3);
		font-size: 18px;
		cursor: pointer;
	}
	.up-body {
		overflow-y: auto;
		padding: 6px 20px 12px;
		display: flex;
		flex-direction: column;
		gap: 14px;
	}
	.up-title {
		font-size: 15px;
		font-weight: 600;
	}
	.up-sub,
	.up-none {
		margin: 0;
		font-size: 12.5px;
		color: var(--fg-3);
	}
	.up-rows {
		border: 1px solid rgba(var(--tint-rgb), 0.08);
		border-radius: var(--radius-md);
		background: rgba(var(--tint-rgb), 0.03);
	}
	.up-row {
		display: grid;
		grid-template-columns: 28px 120px 1fr;
		gap: 10px;
		align-items: center;
		padding: 12px 18px;
		cursor: pointer;
	}
	.up-row + .up-row {
		border-top: 1px solid rgba(var(--tint-rgb), 0.06);
	}
	.up-row input {
		width: 20px;
		height: 20px;
		margin: 0;
		accent-color: var(--copper-500);
	}
	.up-k {
		font-size: 13px;
		font-weight: 500;
	}
	.up-v {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 4px 8px;
		font-family: var(--font-mono);
		font-size: 13px;
	}
	.up-v s {
		color: var(--fg-3);
	}
	.up-v b {
		font-weight: 500;
	}
	.up-note {
		font-family: var(--font-sans);
		font-size: 12px;
		color: var(--fg-3);
	}
	.up-info {
		display: flex;
		gap: 10px;
		align-items: flex-start;
		font-size: 12.5px;
		line-height: 1.45;
		color: var(--fg-2);
		padding: 10px 12px;
		border-radius: 12px;
		background: rgba(var(--tint-rgb), 0.05);
	}
	.up-info :global(svg) {
		flex: none;
		margin-top: 2px;
		color: var(--fg-3);
	}
	.up-error {
		color: var(--danger);
	}
	.up-foot {
		display: flex;
		justify-content: flex-end;
		gap: 10px;
		padding: 12px 20px 18px;
	}
	@media (max-width: 480px) {
		.up-row {
			grid-template-columns: 28px 84px 1fr;
			padding: 12px;
		}
	}
</style>
