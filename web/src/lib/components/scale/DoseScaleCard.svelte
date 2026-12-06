<script lang="ts">
	/**
	 * `DoseScaleCard` — Devices › Scale's Dose scale card (#666, the
	 * dual-scale design's Main; Android's `DoseScaleCard`, #665 a2). With no
	 * dose scale: what it's for, and **Add a dose scale** (its own chooser).
	 * With one: its name and short id, a link dot, the live weight and Tare
	 * (the core's `tare_dose_scale`), the dose follow's status line, "Fill
	 * Brew's dose", what its buttons do, and Disconnect (which forgets it).
	 * **Reconnect** shows when the browser can't reconnect it by itself.
	 */
	import PlusIcon from 'phosphor-svelte/lib/PlusIcon';
	import type { DoseScaleView } from '#lib/state/ui-state.svelte.js';
	import { convertWeight, type WeightUnit } from '#lib/settings/index.js';
	import { doseButtonsSub, doseStatusLine, scaleLabel } from '#lib/scale/dose-scale.js';

	interface Props {
		dose: DoseScaleView;
		/** The remembered dose scale's name and browser id, for its label while it's down. */
		rememberedName?: string | null;
		rememberedId?: string | null;
		weightUnit: WeightUnit;
		/** The browser can't reconnect a remembered scale by itself (no `getDevices`). */
		manualReconnect: boolean;
		/** Phone layout: the card stacks full width. */
		phone?: boolean;
		onAdd: () => void;
		onReconnect: () => void;
		onTare: () => void;
		onFill: (on: boolean) => void;
		onDisconnect: () => void;
	}

	let {
		dose,
		rememberedName = null,
		rememberedId = null,
		weightUnit,
		manualReconnect,
		phone = false,
		onAdd,
		onReconnect,
		onTare,
		onFill,
		onDisconnect
	}: Props = $props();

	const connected = $derived(dose.state === 'ready');
	const present = $derived(dose.remembered || dose.state !== 'idle');
	const name = $derived(dose.name ?? rememberedName);
	const id = $derived(dose.deviceId ?? rememberedId);
	const label = $derived(scaleLabel(name, null, id));
	const weight = $derived(convertWeight(connected ? (dose.weight ?? 0) : 0, weightUnit));
	const status = $derived(doseStatusLine(dose.follow, name ?? 'Dose scale', weightUnit));
	const busy = $derived(
		dose.state === 'connecting' || dose.state === 'subscribing' || dose.state === 'reconnecting'
	);
	const buttons = $derived(connected ? (dose.capabilities?.buttons ?? null) : null);
</script>

<section class={['dsc', { 'is-on': connected, 'is-phone': phone }]} aria-label="Dose scale">
	<div class="dsc-top">
		<span class="dsc-pill">Dose scale</span>
		{#if present}
			<span class="dsc-meta">
				<span class={['dsc-dot', { 'is-on': connected, 'is-busy': busy }]} aria-hidden="true"></span>
				{#if name != null || id != null}{label}{:else}{busy ? 'Connecting…' : 'Not connected'}{/if}
			</span>
		{/if}
	</div>

	{#if !present}
		<p class="dsc-hint">
			A second scale beside the grinder. Its steady weight fills Brew's dose; it never touches the
			shot.
		</p>
		<button type="button" class="dsc-btn" onclick={onAdd}>
			<PlusIcon aria-hidden="true" /> Add a dose scale
		</button>
	{:else}
		<p class="dsc-hint">Beside the grinder. A steady weight fills Brew's dose. Never touches the shot.</p>
		<div class="dsc-readout">
			<div class="dsc-weight-wrap">
				<span class={['dsc-weight', { 'is-off': !connected }]}
					>{weight.value}<em>{weight.unit}</em></span
				>
				<span class="dsc-status">{connected ? status : busy ? 'Connecting…' : 'Not connected'}</span>
			</div>
			{#if connected}
				<button type="button" class="dsc-tare" onclick={onTare}>Tare</button>
			{:else if manualReconnect && !busy}
				<button type="button" class="dsc-btn" onclick={onReconnect}>Reconnect dose scale</button>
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
		<div class="dsc-foot">
			<button type="button" class="dsc-btn is-danger" onclick={onDisconnect}>
				Disconnect dose scale
			</button>
		</div>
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
	.dsc-top {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 12px;
	}
	.dsc-pill {
		display: inline-flex;
		align-items: center;
		padding: 5px 10px;
		border-radius: 999px;
		background: rgba(var(--tint-rgb), 0.08);
		color: var(--fg-1);
		font-family: var(--font-sans);
		font-size: 12px;
		font-weight: 600;
	}
	.dsc-meta {
		display: inline-flex;
		align-items: center;
		gap: 6px;
		min-width: 0;
		font-family: var(--font-mono);
		font-size: 12px;
		color: var(--fg-3);
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.dsc-dot {
		flex: none;
		width: 8px;
		height: 8px;
		border-radius: 50%;
		background: rgba(var(--tint-rgb), 0.25);
	}
	.dsc-dot.is-on {
		background: var(--success);
	}
	.dsc-dot.is-busy {
		background: var(--warning);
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
	.dsc-btn {
		display: inline-flex;
		align-items: center;
		gap: 8px;
		align-self: flex-start;
		min-height: 44px;
		padding: 0 16px;
		border: 1px solid rgba(var(--tint-rgb), 0.16);
		border-radius: 999px;
		background: transparent;
		color: var(--fg-1);
		font-family: var(--font-sans);
		font-size: 13px;
		cursor: pointer;
	}
	.dsc-btn:hover {
		background: rgba(var(--tint-rgb), 0.06);
	}
	.dsc-btn.is-danger:hover {
		background: rgba(var(--danger-rgb), 0.12);
		border-color: rgba(var(--danger-rgb), 0.4);
		color: var(--danger);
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
	.dsc-foot {
		display: flex;
		justify-content: flex-end;
	}
</style>
