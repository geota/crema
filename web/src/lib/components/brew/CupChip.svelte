<script lang="ts">
	/**
	 * `CupChip` — the "This cup" indicator in Brew's header (#662, the L4
	 * design): "This cup · 40 g · 94 °C", or "Set yesterday · …" when the
	 * changes are from an earlier day. Tapping it opens the list: one line
	 * per changed value with ↺, the unsaved grind ("Reset leaves it"), then
	 * Reset all and Save. The words come from the core (`cup_view`); hidden
	 * when there are no changes.
	 */
	import ArrowCounterClockwiseIcon from 'phosphor-svelte/lib/ArrowCounterClockwiseIcon';
	import type { CupItem, CupView } from '#lib/core/crema-core.js';

	let {
		view,
		saveLabel = 'Save',
		saveEnabled = true,
		place,
		onReset,
		onResetBrew,
		onResetMilk,
		onResetAll,
		onSave,
		onSaveGrind
	}: {
		/** The core's cup view. */
		view: CupView | null;
		/** Save's label (the core's `QuickSavePlan.label`). */
		saveLabel?: string;
		/** Save has something to write. */
		saveEnabled?: boolean;
		/** It has a place of fixed height, at the start or the end of a row: cut short to fit, its list opening from that side. */
		place?: 'start' | 'end';
		/** ↺ on one value. */
		onReset: (item: CupItem) => void;
		/** ↺ on the hand brew's typed dose (#1215). */
		onResetBrew?: () => void;
		/** ↺ on a Steam step's milk or time (#1494). */
		onResetMilk?: (stepId: string) => void;
		/** Reset all of this cup's changes. */
		onResetAll: () => void;
		/** Save each changed value to its owner. */
		onSave: () => void;
		/** Save the grind to the bag. */
		onSaveGrind?: () => void;
	} = $props();

	let open = $state(false);
	const listId = $props.id();
</script>

{#if view?.chip}
	<div class={['cup-chip-wrap', { 'is-slotted': place, 'is-end': place === 'end' }]}>
		<button
			type="button"
			class="cup-chip"
			aria-expanded={open}
			aria-controls={listId}
			onclick={() => (open = !open)}>{view.chip}</button
		>
		{#if open}
			<div class="cup-list" id={listId} role="group" aria-label="This cup's changes">
				{#if view.brewItem}
					<div class="cup-row">
						<span class="cup-label">{view.brewItem.label}</span>
						<span class="cup-value">{view.brewItem.value}</span>
						<button
							type="button"
							class="cup-reset"
							aria-label="Reset {view.brewItem.label}"
							onclick={() => onResetBrew?.()}
						>
							<ArrowCounterClockwiseIcon aria-hidden="true" />
						</button>
					</div>
				{/if}
				{#each view.items as item (item.field)}
					<div class="cup-row">
						<span class="cup-label">{item.label}</span>
						<span class="cup-value">{item.value}</span>
						<button
							type="button"
							class="cup-reset"
							aria-label="Reset {item.label}"
							onclick={() => onReset(item)}
						>
							<ArrowCounterClockwiseIcon aria-hidden="true" />
						</button>
					</div>
				{/each}
				{#each view.milkItems ?? [] as item (item.stepId)}
					<div class="cup-row">
						<span class="cup-label">{item.label}</span>
						<span class="cup-value">{item.value}</span>
						<button
							type="button"
							class="cup-reset"
							aria-label="Reset {item.label}"
							onclick={() => onResetMilk?.(item.stepId)}
						>
							<ArrowCounterClockwiseIcon aria-hidden="true" />
						</button>
					</div>
				{/each}
				{#if view.grindItem}
					<div class="cup-row">
						<span class="cup-label">{view.grindItem}</span>
						<span class="cup-note">Reset leaves it</span>
						{#if onSaveGrind}
							<button type="button" class="cup-btn" onclick={onSaveGrind}>Save</button>
						{/if}
					</div>
				{/if}
				<div class="cup-actions">
					<button
						type="button"
						class="cup-btn"
						onclick={() => {
							open = false;
							onResetAll();
						}}>Reset all</button
					>
					<button
						type="button"
						class="cup-btn is-primary"
						disabled={!saveEnabled}
						onclick={() => {
							open = false;
							onSave();
						}}>{saveLabel}</button
					>
				</div>
			</div>
		{/if}
	</div>
{/if}

<style>
	.cup-chip-wrap {
		position: relative;
		display: inline-block;
	}
	.cup-chip {
		border: 1px solid rgba(var(--copper-rgb), 0.45);
		background: rgba(var(--copper-rgb), 0.1);
		color: var(--fg-accent);
		border-radius: 999px;
		padding: 4px 12px;
		font-size: 13px;
		font-style: italic;
		cursor: pointer;
	}
	.is-slotted {
		display: flex;
		min-width: 0;
	}
	.is-slotted .cup-chip {
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.cup-list {
		position: absolute;
		z-index: 20;
		top: calc(100% + 6px);
		left: 0;
		min-width: 260px;
		padding: 10px;
		border-radius: 12px;
		background: var(--bg-surface-2);
		border: 1px solid rgba(var(--tint-rgb), 0.12);
		box-shadow: 0 8px 24px rgba(0, 0, 0, 0.3);
		display: flex;
		flex-direction: column;
		gap: 6px;
	}
	.is-end .cup-list {
		right: 0;
		left: auto;
	}
	.cup-row {
		display: flex;
		align-items: center;
		gap: 8px;
		font-size: 13px;
	}
	.cup-label {
		flex: 1 1 auto;
		color: var(--fg-1);
	}
	.cup-value {
		font-style: italic;
		color: var(--fg-accent);
	}
	.cup-note {
		font-size: 11px;
		color: var(--fg-muted);
	}
	.cup-reset {
		border: 0;
		background: transparent;
		color: var(--fg-muted);
		cursor: pointer;
		display: flex;
		padding: 4px;
	}
	.cup-actions {
		display: flex;
		justify-content: flex-end;
		gap: 8px;
		margin-top: 4px;
	}
	.cup-btn {
		border: 1px solid rgba(var(--tint-rgb), 0.15);
		background: transparent;
		color: var(--fg-1);
		border-radius: 8px;
		padding: 4px 10px;
		font-size: 13px;
		cursor: pointer;
	}
	.cup-btn.is-primary {
		background: rgba(var(--copper-rgb), 0.2);
		border-color: rgba(var(--copper-rgb), 0.45);
	}
	.cup-btn:disabled {
		opacity: 0.5;
		cursor: default;
	}
</style>
