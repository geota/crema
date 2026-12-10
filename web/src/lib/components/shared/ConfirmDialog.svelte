<script lang="ts">
	/**
	 * `ConfirmDialog` — the single host for {@link confirmDialog} /
	 * {@link confirmAction} / {@link promptDialog} / {@link choiceDialog} (FD4).
	 * Mounted once in the root layout; draws the active request with the shared
	 * {@link ConfirmPanel} (X44). A confirm's choices sit inside the one dialog,
	 * above the typed field, and its body and action label may follow them. A
	 * prompt shows a text input (focused, Enter confirms).
	 */
	import type { ConfirmGate } from '#lib/core/crema-core.js';
	import ConfirmPanel from './ConfirmPanel.svelte';
	import {
		choiceText,
		getActiveDialog,
		initialValues,
		resolveActive,
		type ChoiceValues
	} from './confirm-dialog.svelte';

	const dialog = $derived(getActiveDialog());

	let typed = $state('');
	/** The choices as changed in the open dialog; any other dialog starts from its own values. */
	let edited = $state.raw<{ of: object | null; values: ChoiceValues }>({ of: null, values: {} });
	let promptEl = $state<HTMLInputElement | null>(null);
	/** False while a dialog's `armMs` hasn't passed since it opened: answers are ignored. */
	let tapsArmed = $state(true);

	// Seed the field and the choices each time a dialog opens, and arm it.
	$effect(() => {
		const d = dialog;
		if (!d) return;
		typed = d.kind === 'prompt' ? (d.options.initialValue ?? '') : '';
		if (d.kind === 'prompt') queueMicrotask(() => promptEl?.focus());
		const armMs = d.options.armMs ?? 0;
		tapsArmed = armMs <= 0;
		const arming = armMs > 0 ? setTimeout(() => (tapsArmed = true), armMs) : undefined;
		return () => clearTimeout(arming);
	});

	/** The typed gate the panel shows: a confirm's, as the core gave it. */
	const gate = $derived<ConfirmGate | null>(dialog?.kind === 'confirm' ? (dialog.options.gate ?? null) : null);
	const current = $derived<ChoiceValues>(
		dialog != null && edited.of === dialog ? edited.values : initialValues(dialog?.options.choices)
	);

	function choose(id: string, value: string): void {
		edited = { of: dialog, values: { ...current, [id]: value } };
	}

	function confirm(): void {
		const d = dialog;
		if (!d) return;
		resolveActive(d.kind === 'prompt' ? typed : d.kind === 'choice' ? 'primary' : { ...current });
	}
	/** The dismiss button: Cancel, or a choice's secondary answer. */
	function secondary(): void {
		if (dialog?.kind === 'choice') resolveActive('secondary');
		else dismiss();
	}
	/** Escape / the scrim: `false` for a confirm, `null` otherwise. */
	function dismiss(): void {
		resolveActive(dialog?.kind === 'confirm' ? false : null);
	}
</script>

{#if dialog}
	{@const o = dialog.options}
	{#key dialog}
		<ConfirmPanel
			title={o.title}
			message={choiceText(o.message, current)}
			confirmLabel={o.confirmLabel == null
				? dialog.kind === 'prompt'
					? 'OK'
					: 'Confirm'
				: choiceText(o.confirmLabel, current)}
			cancelLabel={o.cancelLabel ?? 'Cancel'}
			danger={o.danger ?? false}
			{gate}
			bind:typedValue={typed}
			confirmDisabled={o.armed != null && !o.armed(current)}
			{tapsArmed}
			focus={dialog.kind === 'choice' ? 'primary' : 'panel'}
			onConfirm={confirm}
			onCancel={dismiss}
			onDismissButton={secondary}
		>
			{#each o.choices ?? [] as c (c.id)}
				{#if c.kind === 'check'}
					<label class="cd-check">
						<input
							type="checkbox"
							checked={current[c.id] === 'true'}
							disabled={c.options[0]?.disabled}
							onchange={(e) => choose(c.id, String(e.currentTarget.checked))}
						/>
						<span>{c.options[0]?.label}</span>
					</label>
				{:else}
					<div class="cd-choice" role="radiogroup" aria-label={c.label}>
						{#if c.label}<div class="cd-choice-label">{c.label}</div>{/if}
						<div class={c.kind === 'chips' ? 'cd-chips' : 'cd-radios'}>
							{#each c.options as opt (opt.value)}
								<label class={[c.kind === 'chips' ? 'cd-chip' : 'cd-radio', current[c.id] === opt.value && 'on']}>
									<input
										type="radio"
										name="cd-{c.id}"
										value={opt.value}
										checked={current[c.id] === opt.value}
										disabled={opt.disabled}
										onchange={() => choose(c.id, opt.value)}
									/>
									<span>{opt.label}</span>
								</label>
							{/each}
						</div>
					</div>
				{/if}
			{/each}
			{#if dialog.kind === 'prompt'}
				<input
					bind:this={promptEl}
					bind:value={typed}
					class="cd-prompt"
					type="text"
					autocomplete="off"
					placeholder={o.placeholder ?? ''}
					aria-label={choiceText(o.message, current)}
					onkeydown={(e) => {
						if (e.key === 'Enter') {
							e.preventDefault();
							confirm();
						}
					}}
				/>
			{/if}
		</ConfirmPanel>
	{/key}
{/if}

<style>
	.cd-check {
		display: flex;
		align-items: center;
		gap: 10px;
		font-size: 14px;
		color: var(--fg-1);
		cursor: pointer;
	}
	.cd-check input,
	.cd-radio input {
		accent-color: var(--copper-500, rgb(var(--copper-rgb)));
		width: 16px;
		height: 16px;
		margin: 0;
	}
	.cd-choice {
		display: flex;
		flex-direction: column;
		gap: 8px;
	}
	.cd-choice-label {
		font-size: 12px;
		font-weight: 600;
		color: var(--fg-3);
	}
	.cd-radios {
		display: flex;
		flex-direction: column;
		gap: 8px;
	}
	.cd-radio {
		display: flex;
		align-items: center;
		gap: 10px;
		font-size: 14px;
		cursor: pointer;
	}
	.cd-chips {
		display: flex;
		flex-wrap: wrap;
		gap: 8px;
	}
	.cd-chip {
		position: relative;
		display: inline-flex;
		align-items: center;
		padding: 6px 12px;
		border: 1px solid rgba(var(--tint-rgb), 0.25);
		border-radius: 999px;
		font-size: 13px;
		cursor: pointer;
		white-space: nowrap;
	}
	.cd-chip.on {
		background: rgba(var(--copper-rgb), 0.14);
		border-color: rgba(var(--copper-rgb), 0.6);
		color: var(--fg-accent);
	}
	.cd-chip input {
		position: absolute;
		opacity: 0;
		inset: 0;
		margin: 0;
		cursor: pointer;
	}
	.cd-chip:has(input:focus-visible) {
		outline: 2px solid rgba(var(--copper-rgb), 0.7);
		outline-offset: 2px;
	}
	.cd-chip:has(input:disabled),
	.cd-radio:has(input:disabled) {
		opacity: 0.5;
		cursor: default;
	}
	.cd-prompt {
		border: 1px solid rgba(var(--tint-rgb), 0.25);
		border-radius: 8px;
		padding: 9px 12px;
		background: rgba(var(--tint-rgb), 0.04);
		color: var(--fg-1);
		font-size: 15px;
		outline: none;
	}
	.cd-prompt:focus-visible {
		border-color: rgba(var(--tint-rgb), 0.6);
	}
</style>
