<script lang="ts">
	/**
	 * `FavoriteStar` — the star of a profile, bean or recipe card (X108): filled
	 * for a favorite, outlined for the rest; a tap adds or removes it. A phone's
	 * has a 44 px target, as Android's.
	 */
	import StarIcon from 'phosphor-svelte/lib/StarIcon';
	import { phoneLayout } from '#lib/shell/phone.svelte.js';

	let {
		on,
		name,
		onclick
	}: {
		on: boolean;
		/** What the card shows, for the label. */
		name: string;
		onclick: (e: MouseEvent) => void;
	} = $props();

	const label = $derived(on ? `Remove ${name} from favorites` : `Add ${name} to favorites`);
</script>

<button
	type="button"
	class={['fav-star', { 'is-on': on, 'is-phone': phoneLayout.current }]}
	aria-label={label}
	title={on ? 'Remove from favorites' : 'Add to favorites'}
	{onclick}
>
	<StarIcon weight={on ? 'fill' : 'regular'} aria-hidden="true" />
</button>

<style>
	.fav-star {
		flex: none;
		position: relative;
		display: inline-flex;
		align-items: center;
		justify-content: center;
		margin-left: auto;
		padding: 4px;
		border: 0;
		border-radius: 6px;
		background: transparent;
		color: var(--fg-muted);
		font-size: 18px;
		cursor: pointer;
		pointer-events: auto;
		transition: all var(--dur-1) var(--ease);
	}
	.fav-star:hover {
		background: rgba(var(--tint-rgb), 0.05);
		color: var(--fg-3);
	}
	.fav-star.is-phone {
		width: 44px;
		height: 44px;
		margin: var(--fav-star-margin, -8px -10px -8px 0);
		padding: 0;
		border-radius: 50%;
		color: var(--fg-3);
		font-size: 20px;
	}
	.fav-star.is-on,
	.fav-star.is-on:hover {
		color: var(--fg-accent);
	}
	.fav-star:focus-visible {
		outline: none;
		box-shadow: var(--shadow-focus);
	}
</style>
