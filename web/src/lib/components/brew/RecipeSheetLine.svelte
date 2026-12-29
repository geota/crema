<script lang="ts">
	/**
	 * `RecipeSheetLine` — Quick Controls' line under a recipe's dose and yield
	 * (X91): what followed the dose, with Keep, Scale and Back, and the hot
	 * water behind the shot. It has its height whether or not anything changed,
	 * so − and + stay under the finger.
	 */
	import { PressGuard } from '#lib/brew/press-guard.js';
	import DoseLine from './manual/DoseLine.svelte';
	import type { RecipeSheet } from './recipe-sheet.js';

	let { recipe }: { recipe: RecipeSheet } = $props();
	const shot = $derived(recipe.shot);
	/** Its own: to Brew's, any tap in a sheet may be the one that closes it, and does nothing. */
	const guard = new PressGuard();
</script>

<div class="rsl" data-testid="shot-follows">
	<DoseLine
		line={shot.line ?? shot.lockedLine}
		rest="As in the recipe"
		keep={shot.yieldAction && { label: shot.yieldAction.label, value: shot.yieldAction.keepYield }}
		backLabel={shot.backLabel}
		notes={shot.water ? [shot.water.line, ...(shot.water.limit ? [shot.water.limit] : [])] : []}
		{guard}
		name="shot-dose"
		onBack={recipe.onBack}
		onKeep={recipe.onKeep}
	/>
</div>

<style>
	.rsl {
		font-family: var(--font-sans);
	}
	/* Its buttons' height, there or not. */
	.rsl > :global(.bd-line) {
		min-height: 27px;
	}
</style>
