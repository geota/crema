<script lang="ts">
	/**
	 * Save as recipe's Includes sheet (recipes-unified §6.1,
	 * designs/recipes/save.html). The core's plan lists what the shot, hand
	 * brew or run offers, each row ticked or not as the core says; the rows
	 * are drawn through the editor's view of the whole plan, so they read
	 * as the editor does. It saves targets, not what was poured. Saving from
	 * History never loads anything (A32).
	 */
	import CheckIcon from 'phosphor-svelte/lib/CheckIcon';
	import XIcon from 'phosphor-svelte/lib/XIcon';
	import {
		editRecipe,
		editorView,
		mintRecipeId,
		recipeFromPlan,
		saveAsRecipePlan,
		suggestionText,
		type RecipeDocJson,
		type SaveSource
	} from '#lib/brew/recipe-doc.js';
	import { methodLabel } from '#lib/brew/methods.js';
	import { getRecipeStore } from '#lib/brew/recipes.svelte.js';
	import { toast } from '#lib/components/shared/toast.svelte.js';
	import { stepIcon } from './step-glyph.js';

	let {
		source,
		from,
		onSaved,
		onClose
	}: {
		source: SaveSource;
		/** "the shot at 07:41", for the sheet's title. */
		from: string;
		/** The saved recipe; the caller may open it in the editor. */
		onSaved?: (doc: RecipeDocJson) => void;
		onClose: () => void;
	} = $props();

	const id = mintRecipeId();
	// svelte-ignore state_referenced_locally
	const plan = (() => {
		try {
			return { ok: true as const, plan: saveAsRecipePlan(source) };
		} catch (e) {
			return { ok: false as const, error: e instanceof Error ? e.message : String(e) };
		}
	})();
	let ticked = $state<boolean[]>(plan.ok ? plan.plan.rows.map((r) => r.defaultTicked) : []);
	// svelte-ignore state_referenced_locally
	let name = $state(plan.ok ? plan.plan.name : '');

	/** Every row, as the editor would draw it. */
	const rows = (() => {
		if (!plan.ok) return [];
		try {
			const all = recipeFromPlan(plan.plan, plan.plan.rows.map(() => true), id, Date.now());
			return editorView(all).steps;
		} catch {
			return [];
		}
	})();
	const suggested = $derived.by(() => {
		if (!plan.ok) return '';
		try {
			const doc = recipeFromPlan(plan.plan, ticked, id, Date.now());
			return suggestionText(editorView(doc).suggestedName, (m) => methodLabel(m));
		} catch {
			return '';
		}
	});
	const none = $derived(plan.ok && !plan.plan.brew && !ticked.some(Boolean));

	function when(offsetS: number | undefined): string | null {
		if (offsetS == null) return null;
		const m = Math.round(Math.abs(offsetS) / 60);
		const span = m >= 1 ? `${m} min` : `${Math.abs(offsetS)} s`;
		return offsetS < 0 ? `ran ${span} before the shot` : `ran ${span} after the shot`;
	}

	function save(): void {
		if (!plan.ok || none) return;
		try {
			let doc = recipeFromPlan(plan.plan, ticked, id, Date.now());
			const typed = name.trim();
			if (typed) doc = editRecipe(doc, { type: 'setName', content: { name: typed } }).doc;
			if (!getRecipeStore().putDoc(doc)) throw new Error("Couldn't write the library");
			toast.success(`${typed || suggested} saved to Recipes`);
			onSaved?.(doc);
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

<div class="sv-scrim" onclick={onClose} onkeydown={onKey} role="button" tabindex="-1" aria-label="Close"></div>
<div class="sv" role="dialog" aria-modal="true" aria-labelledby="sv-title" tabindex="-1" data-testid="save-as-recipe">
	<header class="sv-head">
		<h3 id="sv-title">Save as recipe <span>from {from}</span></h3>
		<button class="sv-x" onclick={onClose} aria-label="Close"><XIcon aria-hidden="true" /></button>
	</header>
	<div class="sv-body">
		{#if !plan.ok}
			<p class="sv-error">{plan.error}</p>
		{:else}
			<div class="sv-eyebrow">Includes <span>Saves the targets, not what was poured</span></div>
			{#if plan.plan.brew}
				<div class="sv-row sv-fixed">
					<span class="sv-box sv-on"><CheckIcon aria-hidden="true" /></span>
					<span class="sv-text">
						<span class="sv-title">Hand brew · {methodLabel(String(plan.plan.brew.method ?? ''))}</span>
						<span class="sv-sub">its dose and water</span>
					</span>
				</div>
			{/if}
			{#each plan.plan.rows as row, i (i)}
				{@const v = rows[i]}
				{@const Icon = stepIcon(v?.kind)}
				<label class="sv-row" data-testid="save-row">
					<input type="checkbox" class="sv-check" bind:checked={ticked[i]} />
					<span class="sv-tile"><Icon aria-hidden="true" /></span>
					<span class="sv-text">
						<span class="sv-title">{v?.label ?? String(row.step.kind)}{v?.primary ? ` · ${v.primary}` : ''}</span>
						{#if when(row.offsetS) || v?.secondary}
							<span class="sv-sub">{[v?.secondary, when(row.offsetS)].filter(Boolean).join(' · ')}</span>
						{/if}
					</span>
				</label>
			{/each}
			{#if plan.plan.rows.some((r) => r.offsetS != null)}
				<p class="sv-note">Water from the 3 minutes after the shot is ticked; water from before it is offered unticked.</p>
			{/if}
			<label class="sv-name">
				<span>Name</span>
				<input bind:value={name} placeholder={suggested} data-testid="save-name" />
			</label>
		{/if}
	</div>
	<footer class="sv-foot">
		<button class="sv-btn" onclick={onClose}>Cancel</button>
		<button class="sv-btn sv-primary" onclick={save} disabled={!plan.ok || none} data-testid="save-recipe">Save recipe</button>
	</footer>
</div>

<style>
	.sv-scrim {
		position: fixed;
		inset: 0;
		background: rgba(var(--scrim-rgb, 0, 0, 0), 0.55);
		z-index: 74;
	}
	.sv {
		position: fixed;
		top: 50%;
		left: 50%;
		transform: translate(-50%, -50%);
		width: min(620px, calc(100vw - 24px));
		max-height: calc(100dvh - 48px);
		background: var(--bg-page);
		border: 1px solid rgba(var(--tint-rgb), 0.14);
		border-radius: var(--radius-lg);
		z-index: 75;
		display: flex;
		flex-direction: column;
		box-shadow: var(--shadow-lg);
	}
	.sv-head {
		display: flex;
		align-items: center;
		justify-content: space-between;
		padding: 18px 20px 6px;
	}
	.sv-head h3 {
		margin: 0;
		font-family: var(--font-serif);
		font-weight: 500;
		font-size: 22px;
	}
	.sv-head h3 span {
		font-family: var(--font-sans, inherit);
		font-size: 12px;
		color: var(--fg-3);
		margin-left: 6px;
	}
	.sv-x {
		background: transparent;
		border: 0;
		color: var(--fg-3);
		font-size: 18px;
		cursor: pointer;
	}
	.sv-body {
		overflow-y: auto;
		padding: 6px 20px 12px;
		display: flex;
		flex-direction: column;
		gap: 6px;
	}
	.sv-eyebrow {
		margin: 8px 0 4px;
		font-size: 10px;
		letter-spacing: 0.12em;
		text-transform: uppercase;
		color: var(--fg-2);
	}
	.sv-eyebrow span {
		margin-left: 8px;
		letter-spacing: normal;
		text-transform: none;
		color: var(--fg-3);
		font-size: 12px;
	}
	.sv-row {
		display: flex;
		align-items: center;
		gap: 12px;
		padding: 10px 12px;
		border-radius: var(--radius-sm);
		background: rgba(var(--tint-rgb), 0.04);
		cursor: pointer;
	}
	.sv-fixed {
		cursor: default;
	}
	.sv-check {
		width: 18px;
		height: 18px;
		accent-color: var(--copper-500);
	}
	.sv-box {
		display: grid;
		place-items: center;
		width: 18px;
		height: 18px;
		border-radius: 4px;
		background: rgba(var(--tint-rgb), 0.2);
		font-size: 12px;
	}
	.sv-tile {
		display: grid;
		place-items: center;
		width: 32px;
		height: 32px;
		border-radius: var(--radius-sm);
		background: rgba(var(--tint-rgb), 0.08);
		font-size: 16px;
	}
	.sv-text {
		display: flex;
		flex-direction: column;
		gap: 2px;
		min-width: 0;
	}
	.sv-title {
		font-weight: 600;
		font-size: 14px;
	}
	.sv-sub {
		font-size: 12px;
		color: var(--fg-3);
	}
	.sv-note {
		margin: 4px 0;
		font-size: 12px;
		color: var(--fg-3);
	}
	.sv-error {
		color: var(--danger);
	}
	.sv-name {
		display: flex;
		align-items: center;
		gap: 12px;
		margin-top: 8px;
		font-size: 14px;
	}
	.sv-name input {
		flex: 1;
		font: inherit;
		color: var(--fg-1);
		background: rgba(var(--tint-rgb), 0.05);
		border: 1px solid rgba(var(--tint-rgb), 0.14);
		border-radius: var(--radius-sm);
		padding: 8px 10px;
	}
	.sv-foot {
		display: flex;
		justify-content: flex-end;
		gap: 10px;
		padding: 12px 20px 18px;
	}
	.sv-btn {
		font: inherit;
		font-size: 14px;
		padding: 8px 16px;
		border-radius: 999px;
		border: 1px solid rgba(var(--tint-rgb), 0.18);
		background: transparent;
		color: var(--fg-1);
		cursor: pointer;
	}
	.sv-btn:disabled {
		opacity: 0.45;
		cursor: default;
	}
	.sv-primary {
		background: var(--copper-500);
		border-color: var(--copper-500);
		color: var(--fg-on-accent);
	}
</style>
