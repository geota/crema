<script lang="ts">
	/**
	 * `RecipeShotSteps` — the recipe's steps beside its shot (#856, X56): on a
	 * Shot step Brew shows the espresso page, and this takes the Phase card's
	 * place. On a phone each step is one line and two show at a time, the
	 * current one and the next, so the whole chart fits under them.
	 */
	import type { RecipeRunView } from '#lib/core/crema-core.js';
	import ManualSteps from './ManualSteps.svelte';
	import { currentRow, stepRows } from './step-rows.js';

	let { view, phone = false }: { view: RecipeRunView | null; phone?: boolean } = $props();
</script>

<div class={['rss', { 'is-phone': phone }]} data-testid="recipe-shot-steps">
	<ManualSteps items={stepRows(view)} current={currentRow(view)} />
</div>

<style>
	.rss {
		display: flex;
		min-height: 0;
	}
	.rss > :global(.ms) {
		min-width: 0;
	}
	/* On a wide screen it has the height left beside the chart, never more: a
	   long recipe scrolls in it rather than push the chart under the foot. */
	:global(.crema-dash-targets):has(> .rss) {
		flex: 1 1 auto;
	}
	.rss:not(.is-phone) {
		flex: 1 1 auto;
		min-height: 101px;
		align-items: flex-start;
		contain: size;
	}
	.rss:not(.is-phone) > :global(.ms) {
		max-height: 100%;
	}
	/* Two lines of 29 px, and the list's own 4 px above and below. */
	.is-phone {
		max-height: 66px;
	}
	.is-phone :global(.ms-list) {
		padding: 4px 0;
	}
	.is-phone :global(.ms-step) {
		padding: 5px 16px;
		/* The current step comes into view with the next one under it. */
		scroll-margin-block: 4px 33px;
	}
	.is-phone :global(.ms-body) {
		overflow: hidden;
		white-space: nowrap;
		text-overflow: ellipsis;
	}
	.is-phone :global(.ms-note) {
		display: none;
	}
</style>
