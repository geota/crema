<script lang="ts">
	/**
	 * `SteamCardLine` — the one line under the Steam card's stepper: what the
	 * milk on the scale did to the steam time, in every state (#848, design
	 * section 5). Nothing when there is nothing to say.
	 */
	import CheckIcon from 'phosphor-svelte/lib/CheckIcon';
	import { SteamMilkStatus } from '#lib/core/crema-core.js';
	import { getSettingsStore } from '#lib/settings/index.js';
	import { steamLine } from '#lib/steam/copy.js';
	import { jugName } from '#lib/steam/jug.js';
	import { getSteamMilkStore } from '#lib/steam/store.svelte.js';

	let { onCalibrate, problemsOnly = false }: { onCalibrate?: () => void; /** A milk probe's line says what is set (#857). */ problemsOnly?: boolean } = $props();

	const steam = getSteamMilkStore();
	const view = $derived(steam.view);
	const appliedAt = $derived(view?.appliedAtMs);
	/** The core's clock, moving while a time is set, for "12 min ago". */
	let nowMs = $state(performance.now());
	$effect(() => {
		if (appliedAt == null) return;
		nowMs = performance.now();
		const id = window.setInterval(() => (nowMs = performance.now()), 30_000);
		return () => window.clearInterval(id);
	});
	const line = $derived(
		view ? steamLine(view, jugName(view.containerId), getSettingsStore().current.weightUnit, view.running != null, nowMs) : null
	);
</script>

{#if line && !(problemsOnly && (view?.status === SteamMilkStatus.Set || view?.status === SteamMilkStatus.NoMilk) && line.tone !== 'warn')}
	<div class={['sm-line', `is-${line.tone}`]} role="status">
		{#if line.tone === 'set'}<CheckIcon aria-hidden="true" />{/if}
		<span
			>{line.text}{#if line.calibrate && onCalibrate}{' · '}<button type="button" onclick={onCalibrate}>Calibrate</button>{/if}</span
		>
	</div>
{/if}

<style>
	.sm-line {
		display: flex;
		align-items: flex-start;
		gap: 6px;
		margin-top: 8px;
		font: 12.5px/1.4 var(--font-sans);
		color: var(--fg-3);
	}
	.sm-line.is-set {
		color: var(--fg-1);
	}
	.sm-line.is-warn {
		color: var(--warning);
	}
	.sm-line :global(svg) {
		flex: none;
		margin-top: 2px;
		font-size: 14px;
		color: var(--success);
	}
	button {
		position: relative;
		padding: 0;
		border: 0;
		background: none;
		color: var(--fg-accent);
		font: inherit;
		font-weight: 600;
		white-space: nowrap;
		cursor: pointer;
	}
	/* A 44 px tall target around the word. */
	button::before {
		content: '';
		position: absolute;
		inset: -13px -8px;
	}
	button:focus-visible {
		outline: none;
		box-shadow: var(--shadow-focus);
	}
</style>
