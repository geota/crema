<script lang="ts">
	/**
	 * Settings ▸ Calibration ▸ Flow calibration's switch, "On the machine
	 * now" and the profile list (#674, spec §9.4). The Machine default row
	 * sits between them, in `CalibrationSection` (its type-to-confirm stays
	 * there). Each row opens the profile's sheet; "Set a value for another
	 * profile" picks one from the library.
	 */
	import type { Snippet } from 'svelte';
	import { FlowCalMachine } from '#lib/core/crema-core.js';
	import { getFlowCalStore } from '#lib/flow-cal/store.svelte.js';
	import { getProfileStore } from '#lib/profiles/index.js';
	import {
		flagLine,
		machineLine,
		statusLine,
		suggestionsLine,
		suggestsLine,
		times
	} from '#lib/flow-cal/copy.js';
	import StGroup from '../settings/StGroup.svelte';
	import StRow from '../settings/StRow.svelte';
	import StToggle from '../settings/StToggle.svelte';

	let {
		connected,
		scaleConnected,
		machineDefault
	}: {
		connected: boolean;
		scaleConnected: boolean;
		/** The Machine default row (it keeps its type-to-confirm). */
		machineDefault: Snippet;
	} = $props();

	const flowCal = getFlowCalStore();
	const library = getProfileStore();
	const view = $derived(flowCal.view);
	const ready = $derived(view?.machine === FlowCalMachine.Ready);
	const locked = $derived(!connected || !ready || (view?.remote ?? false));
	const rows = $derived(
		(view?.profiles ?? []).filter((p) => p.status.type !== 'unavailable')
	);
	let picking = $state(false);
	let pickId = $state('');

	function nameOf(id: string): string {
		return library.get(id)?.name ?? 'Unknown profile';
	}

	function pick(): void {
		if (pickId) flowCal.open(pickId);
		picking = false;
		pickId = '';
	}
</script>

<StGroup title="Flow calibration">
	<StRow
		title="Auto flow calibration"
		needsConnection={!connected}
		sub={view ? machineLine(view, scaleConnected) : undefined}
	>
		{#snippet control()}
			<StToggle
				on={view?.switchOn ?? false}
				disabled={locked}
				label="Auto flow calibration"
				onChange={(on) => flowCal.setSwitch(on)}
			/>
		{/snippet}
		{#snippet hint()}
			{#if view && suggestionsLine(view)}
				<span data-testid="flow-cal-suggestions">{suggestionsLine(view)}</span>
			{/if}
			{#if view?.remote}<span>Change on the hub.</span>{/if}
		{/snippet}
	</StRow>
	{@render machineDefault()}
	<StRow
		title="On the machine now"
		needsConnection={!connected}
		sub="What the DE1 reports, for the active profile."
	>
		{#snippet control()}
			<span class="fc-now" data-testid="flow-cal-now">{times(view?.readBack)}</span>
		{/snippet}
	</StRow>
</StGroup>

{#if ready}
	<StGroup title="Profiles">
		{#if rows.length === 0}
			<p class="fc-empty">Profiles appear here once you've pulled a shot with them.</p>
		{/if}
		{#each rows as p (p.profileId)}
			{@const status = statusLine(p.status)}
			<button
				type="button"
				class="fc-row"
				onclick={() => flowCal.open(p.profileId)}
				data-testid="flow-cal-row"
			>
				<span class="fc-name">{nameOf(p.profileId)}</span>
				<span class="fc-state fc-tone-{status.tone}">
					<span aria-hidden="true"
						>{status.tone === 'amber' ? '▲' : status.tone === 'plain' ? '○' : '●'}</span
					>
					{p.status.type === 'suggests' && p.suggestion != null
						? suggestsLine(p.suggestion, p.value)
						: status.text}
					{#if flagLine(p, view?.cap ?? 2000)}
						<span class="fc-flag">· {flagLine(p, view?.cap ?? 2000)}</span>
					{/if}
				</span>
				<span class="fc-val" class:fc-flag={p.unusuallyHigh}>{times(p.value)} ›</span>
			</button>
		{/each}
		{#if picking}
			<div class="fc-pick">
				<select bind:value={pickId} aria-label="Profile">
					<option value="">Choose a profile…</option>
					{#each library.all as lp (lp.id)}
						<option value={lp.id}>{lp.name}</option>
					{/each}
				</select>
				<button type="button" class="st-btn st-btn-secondary" disabled={!pickId} onclick={pick}
					>Open</button
				>
			</div>
		{:else}
			<button type="button" class="st-btn st-btn-secondary fc-add" onclick={() => (picking = true)}
				>+ Set a value for another profile</button
			>
		{/if}
		<p class="fc-empty">Calibration belongs to this DE1 and is never shared with a profile.</p>
	</StGroup>
{/if}

<style>
	.fc-now,
	.fc-val {
		font-family: var(--font-mono);
	}
	.fc-row {
		display: grid;
		grid-template-columns: minmax(0, 1fr) auto;
		grid-template-areas: 'name val' 'state val';
		gap: 2px 12px;
		width: 100%;
		text-align: left;
		background: none;
		border: none;
		border-top: 1px solid rgba(var(--tint-rgb), 0.08);
		color: var(--fg-1);
		padding: 10px 16px;
		cursor: pointer;
	}
	.fc-name {
		grid-area: name;
	}
	.fc-state {
		grid-area: state;
		font-size: 13px;
		color: var(--fg-2);
	}
	.fc-val {
		grid-area: val;
		align-self: center;
	}
	.fc-tone-copper > span:first-child {
		color: rgb(var(--copper-rgb));
	}
	.fc-tone-green > span:first-child {
		color: var(--success, #4caf50);
	}
	.fc-tone-amber,
	.fc-flag {
		color: var(--warning);
	}
	.fc-empty {
		font-size: 13px;
		color: var(--fg-3);
		padding: 8px 16px;
		margin: 0;
	}
	.fc-add {
		margin: 8px 16px;
	}
	.fc-pick {
		display: flex;
		gap: 8px;
		padding: 8px 16px;
	}
</style>
