<script lang="ts">
	import { untrack } from 'svelte';
	import { convertWeight, type WeightUnit } from '#lib/settings/index.js';
	import { roleMoved } from '#lib/scale/dose-scale.js';

	let { role, candidateLabel, otherLabel, candidateWeight, otherWeight, canConfirm, locked, weightUnit, onConfirm, onNotNow }: {
		role: string; candidateLabel: string; otherLabel: string | null;
		candidateWeight: number | null; otherWeight: number | null;
		canConfirm: boolean; locked: boolean; weightUnit: WeightUnit;
		onConfirm: () => void; onNotNow: () => void;
	} = $props();
	const candidateAtOpen = untrack(() => candidateWeight ?? 0);
	const otherAtOpen = untrack(() => otherWeight ?? 0);
	const candidateMoved = $derived(roleMoved(candidateWeight, candidateAtOpen));
	const otherMoved = $derived(roleMoved(otherWeight, otherAtOpen));
	/** Focus the primary button on open; hand focus back to the opener on close. */
	function focusPrimary(node: HTMLElement): () => void {
		const opener = document.activeElement instanceof HTMLElement ? document.activeElement : null;
		queueMicrotask(() => node.querySelector<HTMLButtonElement>('.drs-primary')?.focus());
		return () => {
			if (opener?.isConnected) opener.focus();
		};
	}

	function fmt(g: number | null): { value: string; unit: string } {
		return convertWeight(g ?? 0, weightUnit);
	}

	function onKeydown(e: KeyboardEvent): void {
		if (e.key === 'Escape' && !locked) {
			e.stopPropagation();
			onNotNow();
		}
	}
</script>

<svelte:document onkeydown={onKeydown} />

<div class="drs-scrim" role="presentation">
	<div
		class="drs-panel"
		role="dialog"
		aria-modal="true"
		aria-labelledby="drs-title"
		aria-describedby="drs-body"
		tabindex="-1"
		{@attach focusPrimary}
	>
		<div class="drs-head">
			<span class="t-eyebrow">Identify scale</span>
			<h2 id="drs-title">Confirm {role.toLowerCase()}</h2>
			<p id="drs-body">{#if otherLabel}Put something on the intended scale to check which reading changes. {/if}Only the newly selected scale can be assigned to this role.</p>
		</div>
		<div class="drs-opts">
			{#each [{ label: candidateLabel, sub: 'Newly selected', g: candidateWeight, moved: candidateMoved, candidate: true }, ...(otherLabel ? [{ label: otherLabel, sub: 'Already assigned', g: otherWeight, moved: otherMoved, candidate: false }] : [])] as opt (opt.candidate)}
				{@const w = fmt(opt.g)}
				<div class={['drs-opt', { 'is-picked': opt.candidate, 'is-moved': opt.moved }]}>
					<span class="drs-opt-name">{opt.label}</span>
					<span class="drs-opt-sub">{opt.moved ? 'Weight changed' : opt.sub}</span>
					<span class="drs-opt-g">{#if opt.g == null}—{:else}{w.value}<em>{w.unit}</em>{/if}</span>
				</div>
			{/each}
		</div>
		<div class="drs-actions">
			<button type="button" class="drs-btn" disabled={locked} onclick={() => onNotNow()}>Cancel</button>
			<button type="button" class="drs-btn drs-primary" disabled={!canConfirm} onclick={() => onConfirm()}>
				Use {candidateLabel} as {role.toLowerCase()}
			</button>
		</div>
		<p class="drs-note">Cancel if this is the wrong scale. Existing assignments stay unchanged.{#if locked} Finish the shot first.{/if}</p>
	</div>
</div>

<style>
	.drs-scrim {
		position: fixed;
		inset: 0;
		/* Above the closing phone Devices sheet, below ConfirmDialog and toasts. */
		z-index: 1020;
		display: flex;
		align-items: center;
		justify-content: center;
		padding: 16px;
		background: rgba(0, 0, 0, 0.55);
	}
	.drs-panel {
		display: flex;
		flex-direction: column;
		gap: 18px;
		width: min(640px, 100%);
		max-height: calc(100dvh - 32px);
		overflow-y: auto;
		box-sizing: border-box;
		padding: 24px;
		border-radius: var(--radius-lg, 14px);
		background: var(--bg-raised, var(--bg-surface));
		color: var(--fg-1);
	}
	.drs-head {
		display: flex;
		flex-direction: column;
		gap: 6px;
	}
	.drs-head h2 {
		margin: 0;
		font-family: var(--font-serif);
		font-weight: 400;
		font-size: 26px;
	}
	.drs-head p,
	.drs-note {
		margin: 0;
		font-family: var(--font-sans);
		font-size: 13px;
		line-height: 1.45;
		color: var(--fg-3);
	}
	.drs-note {
		font-size: 11px;
	}
	.drs-opts {
		display: flex;
		gap: 12px;
	}
	.drs-opt {
		flex: 1;
		min-width: 0;
		display: flex;
		flex-direction: column;
		gap: 8px;
		padding: 16px;
		border-radius: 14px;
		background: var(--bg-surface);
		border: 2px solid rgba(var(--tint-rgb), 0.08);
	}
	.drs-opt.is-picked {
		border-color: var(--copper-500);
	}
	.drs-opt-name {
		font-family: var(--font-sans);
		font-size: 14px;
		font-weight: 600;
		overflow-wrap: anywhere;
	}
	.drs-opt-sub {
		font-family: var(--font-mono);
		font-size: 11px;
		color: var(--fg-3);
	}
	.drs-opt.is-moved .drs-opt-sub {
		color: var(--copper-500);
	}
	.drs-opt-g {
		font-family: var(--font-mono);
		font-variant-numeric: tabular-nums;
		font-size: 32px;
		line-height: 1;
	}
	.drs-opt-g em {
		font-style: normal;
		font-size: 14px;
		color: var(--fg-3);
		margin-left: 3px;
	}
	.drs-actions {
		display: flex;
		justify-content: flex-end;
		gap: 10px;
		flex-wrap: wrap;
	}
	.drs-btn {
		min-height: 44px;
		padding: 0 18px;
		border-radius: 999px;
		border: 1px solid rgba(var(--tint-rgb), 0.16);
		background: transparent;
		color: var(--fg-1);
		font-family: var(--font-sans);
		font-size: 14px;
		cursor: pointer;
	}
	.drs-primary {
		border: 0;
		background: var(--copper-500);
		color: var(--fg-on-accent);
		font-weight: 600;
	}
	.drs-btn:disabled { opacity: 0.45; cursor: not-allowed; }
	@media (max-width: 560px) {
		.drs-opts {
			flex-direction: column;
		}
	}
</style>
