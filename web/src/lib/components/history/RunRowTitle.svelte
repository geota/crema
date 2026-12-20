<script lang="ts">
	/** A History row's title when a recipe made it (§4.6): its name, who it was for, then its tags. */
	import type { RunRowView } from '#lib/core/crema-core.js';

	let { recipe }: { recipe: RunRowView } = $props();

	/** The name gives way to the tags down to this many characters; below it they give way. */
	const KEPT = 12;
	const title = $derived([recipe.name, recipe.drinker].filter(Boolean).join(' · '));
</script>

<span class="rrt-name" style:min-width={title.length <= KEPT ? 'max-content' : `${KEPT}ch`} {title}
	>{recipe.name}{#if recipe.drinker}<span class="rrt-for">{` · ${recipe.drinker}`}</span>{/if}</span
>{#each recipe.tags as t (t.text)}<span class={['rrt-tag', { warn: t.warn }]}>{t.text}</span>{/each}

<style>
	.rrt-name {
		flex: 0 1000 auto;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.rrt-for {
		font-weight: 400;
		color: var(--fg-muted);
	}
	.rrt-tag {
		flex: 0 1 auto;
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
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
