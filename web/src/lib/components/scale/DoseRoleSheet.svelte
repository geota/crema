<script lang="ts">
	/**
	 * `DoseRoleSheet` — "Which one weighs the dose?" (#666, the dual-scale
	 * design's RoleSheet; Android's `DoseRoleSheet`, #665 a2). A new scale
	 * connected beside the remembered cup scale. Each shows its live weight;
	 * the one something was just put on lights up, is selected, and the
	 * primary button names it. Picking the old cup scale swaps the roles.
	 * "Not now" disconnects the new scale and remembers nothing.
	 */
	import { untrack } from 'svelte';
	import { convertWeight, type WeightUnit } from '#lib/settings/index.js';
	import { roleMoved } from '#lib/scale/dose-scale.js';

	interface Props {
		/** The cup scale's label ("BOOKOO Themis Ultra · …D66A"). */
		cupLabel: string;
		/** The cup scale's name, for the button. */
		cupName: string;
		cupWeight: number | null;
		/** The new scale's label and name. */
		doseLabel: string;
		doseName: string;
		doseWeight: number | null;
		weightUnit: WeightUnit;
		/** `true`: the new scale weighs the dose; `false`: the old cup scale does (a swap). */
		onConfirm: (doseIsNew: boolean) => void;
		onNotNow: () => void;
	}

	let {
		cupLabel,
		cupName,
		cupWeight,
		doseLabel,
		doseName,
		doseWeight,
		weightUnit,
		onConfirm,
		onNotNow
	}: Props = $props();

	// The weights when the sheet opened: the one that moves is the dose scale.
	const cupAtOpen = untrack(() => cupWeight ?? 0);
	const doseAtOpen = untrack(() => doseWeight ?? 0);
	const cupMoved = $derived(roleMoved(cupWeight, cupAtOpen));
	const doseMoved = $derived(roleMoved(doseWeight, doseAtOpen));

	/** The user's own pick, once they make one; until then the scale that moved. */
	let picked = $state<'cup' | 'dose' | null>(null);
	const choice = $derived(picked ?? (cupMoved && !doseMoved ? 'cup' : 'dose'));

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
		if (e.key === 'Escape') {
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
			<span class="t-eyebrow">Two scales connected</span>
			<h2 id="drs-title">Which one weighs the dose?</h2>
			<p id="drs-body">
				Put your dosing cup on the scale by the grinder. The other stays under the cup and runs the
				shot as it does today.
			</p>
		</div>
		<div class="drs-opts" role="radiogroup" aria-label="Dose scale">
			{#each [{ role: 'cup', label: cupLabel, sub: 'your scale until now', g: cupWeight, moved: cupMoved }, { role: 'dose', label: doseLabel, sub: 'just connected', g: doseWeight, moved: doseMoved }] as opt (opt.role)}
				{@const w = fmt(opt.g)}
				<label class={['drs-opt', { 'is-picked': choice === opt.role, 'is-moved': opt.moved }]}>
					<span class="drs-opt-top">
						<span class="drs-opt-name">{opt.label}</span>
						<input
							type="radio"
							name="drs-dose"
							value={opt.role}
							checked={choice === opt.role}
							onchange={() => (picked = opt.role as 'cup' | 'dose')}
						/>
					</span>
					<span class="drs-opt-sub">{opt.moved ? 'Something just went on this one' : opt.sub}</span>
					<span class="drs-opt-g">{w.value}<em>{w.unit}</em></span>
				</label>
			{/each}
		</div>
		<div class="drs-actions">
			<button type="button" class="drs-btn" onclick={onNotNow}>Not now</button>
			<button type="button" class="drs-btn drs-primary" onclick={() => onConfirm(choice === 'dose')}>
				{choice === 'dose' ? doseName : cupName} weighs the dose
			</button>
		</div>
		<p class="drs-note">
			"Not now" disconnects the new scale; nothing is remembered. You can change roles later in
			Devices › Scale › Swap roles.
		</p>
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
		cursor: pointer;
	}
	.drs-opt.is-picked {
		border-color: var(--copper-500);
	}
	.drs-opt-top {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 8px;
	}
	.drs-opt-name {
		font-family: var(--font-sans);
		font-size: 14px;
		font-weight: 600;
		overflow-wrap: anywhere;
	}
	.drs-opt-top input {
		accent-color: var(--copper-500);
		width: 18px;
		height: 18px;
		flex: none;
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
	@media (max-width: 560px) {
		.drs-opts {
			flex-direction: column;
		}
	}
</style>
