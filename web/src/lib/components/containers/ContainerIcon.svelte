<script lang="ts">
	/** A container's shape, as the approved drawing has it (#670). Only an icon. */
	import { ContainerShape } from '#lib/core/crema-core.js';

	let { shape }: { shape: ContainerShape } = $props();
</script>

<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
	{#if shape === ContainerShape.DoseCup || shape === ContainerShape.Portafilter}
		<path d="M6 9h12l-1.5 9h-9z" />
		<circle cx="10" cy="7" r="1.2" fill="currentColor" stroke="none" />
		<circle cx="13.5" cy="6.4" r="1.2" fill="currentColor" stroke="none" />
	{:else if shape === ContainerShape.Jug}
		<path d="M7 5h9l-1 3 2 11H6L8 8zM16 5l3 1" />
	{:else if shape === ContainerShape.Glass}
		<path d="M7 4h10l-1.5 16h-7z" />
		<path d="M8 9h8" stroke-width="1.4" />
	{:else if shape === ContainerShape.Server}
		<path d="M6 10c0-2 2-3 6-3s6 1 6 3v7a3 3 0 0 1-3 3H9a3 3 0 0 1-3-3z" />
		<path d="M8 4h8l-2 3h-4z" stroke-width="1.6" />
	{:else if shape === ContainerShape.Bowl}
		<path d="M4 11h16a8 8 0 0 1-16 0z" />
	{:else}
		<path d="M6 8h10v5a5 5 0 0 1-5 5 5 5 0 0 1-5-5zM16 10h1.5a2 2 0 0 1 0 4H16" />
	{/if}
</svg>

<style>
	svg {
		width: 1.2em;
		height: 1.2em;
	}
</style>
