<script lang="ts">
	import Icon from '#lib/icons/Icon.svelte';
	import { getRecipeStore } from '#lib/brew/recipes.svelte.js';
	import { appBoot } from '#lib/state/app-boot.svelte.js';

	/**
	 * The one-time notice after the guided brews move into the unified
	 * library (recipes-unified §5.1, §5.2, §8): "Your 3 guided brews are
	 * recipes now", with What changed ›. It shows at the top of the Library's
	 * Recipes section and of the picker's Recipes section; one dismissal
	 * hides both (`RecipeStore.dismissMigrationNotice`).
	 */
	const store = getRecipeStore();
	let open = $state(false);
	const count = $derived(store.migrationNotice);
</script>

{#if count != null}
	<div class="rmn" role="status">
		<div class="rmn-row">
			<span class="rmn-text">
				{count === 1 ? 'Your guided brew is a recipe now' : `Your ${count} guided brews are recipes now`}
			</span>
			<button type="button" class="rmn-link" aria-expanded={open} onclick={() => (open = !open)}>
				What changed ›
			</button>
			<button type="button" class="rmn-close" aria-label="Dismiss" onclick={() => store.dismissMigrationNotice()}>
				<Icon cls="ph ph-x" aria-hidden="true" />
			</button>
		</div>
		{#if open}
			<ul class="rmn-list">
				<li>The Profiles page is now the Library, with your recipes first.</li>
				<li>"Manual recipes" in Brew's picker is now the Recipes section, at the top.</li>
				<li>Every recipe, its numbers and its default come with it; nothing was removed.</li>
				{#if appBoot.kind === 'recipes'}
					<li>An armed brew no longer locks the picker; a running one still does.</li>
					<li>Done records the brew and arms the next cup.</li>
				{/if}
			</ul>
		{/if}
	</div>
{/if}

<style>
	.rmn {
		border-radius: var(--radius-md);
		background: rgba(var(--tint-rgb), 0.06);
		padding: 10px 12px;
		margin: 0 0 12px;
		font-family: var(--font-sans);
		font-size: 13px;
		color: var(--fg-1);
	}
	.rmn-row {
		display: flex;
		align-items: center;
		gap: 12px;
	}
	.rmn-text {
		flex: 1;
	}
	.rmn-link,
	.rmn-close {
		font: inherit;
		background: none;
		border: 0;
		padding: 0;
		cursor: pointer;
		color: var(--fg-accent);
	}
	.rmn-close {
		color: var(--fg-3);
		display: inline-flex;
	}
	.rmn-list {
		margin: 8px 0 0;
		padding-left: 18px;
		color: var(--fg-muted);
	}
</style>
