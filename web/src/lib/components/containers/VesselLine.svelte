<script lang="ts">
	/**
	 * The line under a weight readout's number (#670): "262 g in Tall glass",
	 * a step's progress bar over it, the over-capacity warning. With something
	 * in the vessel it opens the ledger. `lead` is what the readout already
	 * says there ("↻ now the cup"), before a dot.
	 */
	import type { VesselReadout } from '#lib/scale/vessel.js';

	let {
		vessel,
		lead = null,
		line = vessel.line,
		onLedger
	}: {
		vessel: VesselReadout;
		lead?: string | null;
		line?: string;
		onLedger?: () => void;
	} = $props();

	const own = (e: Event) => e.stopPropagation();
</script>

{#if vessel.progress != null}
	<span class={['vline-bar', { 'is-over': vessel.warns }]}><i style:width="{vessel.progress * 100}%"></i></span>
{/if}
{lead ? `${lead} · ` : ''}{#if vessel.ledger && onLedger}
	<button
		type="button"
		class={['vline', { 'is-warn': vessel.warns }]}
		aria-haspopup="dialog"
		onkeydown={own}
		onpointerdown={own}
		onclick={(e) => {
			own(e);
			onLedger();
		}}>{line} <span aria-hidden="true">›</span></button
	>
{:else}<span class={['vline', { 'is-warn': vessel.warns }]}>{line}</span>{/if}

<style>
	.vline-bar {
		display: block;
		height: 6px;
		margin: 4px 0;
		overflow: hidden;
		border-radius: 4px;
		background: rgba(var(--tint-rgb), 0.08);
	}
	.vline-bar i {
		display: block;
		height: 100%;
		border-radius: 4px;
		background: var(--copper-500);
	}
	.vline-bar.is-over i {
		background: var(--warning);
	}
	.vline.is-warn {
		color: var(--warning);
	}
	button.vline {
		position: relative;
		padding: 0;
		border: 0;
		background: transparent;
		color: inherit;
		font: inherit;
		letter-spacing: inherit;
		cursor: pointer;
	}
	button.vline::before {
		position: absolute;
		inset: -12px -6px;
		content: '';
	}
	button.vline:focus-visible {
		outline: none;
		border-radius: 4px;
		box-shadow: var(--shadow-focus);
	}
</style>
