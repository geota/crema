<script lang="ts">
	/** Devices › Scale's dose readings and settings. Assignment uses the shared role controls. */
	import ScaleRoleControls from './ScaleRoleControls.svelte';
	import type { CremaApp } from '#lib/state/index.js';
	import type { DoseScaleView } from '#lib/state/ui-state.svelte.js';
	import { convertWeight, type WeightUnit } from '#lib/settings/index.js';
	import { doseButtonsSub, doseStatusLine } from '#lib/scale/dose-scale.js';

	interface Props {
		dose: DoseScaleView;
		app: CremaApp | null;
		weightUnit: WeightUnit;
		phone?: boolean;
		onTare: () => void;
		onFill: (on: boolean) => void;
	}

	let {
		dose,
		app,
		weightUnit,
		phone = false,
		onTare,
		onFill
	}: Props = $props();

	const connected = $derived(dose.state === 'ready');
	const present = $derived(dose.remembered || connected);
	const name = $derived(dose.name);
	const weight = $derived(convertWeight(connected ? (dose.weight ?? 0) : 0, weightUnit));
	const status = $derived(doseStatusLine(dose.follow, name ?? 'Dose scale', weightUnit));
	const buttons = $derived(connected ? (dose.capabilities?.buttons ?? null) : null);
</script>

<section class={['dsc', { 'is-on': connected, 'is-phone': phone }]} aria-label="Dose scale">
	<ScaleRoleControls {app} role="dose-scale" />
	{#if !present}
		<p class="dsc-hint">Beside the grinder · weighs beans or grounds.</p>
	{:else}
		<p class="dsc-hint">Beside the grinder. A steady weight fills Brew's dose. Never touches the shot.</p>
		<div class="dsc-readout">
			<div class="dsc-weight-wrap">
				<span class={['dsc-weight', { 'is-off': !connected }]}
					>{weight.value}<em>{weight.unit}</em></span
				>
				<span class="dsc-status">{connected ? status : 'No live reading'}</span>
			</div>
			{#if connected}
				<button type="button" class="dsc-tare" onclick={onTare}>Tare</button>
			{/if}
		</div>
		<div class="dsc-row">
			<div>
				<div class="dsc-title" id="dsc-fill-title">Fill Brew's dose</div>
				<div class="dsc-sub">Off: the scale just shows a weight. Pause for today from the Dose card.</div>
			</div>
			<button
				type="button"
				class={['qmini-tog', { on: dose.fillBrew }]}
				role="switch"
				aria-checked={dose.fillBrew}
				aria-labelledby="dsc-fill-title"
				onclick={() => onFill(!dose.fillBrew)}
			></button>
		</div>
		{#if buttons}
			<div class="dsc-row">
				<div>
					<div class="dsc-title">Buttons</div>
					<div class="dsc-sub">{doseButtonsSub(buttons.kind)}</div>
				</div>
			</div>
		{/if}
	{/if}
</section>

<style>
	.dsc {
		display: flex;
		flex-direction: column;
		gap: 14px;
		min-width: 0;
		background: var(--bg-surface);
		border: 1px solid rgba(var(--tint-rgb), 0.06);
		border-radius: var(--radius-lg, 14px);
		padding: 20px 22px;
	}
	.dsc.is-on {
		border-color: rgba(var(--copper-rgb), 0.35);
	}
	.dsc-hint {
		margin: 0;
		font-family: var(--font-sans);
		font-size: 13px;
		line-height: 1.45;
		color: var(--fg-3);
	}
	.dsc-readout {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 16px;
		flex-wrap: wrap;
	}
	.dsc-weight-wrap {
		display: flex;
		flex-direction: column;
		gap: 4px;
		min-width: 0;
	}
	.dsc-weight {
		font-family: var(--font-mono);
		font-variant-numeric: tabular-nums;
		font-size: 56px;
		line-height: 1;
		color: var(--fg-1);
	}
	.is-phone .dsc-weight {
		font-size: 44px;
	}
	.dsc-weight.is-off {
		color: var(--fg-muted);
	}
	.dsc-weight em {
		font-style: normal;
		font-size: 18px;
		color: var(--fg-3);
		margin-left: 4px;
	}
	.dsc-status {
		font-family: var(--font-sans);
		font-size: 12px;
		color: var(--fg-3);
	}
	.dsc-tare {
		min-height: 48px;
		padding: 0 26px;
		border: 0;
		border-radius: 999px;
		background: var(--copper-500);
		color: var(--fg-on-accent);
		font-family: var(--font-sans);
		font-size: 15px;
		font-weight: 600;
		cursor: pointer;
	}
	.dsc-tare:hover {
		background: var(--copper-600);
	}
	.dsc-row {
		display: grid;
		grid-template-columns: 1fr auto;
		gap: 14px;
		align-items: center;
		padding-top: 12px;
		border-top: 1px solid rgba(var(--tint-rgb), 0.06);
	}
	.dsc-title {
		font-family: var(--font-sans);
		font-size: 13px;
		font-weight: 500;
		color: var(--fg-1);
	}
	.dsc-sub {
		font-family: var(--font-sans);
		font-size: 11px;
		line-height: 1.45;
		color: var(--fg-3);
	}
</style>
