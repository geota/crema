<script lang="ts">
	/**
	 * Devices › Scale › Containers (#670): the vessels whose empty weight is
	 * stored, each with its scale, usual contents and capacity, and Add and
	 * Edit, which open the sheet.
	 */
	import PlusIcon from 'phosphor-svelte/lib/PlusIcon';
	import { getBeanStore } from '#lib/bean/store.svelte.js';
	import type { Container } from '#lib/bean/container.js';
	import { CONTAINERS_ID } from '#lib/components/grinders/devices-link.js';
	import { getSettingsStore } from '#lib/settings/index.js';
	import type { CremaApp } from '#lib/state/index.js';
	import { containerRows } from '#lib/scale/vessel.js';
	import ContainerIcon from './ContainerIcon.svelte';
	import ContainerSheet from './ContainerSheet.svelte';

	let { app }: { app: CremaApp | null } = $props();

	const library = getBeanStore();
	const settings = getSettingsStore();
	const rows = $derived(containerRows(library.allContainers, settings.current.weightUnit));
	let sheet = $state.raw<{ container: Container | null } | null>(null);

	const stored = (id: string): Container | null => library.containers.find((c) => c.id === id) ?? null;
</script>

<section class="ct" id={CONTAINERS_ID} aria-labelledby="ct-title">
	<header>
		<h2 id="ct-title">Containers{rows.length > 0 ? ` · ${rows.length}` : ''}</h2>
		<button type="button" class="ct-btn is-tonal" aria-haspopup="dialog" onclick={() => (sheet = { container: null })}>
			<PlusIcon aria-hidden="true" />Add container
		</button>
	</header>
	{#if rows.length > 0}
		<ul>
			{#each rows as row (row.id)}
				{@const c = stored(row.id)}
				<li>
					<span class="ct-icon">{#if c}<ContainerIcon shape={c.shape} />{/if}</span>
					<span class="ct-text">
						<span class="ct-name">{row.name}</span>
						<span class="ct-sub">{row.sub}</span>
					</span>
					<span class="ct-g">{row.weight}</span>
					<button type="button" class="ct-btn" aria-label="Edit {row.name}" aria-haspopup="dialog" onclick={() => (sheet = { container: c })}>Edit</button>
				</li>
			{/each}
		</ul>
	{/if}
</section>

{#if sheet}<ContainerSheet {app} container={sheet.container} onClose={() => (sheet = null)} />{/if}

<style>
	.ct {
		overflow: hidden;
		border: 1px solid rgba(var(--tint-rgb), 0.06);
		border-radius: 16px;
		background: var(--bg-surface);
		font-family: var(--font-sans);
	}
	header {
		display: flex;
		align-items: center;
		gap: 12px;
		padding: 12px 12px 12px 18px;
	}
	h2 {
		flex: 1;
		margin: 0;
		font: 600 16px var(--font-sans);
		color: var(--fg-1);
	}
	ul {
		margin: 0;
		padding: 0;
		list-style: none;
	}
	li {
		display: flex;
		align-items: center;
		gap: 12px;
		padding: 10px 12px 10px 18px;
		border-top: 1px solid rgba(var(--tint-rgb), 0.06);
	}
	.ct-icon {
		flex: none;
		display: inline-flex;
		align-items: center;
		justify-content: center;
		width: 40px;
		height: 40px;
		border-radius: 12px;
		background: rgba(var(--tint-rgb), 0.05);
		color: var(--copper-400);
		font-size: 19px;
	}
	.ct-text {
		flex: 1;
		min-width: 0;
		display: flex;
		flex-direction: column;
		gap: 2px;
	}
	.ct-name {
		font-size: 15px;
		font-weight: 500;
		color: var(--fg-1);
		overflow-wrap: anywhere;
	}
	.ct-sub {
		font-size: 12.5px;
		line-height: 1.4;
		color: var(--fg-3);
	}
	.ct-g {
		flex: none;
		font: 13.5px var(--font-mono);
		color: var(--fg-2);
	}
	.ct-btn {
		flex: none;
		display: inline-flex;
		align-items: center;
		gap: 8px;
		min-height: 40px;
		padding: 0 14px;
		border: 0;
		border-radius: var(--radius-pill);
		background: transparent;
		box-shadow: inset 0 0 0 1px rgba(var(--tint-rgb), 0.16);
		color: var(--fg-2);
		font: 600 13.5px var(--font-sans);
		cursor: pointer;
	}
	.ct-btn.is-tonal {
		background: rgba(var(--copper-rgb), 0.18);
		box-shadow: none;
		color: var(--fg-1);
	}
	.ct-btn:focus-visible {
		outline: none;
		box-shadow: var(--shadow-focus);
	}
</style>
