<script lang="ts">
	/**
	 * A recipe's own icon (#1229): the one picked for it, else its method's
	 * brewer, else a cup. The core says which and gives the drawing
	 * (`recipe_icon`); this only paints it. A cup fills the icon, a brewer or
	 * glyph sits on a soft tile (designs/recipes/icons.html).
	 */
	import { recipeIcon } from '#lib/brew/recipe-icon.js';
	import {
		getCustomMethodStore,
		isCustomMethodId,
		methodIconKey
	} from '#lib/brew/custom-methods.svelte.js';

	let {
		icon = null,
		method = null,
		size = 32
	}: {
		/** The picked icon's name (`RecipeSummary.icon`, `RunRowView.icon`). */
		icon?: string | null;
		/** The hand brew's method, if it has one. */
		method?: string | null;
		/** The icon's side, px. */
		size?: number;
	} = $props();

	const customStore = getCustomMethodStore();
	const uid = $props.id();

	const drawing = $derived.by(() => {
		const m = method?.trim().toLowerCase();
		const own = m && isCustomMethodId(m) ? customStore.get(m) : undefined;
		return recipeIcon(icon, method, own ? methodIconKey(own) : null);
	});

	const THEME: Record<string, string> = {
		ink: 'var(--fg-1)',
		line: 'var(--fg-3)',
		tint: 'rgb(var(--tint-rgb))',
		water: 'var(--ri-water)',
		steam: 'var(--ri-steam)'
	};
	const paint = (color: string): string => THEME[color] ?? color;
	const inner = $derived(drawing.tile ? Math.round(size * 0.62) : size);
</script>

<span
	class={['recipe-icon', { 'is-tile': drawing.tile }]}
	style:width="{size}px"
	style:height="{size}px"
	style:border-radius={drawing.tile ? `${Math.round(size * 0.28)}px` : null}
	data-icon={drawing.name}
	aria-hidden="true"
>
	<svg width={inner} height={inner} viewBox="0 0 {drawing.size} {drawing.size}">
		{#if drawing.clip}
			<clipPath id="ri-{uid}"><path d={drawing.clip} /></clipPath>
		{/if}
		{#each drawing.layers as layer, i (i)}
			<path
				d={layer.d}
				fill={layer.width == null ? paint(layer.color) : 'none'}
				stroke={layer.width == null ? 'none' : paint(layer.color)}
				stroke-width={layer.width}
				stroke-linecap="round"
				stroke-linejoin="round"
				opacity={layer.opacity}
				clip-path={layer.clip ? `url(#ri-${uid})` : undefined}
			/>
		{/each}
	</svg>
</span>

<style>
	/* The mode hues as the drawing has them, lighter on the dark theme. */
	.recipe-icon {
		--ri-water: #40618f;
		--ri-steam: #a8402f;
		display: inline-flex;
		align-items: center;
		justify-content: center;
		flex: none;
	}
	:global([data-theme='dark']) .recipe-icon {
		--ri-water: #7da0cd;
		--ri-steam: #e06b5b;
	}
	.recipe-icon.is-tile {
		background: rgba(var(--tint-rgb), 0.07);
	}
	.recipe-icon svg {
		display: block;
	}
</style>
