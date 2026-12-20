<script lang="ts">
	/** A History row's title when a recipe made it (§4.6): its name, who it was for, then its tags. */
	import type { RunRowView } from '#lib/core/crema-core.js';

	let { recipe }: { recipe: RunRowView } = $props();
</script>

<span class="rrt-name" title={recipe.name}
	>{recipe.name}{#if recipe.drinker}<span class="rrt-for">{` · ${recipe.drinker}`}</span>{/if}</span
>{#each recipe.tags as t (t.text)}<span class={['rrt-tag', { warn: t.warn }]}>{t.text}</span>{/each}

<style>
	.rrt-name {
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.rrt-for {
		font-weight: 400;
		color: var(--fg-muted);
	}
	.rrt-tag {
		flex: none;
		padding: 0 6px;
		border-radius: 999px;
		background: rgba(var(--tint-rgb), 0.07);
		font-size: 10px;
		font-weight: 500;
		line-height: 1.5;
		color: var(--fg-3);
	}
	.rrt-tag.warn {
		background: rgba(var(--warning-rgb), 0.14);
		color: var(--warning);
	}
</style>
