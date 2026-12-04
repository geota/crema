<script lang="ts">
	/**
	 * The profile flow sheet (#674, spec §9.6.1): one profile's flow
	 * calibration. Opens from a Settings row, the Brew chip or shot detail
	 * (`getFlowCalStore().open(id)`); mounted once in the root layout.
	 *
	 * Auto | Fixed with the switch on, Machine default | Fixed with it off.
	 * Fixed pre-fills the current value and writes on Apply; Auto (or the
	 * default) writes at once. Every write goes through the core, which waits
	 * for the machine to be idle. Read-only during a shot, and on a remote.
	 */
	import { untrack } from 'svelte';
	import { FlowCalMode, FlowCalTone } from '#lib/core/crema-core.js';
	import { getFlowCalStore } from '#lib/flow-cal/store.svelte.js';
	import { getProfileStore } from '#lib/profiles/index.js';
	import { times } from '#lib/flow-cal/copy.js';

	const flowCal = getFlowCalStore();
	const profiles = getProfileStore();

	const view = $derived(flowCal.view);
	const id = $derived(flowCal.sheetProfileId);
	const profile = $derived(view?.profiles.find((p) => p.profileId === id) ?? null);
	const name = $derived(id ? (profiles.get(id)?.name ?? 'This profile') : '');
	const active = $derived(id != null && view?.activeProfileId === id);
	const locked = $derived(view == null || view.inShot || view.remote);
	/** The core's words for this profile and the machine, names filled. */
	const copy = $derived(profile?.copy ?? null);
	const machineCopy = $derived(view?.copy ?? null);
	const t = (raw: string | null | undefined): string => (raw ? flowCal.text(raw) : '');
	const big = $derived(active ? times(view?.readBack) : times(profile?.value));

	/** The value the Fixed editor starts from: the remembered Fixed value,
	 *  else what the profile pours at. */
	function seedFor(profileId: string | null): number {
		return untrack(() => {
			const p = flowCal.view?.profiles.find((x) => x.profileId === profileId);
			return Math.round(p?.fixed ?? p?.value ?? flowCal.view?.machineDefault ?? 1000) / 1000;
		});
	}
	/** The Fixed stepper's draft, ×; starts over when another profile opens. */
	let draft = $derived(seedFor(id));
	/** Whether the Fixed editor is open (the Fixed choice, before Apply);
	 *  closed when another profile opens. */
	let editingFixed = $derived.by<boolean>(() => {
		void id;
		return false;
	});

	const fixedMin = $derived((view?.fixedMin ?? 500) / 1000);
	const fixedMax = $derived((view?.fixedMax ?? 2000) / 1000);
	const isFixed = $derived(profile?.mode === FlowCalMode.Fixed);
	const showFixedEditor = $derived(isFixed || editingFixed);

	function clampDraft(v: number): number {
		if (!Number.isFinite(v)) return draft;
		return Math.round(Math.min(fixedMax, Math.max(fixedMin, v)) * 100) / 100;
	}

	async function chooseLeft(): Promise<void> {
		if (locked || !id) return;
		editingFixed = false;
		if (isFixed) await flowCal.setFixed(id, null);
	}

	function chooseFixed(): void {
		if (locked) return;
		editingFixed = true;
	}

	async function applyFixed(): Promise<void> {
		if (locked || !id) return;
		await flowCal.setFixed(id, clampDraft(draft));
		editingFixed = false;
	}

	function close(): void {
		flowCal.close();
	}

	function onKeydown(e: KeyboardEvent): void {
		if (id != null && e.key === 'Escape') close();
	}

	/** History, newest first (the core's order); only the newest has Undo. */
	const history = $derived(copy?.history ?? []);
</script>

<svelte:window onkeydown={onKeydown} />

