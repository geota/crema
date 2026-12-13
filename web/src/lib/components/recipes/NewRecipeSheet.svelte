<script lang="ts">
	/**
	 * New recipe (recipes-unified §5.3, designs/recipes/save.html): By hand
	 * first (a method starts a hand brew with one pour), then the drink
	 * templates, then a blank recipe. A template opens the editor unsaved,
	 * with "the bean's profile" when the active bag links one, else Brew's
	 * profile. The milk drinks come with Steam in release 2, so they show
	 * marked and can't be picked yet.
	 */
	import XIcon from 'phosphor-svelte/lib/XIcon';
	import { StepKindName } from '#lib/core/crema-core.js';
	import {
		blankRecipeDoc,
		editRecipe,
		mintRecipeId,
		recipeFromTemplate,
		recipeTemplates,
		type RecipeDocJson
	} from '#lib/brew/recipe-doc.js';
	import { brewMethodPresets, isEspressoMethod } from '#lib/brew/methods.js';
	import { getBeanStore } from '#lib/bean/store.svelte.js';
	import { getProfileStore } from '#lib/profiles/store.svelte.js';
	import { toast } from '#lib/components/shared/toast.svelte.js';

	let { onPick, onClose }: { onPick: (doc: RecipeDocJson) => void; onClose: () => void } = $props();

	const methods = $derived(brewMethodPresets().filter((m) => !isEspressoMethod(m.id)));
	const templates = recipeTemplates();
	/** The milk drinks: they need Steam, from release 2. */
	const LATER = ['Flat white', 'Cortado', 'Latte', 'Cappuccino'];

	function byHand(method: string): void {
		try {
			const res = editRecipe(blankRecipeDoc(), {
				type: 'addStep',
				content: { kind: StepKindName.Pour, method }
			});
			onPick(res.doc);
		} catch (e) {
			toast.error(e instanceof Error ? e.message : String(e));
		}
	}

	function fromTemplate(slug: string): void {
		const profiles = getProfileStore();
		const current = profiles.activeId ? profiles.get(profiles.activeId) : profiles.all[0];
		if (!current) {
			toast.error('Add a profile first: a drink needs one for its shot');
			return;
		}
		const bag = getBeanStore().activeBean;
		try {
			const doc = recipeFromTemplate(
				slug,
				{
					bagProfileLink: !!bag?.linkedProfileId,
					currentProfile: { id: current.id, name: current.name, beanProfile: false }
				},
				mintRecipeId(),
				Date.now()
			);
			if (doc) onPick(doc);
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

<div class="nr-scrim" onclick={onClose} onkeydown={onKey} role="button" tabindex="-1" aria-label="Close"></div>
<div class="nr" role="dialog" aria-modal="true" aria-labelledby="nr-title" tabindex="-1" data-testid="new-recipe-sheet">
	<header class="nr-head">
		<h3 id="nr-title">New recipe</h3>
		<button class="nr-x" onclick={onClose} aria-label="Close"><XIcon aria-hidden="true" /></button>
	</header>
	<div class="nr-body">
		<div class="nr-eyebrow">By hand <span>a hand brew with one pour, for this method</span></div>
		<div class="nr-grid">
			{#each methods as m (m.id)}
				<button class="nr-tile" onclick={() => byHand(m.id)}>{m.label}</button>
			{/each}
		</div>
		<div class="nr-eyebrow">Drinks <span>they open the editor with your profile in the Shot step</span></div>
		<div class="nr-grid">
			{#each templates as t (t.slug)}
				<button class="nr-tile" onclick={() => fromTemplate(t.slug)}>{t.name}</button>
			{/each}
			{#each LATER as name (name)}
				<button class="nr-tile" disabled title="Comes with Steam in release 2">{name}<span class="nr-later">Release 2</span></button>
			{/each}
		</div>
		<div class="nr-eyebrow">Blank</div>
		<div class="nr-grid">
			<button class="nr-tile" onclick={() => onPick(blankRecipeDoc())}>Start from nothing</button>
		</div>
	</div>
</div>

<style>
	.nr-scrim {
		position: fixed;
		inset: 0;
		background: rgba(var(--scrim-rgb, 0, 0, 0), 0.55);
		z-index: 74;
	}
	.nr {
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
	}
	.nr-head {
		display: flex;
		align-items: center;
		justify-content: space-between;
		padding: 18px 20px 6px;
	}
	.nr-head h3 {
		margin: 0;
		font-family: var(--font-serif);
		font-weight: 500;
		font-size: 22px;
	}
	.nr-x {
		background: transparent;
		border: 0;
		color: var(--fg-3);
		font-size: 18px;
		cursor: pointer;
	}
	.nr-body {
		overflow-y: auto;
		padding: 6px 20px 22px;
	}
	.nr-eyebrow {
		margin: 14px 0 8px;
		font-size: 10px;
		letter-spacing: 0.12em;
		text-transform: uppercase;
		color: var(--fg-2);
	}
	.nr-eyebrow span {
		margin-left: 8px;
		letter-spacing: normal;
		text-transform: none;
		color: var(--fg-3);
		font-size: 12px;
	}
	.nr-grid {
		display: grid;
		grid-template-columns: repeat(auto-fill, minmax(124px, 1fr));
		gap: 8px;
	}
	.nr-tile {
		display: flex;
		flex-direction: column;
		align-items: flex-start;
		gap: 4px;
		padding: 12px;
		min-height: 52px;
		border-radius: var(--radius-sm);
		border: 1px solid rgba(var(--tint-rgb), 0.14);
		background: rgba(var(--tint-rgb), 0.04);
		color: var(--fg-1);
		font: inherit;
		font-size: 14px;
		text-align: left;
		cursor: pointer;
	}
	.nr-tile:disabled {
		color: var(--fg-3);
		cursor: default;
	}
	.nr-later {
		font-size: 10px;
		padding: 1px 6px;
		border-radius: 999px;
		border: 1px solid rgba(var(--tint-rgb), 0.2);
	}
</style>
