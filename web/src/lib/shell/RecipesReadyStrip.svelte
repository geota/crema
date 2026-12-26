<script lang="ts">
	/**
	 * `RecipesReadyStrip` — Crema started without recipes, and a reload brings
	 * them back (#1343). It shows where the reload doesn't happen by itself:
	 * someone has used the page, or a device is connected
	 * (`state/recipes-return.svelte.ts`).
	 */
	import Icon from '#lib/icons/Icon.svelte';

	let { onReload }: { onReload: () => void } = $props();
</script>

<div class="rr-strip" role="status" data-testid="recipes-ready">
	<Icon cls="ph ph-info" aria-hidden="true" />
	<span class="rr-label">Recipes are ready.</span>
	<button type="button" class="rr-reload" onclick={onReload}>Reload</button>
</div>

<style>
	.rr-strip {
		position: sticky;
		top: var(--ptop-clear, 0px);
		z-index: 30;
		display: flex;
		align-items: center;
		gap: 10px;
		padding: 8px 16px;
		background: var(--bg-surface-2);
		border-bottom: 1px solid var(--hairline);
		color: var(--fg-2);
		font-family: var(--font-sans);
		font-size: 13px;
	}
	.rr-label {
		flex: 1 1 auto;
		min-width: 0;
	}
	.rr-reload {
		flex: 0 0 auto;
		min-height: 32px;
		padding: 4px 12px;
		border: 1px solid var(--hairline-strong);
		border-radius: 999px;
		background: var(--bg-surface);
		color: var(--fg-1);
		font: inherit;
		font-weight: 600;
		cursor: pointer;
	}
	.rr-reload:hover {
		border-color: var(--copper-400);
	}
	.rr-reload:focus-visible {
		outline: 2px solid var(--copper-400);
		outline-offset: 2px;
	}
</style>