{#if id != null && view != null}
	<div class="fc-scrim" role="presentation" onclick={close}>
		<div
			class="fc-sheet"
			role="dialog"
			aria-modal="true"
			aria-labelledby="fc-sheet-title"
			tabindex="-1"
			onclick={(e) => e.stopPropagation()}
			onkeydown={(e) => e.stopPropagation()}
			data-testid="flow-cal-sheet"
		>
			<div class="fc-head">
				<div class="t-eyebrow">Flow calibration</div>
				<h2 id="fc-sheet-title">{name}</h2>
				<button type="button" class="fc-close" aria-label="Close" onclick={close}>×</button>
			</div>

			<div class="fc-value" class:fc-amber={copy?.tone === FlowCalTone.Amber || profile?.unusuallyHigh}>
				{big}
			</div>
			{#if copy}
				<div class="fc-status fc-tone-{copy.tone}" data-testid="flow-cal-sheet-status">
					<span class="fc-dot" aria-hidden="true">{copy.dot}</span>
					{t(copy.row)}
				</div>
				{#if copy.flag}
					<div class="fc-flag">{copy.flag}</div>
				{/if}
			{/if}

			{#if locked}
				<p class="fc-note" data-testid="flow-cal-locked">
					{view.remote ? 'Change on the hub.' : machineCopy?.inShotNote}
				</p>
			{/if}

			{#if profile?.mode !== FlowCalMode.Ineligible}
				<div class="fc-segment" role="radiogroup" aria-label="Flow calibration mode">
					<button
						type="button"
						role="radio"
						aria-checked={!showFixedEditor}
						class:fc-on={!showFixedEditor}
						disabled={locked}
						onclick={chooseLeft}>{machineCopy?.leftChoice}</button
					>
					<button
						type="button"
						role="radio"
						aria-checked={showFixedEditor}
						class:fc-on={showFixedEditor}
						disabled={locked}
						onclick={chooseFixed}>Fixed</button
					>
				</div>
			{/if}

			{#if showFixedEditor}
				<div class="fc-block">
					<label class="fc-fixed">
						<span>Fixed ×</span>
						<input
							type="number"
							min={fixedMin}
							max={fixedMax}
							step="0.01"
							value={draft.toFixed(2)}
							disabled={locked}
							oninput={(e) => (draft = Number((e.target as HTMLInputElement).value))}
							aria-label="Fixed multiplier"
						/>
					</label>
					<button
						type="button"
						class="st-btn st-btn-secondary"
						disabled={locked || (isFixed && Math.round(clampDraft(draft) * 1000) === profile?.fixed)}
						onclick={applyFixed}>Apply</button
					>
				</div>
			{/if}

			{#if view.notApplied && active && (view.notApplied.profileId == null || view.notApplied.profileId === id)}
				<div class="fc-card fc-card-amber" role="alert" data-testid="flow-cal-not-applied">
					<strong>The value didn't take</strong>
					<p>{t(machineCopy?.notApplied)}</p>
					<button
						type="button"
						class="st-btn st-btn-secondary"
						disabled={locked}
						onclick={() => flowCal.tryAgain()}>Try again</button
					>
				</div>
			{:else if view.attention && (view.attention.profileId === id || (active && view.attention.profileId == null))}
				<div class="fc-card fc-card-amber" role="alert" data-testid="flow-cal-attention">
					<strong>▲ The machine's value changed outside Crema</strong>
					<p>{t(machineCopy?.attention)}</p>
					<div class="fc-actions">
						{#if machineCopy?.attentionUse}
							<button
								type="button"
								class="st-btn st-btn-secondary"
								disabled={locked}
								onclick={() => flowCal.resolveAttention(false)}
								>{machineCopy.attentionUse}</button
							>
						{/if}
						<button
							type="button"
							class="st-btn st-btn-secondary"
							disabled={locked}
							onclick={() => flowCal.resolveAttention(true)}
							>{machineCopy?.attentionKeep}</button
						>
					</div>
				</div>
			{:else if copy?.stateBlock}
				<div class="fc-block-text">{copy.stateBlock}</div>
			{/if}

			<div class="t-eyebrow">History</div>
			{#if history.length === 0}
				<p class="fc-muted">No changes yet.</p>
			{:else}
				<ul class="fc-history">
					{#each history as entry, i (i)}
						<li>
							<span>{t(entry)}</span>
							{#if i === 0}
								<button
									type="button"
									class="st-btn st-btn-secondary"
									disabled={locked}
									onclick={() => id && flowCal.undo(id)}>Undo</button
								>
							{/if}
						</li>
					{/each}
				</ul>
			{/if}

			<div class="fc-actions">
				{#if profile?.mode === FlowCalMode.Auto}
					<button
						type="button"
						class="st-btn st-btn-secondary"
						disabled={locked}
						onclick={() => id && flowCal.relearn(id)}>Relearn</button
					>
				{/if}
				{#if copy?.useFixed && profile?.fixed != null}
					<button
						type="button"
						class="st-btn st-btn-secondary"
						disabled={locked}
						onclick={() => id && profile?.fixed != null && flowCal.setFixed(id, profile.fixed / 1000)}
						>{copy.useFixed}</button
					>
				{/if}
			</div>
			<p class="fc-foot">{machineCopy?.footnote}</p>
		</div>
	</div>
{/if}

<style>
	.fc-scrim {
		position: fixed;
		inset: 0;
		background: rgba(0, 0, 0, 0.55);
		display: flex;
		align-items: flex-end;
		justify-content: center;
		z-index: 1000;
	}
	@media (min-width: 720px) {
		.fc-scrim {
			align-items: center;
			padding: 24px;
		}
	}
	.fc-sheet {
		background: var(--bg-surface);
		color: var(--fg-1);
		border: 1px solid rgba(var(--tint-rgb), 0.12);
		border-radius: 12px 12px 0 0;
		max-width: 480px;
		width: 100%;
		max-height: 90vh;
		overflow-y: auto;
		padding: 20px 20px 24px;
		display: flex;
		flex-direction: column;
		gap: 12px;
		outline: none;
	}
	@media (min-width: 720px) {
		.fc-sheet {
			border-radius: 12px;
		}
	}
	.fc-head {
		position: relative;
	}
	.fc-head h2 {
		margin: 4px 32px 0 0;
		font-size: 18px;
		font-weight: 600;
	}
	.fc-close {
		position: absolute;
		top: 0;
		right: 0;
		background: none;
		border: none;
		color: var(--fg-3);
		font-size: 22px;
		cursor: pointer;
	}
	.fc-value {
		font-family: var(--font-mono);
		font-size: 32px;
	}
	.fc-amber,
	.fc-tone-amber,
	.fc-flag {
		color: var(--warning);
	}
	.fc-tone-copper .fc-dot {
		color: rgb(var(--copper-rgb));
	}
	.fc-tone-green .fc-dot {
		color: var(--success, #4caf50);
	}
	.fc-status,
	.fc-flag,
	.fc-note,
	.fc-muted,
	.fc-foot,
	.fc-block-text {
		font-size: 13px;
	}
	.fc-note,
	.fc-muted,
	.fc-foot {
		color: var(--fg-3);
		margin: 0;
	}
	.fc-segment {
		display: grid;
		grid-template-columns: 1fr 1fr;
		border: 1px solid rgba(var(--tint-rgb), 0.18);
		border-radius: 8px;
		overflow: hidden;
	}
	.fc-segment button {
		background: none;
		border: none;
		color: var(--fg-2);
		padding: 8px;
		cursor: pointer;
	}
	.fc-segment button.fc-on {
		background: rgba(var(--copper-rgb), 0.18);
		color: var(--fg-1);
	}
	.fc-block {
		display: flex;
		gap: 12px;
		align-items: center;
	}
	.fc-fixed {
		display: flex;
		gap: 8px;
		align-items: center;
		font-family: var(--font-mono);
	}
	.fc-fixed input {
		width: 6em;
		font-family: var(--font-mono);
	}
	.fc-card {
		border-radius: 8px;
		padding: 12px;
		display: flex;
		flex-direction: column;
		gap: 8px;
		font-size: 13px;
	}
	.fc-card p {
		margin: 0;
	}
	.fc-card-amber {
		background: rgba(var(--warning-rgb), 0.12);
		border: 1px solid rgba(var(--warning-rgb), 0.35);
	}
	.fc-actions {
		display: flex;
		gap: 8px;
		flex-wrap: wrap;
	}
	.fc-history {
		list-style: none;
		margin: 0;
		padding: 0;
		display: flex;
		flex-direction: column;
		gap: 6px;
		font-family: var(--font-mono);
		font-size: 12px;
	}
	.fc-history li {
		display: flex;
		justify-content: space-between;
		align-items: center;
		gap: 8px;
	}
</style>
