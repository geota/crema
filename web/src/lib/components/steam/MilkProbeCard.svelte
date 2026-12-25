<script lang="ts">
	/**
	 * `MilkProbeCard` — Devices' Milk probe tab (#857 design section 1): connect
	 * a Decent Temp or a MEATER, what it reads, whether it stops steam,
	 * Disconnect and Forget. A Bengle's own probe is plugged in, so it has no
	 * buttons. Alpha.
	 */
	import { hasRememberedDevice } from '#lib/ble/launch-reconnect.js';
	import BetaChip from '#lib/components/shared/BetaChip.svelte';
	import { railStatus } from '#lib/components/rail-status.js';
	import { ProbeSource } from '#lib/core/crema-core.js';
	import { getSettingsStore } from '#lib/settings/index.js';
	import type { CremaApp } from '#lib/state/index.js';
	import { NO_THERMOMETER } from '#lib/state/ui-state.svelte.js';
	import { tempText } from '#lib/steam/copy.js';
	import { milkTemp, probeName, probeProblemText } from '#lib/steam/probe.js';
	import { getMilkProbeStore } from '#lib/steam/probe.svelte.js';

	let { app }: { app: CremaApp | null } = $props();

	const probe = getMilkProbeStore();
	const link = $derived(app?.state.current.thermometer ?? NO_THERMOMETER);
	const status = $derived(railStatus(link.state));
	const unit = $derived(getSettingsStore().current.tempUnit);
	const wired = $derived(probe.view?.source === ProbeSource.BengleWired);
	const problem = $derived(probeProblemText(link.problem));
	const stops = $derived(
		!probe.allowed ? 'Not stopped' : `${probe.cueOnly ? 'Says when at' : 'Stops at'} ${tempText(probe.stopAtC, unit)}`
	);
	const STATUS = { connected: 'Connected', connecting: 'Connecting…', reconnecting: 'Reconnecting…', disconnected: 'Not connected' } as const;
	// Read again when the link moves: a connect remembers it, Forget drops it.
	const remembered = $derived(link.state !== null && hasRememberedDevice('thermometer'));
</script>

<section class="pc" aria-labelledby="milk-probe-title">
	<div class="head">
		<h2 id="milk-probe-title">Milk probe</h2>
		<BetaChip label="Alpha" />
		<span class={['st', { live: wired || status === 'connected' }]} role="status">{wired ? 'Plugged in' : STATUS[status]}</span>
	</div>
	{#if wired || status === 'connected'}
		<p class="nm">{probeName(probe.view?.source, link.model)}</p>
		<dl>
			<div><dt>Milk</dt><dd>{milkTemp(probe.view?.milkC, unit)}</dd></div>
			<div><dt>Steam</dt><dd>{stops}</dd></div>
			{#if probe.view?.batteryPct != null}<div><dt>Battery</dt><dd>{probe.view.batteryPct}%</dd></div>{/if}
		</dl>
		<p>
			{#if wired && probe.allowed}The Bengle reads it and stops steam itself.
			{:else}Set the temperature on Brew’s Steam card. Not tested on a real probe yet.{/if}
		</p>
	{:else if problem}
		<p class="problem" role="alert">{problem}</p>
	{:else if status === 'disconnected'}
		<p>Crema can read a Decent Temp or a MEATER, and stop steam when the milk is hot enough. Not tested on a real one yet.</p>
		<p>Turn it on and close its maker’s app, then connect.</p>
	{/if}
	{#if !wired}
		<div class="act">
			{#if status === 'disconnected'}
				<button type="button" class="b prim" disabled={!app} onclick={() => void app?.connectThermometer()}>{problem ? 'Try again' : 'Connect'}</button>
			{:else}
				{#if status === 'reconnecting'}<button type="button" class="b" onclick={() => app?.retryReconnect('thermometer')}>Retry now</button>{/if}
				<button type="button" class="b" onclick={() => app?.disconnectThermometer()}>Disconnect</button>
			{/if}
			{#if remembered}<button type="button" class="b quiet" onclick={() => void app?.forgetThermometer()}>Forget</button>{/if}
		</div>
	{/if}
</section>

<style>
	.pc {
		display: flex;
		flex-direction: column;
		gap: 14px;
		box-sizing: border-box;
		max-width: 620px;
		padding: 20px;
		border-radius: var(--radius-lg);
		background: var(--bg-surface);
		font-family: var(--font-sans);
		color: var(--fg-1);
	}
	.head {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 10px;
	}
	h2 {
		margin: 0;
		font: 400 22px/1.2 var(--font-serif);
	}
	.st {
		margin-left: auto;
		font-size: 13px;
		color: var(--fg-3);
	}
	.st.live {
		color: var(--success);
	}
	p {
		margin: 0;
		font-size: 13.5px;
		line-height: 1.5;
		color: var(--fg-3);
	}
	.nm {
		font-size: 15px;
		font-weight: 500;
		color: var(--fg-1);
	}
	.problem {
		color: var(--warning);
	}
	dl {
		display: flex;
		flex-wrap: wrap;
		gap: 10px;
		margin: 0;
	}
	dl div {
		flex: 1 1 110px;
		padding: 10px 12px;
		border-radius: 12px;
		background: var(--bg-page);
	}
	dt {
		font-size: 11px;
		font-weight: 500;
		letter-spacing: 0.12em;
		text-transform: uppercase;
		color: var(--fg-3);
	}
	dd {
		margin: 4px 0 0;
		font: 16px var(--font-mono);
		white-space: nowrap;
	}
	.act {
		display: flex;
		align-items: center;
		gap: 10px;
	}
	.b {
		min-height: 44px;
		padding: 0 16px;
		border: 1px solid rgba(var(--tint-rgb), 0.18);
		border-radius: var(--radius-pill);
		background: transparent;
		color: var(--fg-1);
		font: 500 13px var(--font-sans);
		cursor: pointer;
	}
	.b.prim {
		border-color: transparent;
		background: var(--copper-500);
		color: var(--fg-on-accent);
	}
	.b.quiet {
		margin-left: auto;
		border-color: transparent;
		color: var(--fg-accent);
	}
	.b:disabled {
		opacity: 0.45;
		cursor: default;
	}
	.b:focus-visible {
		outline: none;
		box-shadow: var(--shadow-focus);
	}
</style>
