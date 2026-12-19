<script lang="ts">
	/**
	 * The vessel chip on a weight readout (#670): the container's name, "or
	 * …?" with several matches, "Which container?" with none. A tap switches to
	 * the one other match, or opens the picker.
	 */
	import type { VesselReadout } from '#lib/scale/vessel.js';

	let { vessel, onTap }: { vessel: VesselReadout; onTap?: () => void } = $props();

	// The chip sits on a readout that has a tap of its own.
	const own = (e: Event) => e.stopPropagation();
</script>

{#if onTap}
	<button
		type="button"
		class={['vchip', { 'is-muted': vessel.muted }]}
		onkeydown={own}
		onpointerdown={own}
		onclick={(e) => {
			own(e);
			onTap();
		}}>{vessel.chip}</button
	>
{:else}
	<span class={['vchip', { 'is-muted': vessel.muted }]}>{vessel.chip}</span>
{/if}

<style>
	.vchip {
		display: inline-block;
		max-width: 100%;
		overflow: hidden;
		padding: 3px 9px;
		border: 0;
		border-radius: var(--radius-pill);
		background: rgba(var(--copper-rgb), 0.18);
		color: var(--fg-1);
		font: 600 11px/1.4 var(--font-sans);
		letter-spacing: 0;
		text-overflow: ellipsis;
		text-transform: none;
		white-space: nowrap;
	}
	.vchip.is-muted {
		background: rgba(var(--tint-rgb), 0.08);
		color: var(--fg-3);
	}
	button.vchip {
		position: relative;
		overflow: visible;
		cursor: pointer;
	}
	/* A bigger target than the pill looks. */
	button.vchip::before {
		position: absolute;
		inset: -9px -4px;
		content: '';
	}
	button.vchip:focus-visible {
		outline: none;
		box-shadow: var(--shadow-focus);
	}
</style>
