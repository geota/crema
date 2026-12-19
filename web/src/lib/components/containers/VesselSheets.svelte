<script lang="ts" module>
	import type { ScaleRole } from '#lib/core/crema-core.js';

	/** Which of a readout's sheets is open, and for which scale. */
	export type VesselSheet = { kind: 'picker' | 'ledger'; role: ScaleRole } | null;
</script>

<script lang="ts">
	/**
	 * A weight readout's two sheets (#670): the long-press picker (the
	 * containers looked for on that scale, then Tare now, No container and Edit
	 * containers…) and the ledger of what went into the vessel. Picking tells
	 * the core only; "Tare now" is the readout's own tap.
	 */
	import CheckIcon from 'phosphor-svelte/lib/CheckIcon';
	import { goto } from '$app/navigation';
	import PhoneSheet from '#lib/shell/PhoneSheet.svelte';
	import { phoneLayout } from '#lib/shell/phone.svelte.js';
	import { getBeanStore } from '#lib/bean/store.svelte.js';
	import { getSettingsStore } from '#lib/settings/index.js';
	import { containersHref } from '#lib/components/grinders/devices-link.js';
	import type { CremaApp } from '#lib/state/index.js';
	import { containerRows, type VesselReadout } from '#lib/scale/vessel.js';

	let {
		app,
		sheet,
		readout,
		canTare,
		onTare,
		onClose
	}: {
		app: CremaApp | null;
		sheet: VesselSheet;
		/** The open sheet's scale's vessel. */
		readout: VesselReadout | null;
		canTare: boolean;
		/** The readout's own tap to tare. */
		onTare: (role: ScaleRole) => void;
		onClose: () => void;
	} = $props();

	const library = getBeanStore();
	const settings = getSettingsStore();
	const rows = $derived(
		sheet?.kind === 'picker' ? containerRows(library.allContainers, settings.current.weightUnit, sheet.role) : []
	);
	const activeId = $derived(sheet ? (app?.state.current.vessels?.[sheet.role].containerId ?? null) : null);
	const ledger = $derived(sheet?.kind === 'ledger' ? (readout?.ledger ?? null) : null);

	function pick(id: string | null): void {
		if (sheet) void app?.pickContainer(sheet.role, id);
		onClose();
	}
	function tare(): void {
		if (sheet) onTare(sheet.role);
		onClose();
	}
	function edit(): void {
		onClose();
		void goto(containersHref());
	}
</script>

<PhoneSheet open={sheet?.kind === 'picker'} {onClose} title="Which container?" compact dialog={!phoneLayout.current}>
	<div class="vmenu">
		{#each rows as row (row.id)}
			<button type="button" class={['vmenu-row', { 'is-on': row.id === activeId }]} aria-pressed={row.id === activeId} onclick={() => pick(row.id)}>
				<span class="vmenu-name">{row.name}</span>
				{#if row.id === activeId}<CheckIcon aria-hidden="true" />{/if}
				<span class="vmenu-g">{row.weight}</span>
			</button>
		{/each}
		{#if rows.length > 0}<hr />{/if}
		<button type="button" class="vmenu-row" disabled={!canTare} onclick={tare}>Tare now</button>
		<button type="button" class="vmenu-row" onclick={() => pick(null)}>No container</button>
		<button type="button" class="vmenu-row" onclick={edit}>Edit containers…</button>
	</div>
</PhoneSheet>

<PhoneSheet open={ledger != null} {onClose} title={ledger?.title ?? ''} subtitle={ledger?.total} dialog={!phoneLayout.current}>
	{#if ledger}
		<div class="vledger">
			<div class="vledger-stack" aria-hidden="true">
				{#each ledger.rows as row, i (i)}
					<i class={`is-${row.contents}`} style:height="{row.share * 100}%"></i>
				{/each}
			</div>
			<ul>
				{#each ledger.rows as row, i (i)}
					<li><span>{row.label}</span><span class="vmenu-g">{row.weight}</span></li>
				{/each}
			</ul>
		</div>
		<p class="vledger-foot">{ledger.empty}</p>
	{/if}
</PhoneSheet>

<style>
	.vmenu {
		display: flex;
		flex-direction: column;
		padding-top: 4px;
	}
	.vmenu hr {
		width: 100%;
		margin: 6px 0;
		border: 0;
		border-top: 1px solid rgba(var(--tint-rgb), 0.08);
	}
	.vmenu-row {
		display: flex;
		align-items: center;
		gap: 10px;
		min-height: 48px;
		padding: 0 12px;
		border: 0;
		border-radius: 12px;
		background: transparent;
		color: var(--fg-1);
		font: 500 15px var(--font-sans);
		text-align: left;
		cursor: pointer;
	}
	.vmenu-row:hover {
		background: rgba(var(--tint-rgb), 0.05);
	}
	.vmenu-row.is-on {
		background: rgba(var(--copper-rgb), 0.18);
	}
	.vmenu-row:disabled {
		opacity: 0.38;
		cursor: default;
	}
	.vmenu-row:focus-visible {
		outline: none;
		box-shadow: var(--shadow-focus);
	}
	.vmenu-name {
		flex: 1;
		min-width: 0;
		overflow-wrap: anywhere;
	}
	.vmenu-g {
		font-family: var(--font-mono);
		font-size: 13px;
		color: var(--fg-2);
		white-space: nowrap;
	}
	.vledger {
		display: flex;
		align-items: flex-end;
		gap: 18px;
		font-family: var(--font-sans);
	}
	.vledger-stack {
		flex: none;
		display: flex;
		flex-direction: column-reverse;
		width: 72px;
		height: 120px;
		overflow: hidden;
		border: 2px solid var(--fg-3);
		border-top: 0;
		border-radius: 0 0 14px 14px;
	}
	.vledger-stack i {
		display: block;
		background: rgba(var(--copper-rgb), 0.45);
	}
	.vledger-stack .is-ice,
	.vledger-stack .is-water {
		background: #9fc3d9;
	}
	.vledger-stack .is-beverage {
		background: #6b3e22;
	}
	.vledger-stack .is-milk {
		background: #ede3d2;
	}
	.vledger ul {
		flex: 1;
		min-width: 0;
		margin: 0;
		padding: 0;
		list-style: none;
	}
	.vledger li {
		display: flex;
		justify-content: space-between;
		gap: 12px;
		padding: 8px 0;
		border-bottom: 1px solid rgba(var(--tint-rgb), 0.08);
		font-size: 14px;
		color: var(--fg-1);
	}
	.vledger li:last-child {
		border-bottom: 0;
	}
	.vledger-foot {
		margin: 12px 0 0;
		font: 12px var(--font-mono);
		color: var(--fg-3);
	}
</style>
