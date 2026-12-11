<script lang="ts">
	/**
	 * `ConfirmPanel` — the one confirm dialog anatomy on web (X44). The
	 * {@link ConfirmDialog} host draws every promise-based confirm with it, and
	 * the bespoke confirms (mains, calibration, flow default, maintenance,
	 * firmware) use it too, so no call site styles its own.
	 *
	 * Anatomy: no icon; a question title in the serif face, start-aligned; the
	 * body (the `message`, then `children` for choices or shell-only lines); a
	 * typed word once, in the field's placeholder; then dismiss and the action.
	 * The action is red only when `danger` (the core's gate) says so.
	 *
	 * Behaviour stays web-native: Escape or the scrim dismisses, Tab is trapped
	 * in the panel, focus starts on the panel (or the field, or a choice's safe
	 * answer), never on a destructive action, and goes back to the opener on
	 * close.
	 */
	import type { Snippet } from 'svelte';
	import type { ConfirmGate } from '#lib/core/crema-core.js';
	import { typedMatches, typedWord } from './confirm-dialog.svelte';

	let {
		title,
		message,
		confirmLabel,
		cancelLabel = 'Cancel',
		danger = false,
		gate = null,
		typedValue = $bindable(''),
		typedHint,
		inputmode,
		confirmDisabled = false,
		cancelDisabled = false,
		tapsArmed = true,
		focus = 'panel',
		onConfirm,
		onCancel,
		onDismissButton,
		children
	}: {
		title: string;
		message?: string;
		confirmLabel: string;
		cancelLabel?: string;
		/** Draw the action red: only from the core's gate. */
		danger?: boolean;
		/** The core's gate: a typed level adds the field. */
		gate?: ConfirmGate | null;
		/** What is typed in the field. */
		typedValue?: string;
		/** The field's words, when not "Type WORD to confirm". */
		typedHint?: string;
		inputmode?: 'text' | 'numeric';
		/** True keeps the action disabled, whatever the field says. */
		confirmDisabled?: boolean;
		/** True disables dismissing (a write in flight). */
		cancelDisabled?: boolean;
		/** False ignores every answer for now (a finger still down as it opens). */
		tapsArmed?: boolean;
		/** What takes focus on open; a typed field always does. */
		focus?: 'panel' | 'primary';
		onConfirm: () => void;
		/** Escape, the scrim, and the dismiss button unless {@link onDismissButton} is given. */
		onCancel: () => void;
		/** The dismiss button, when it answers apart from Escape (a choice's second answer). */
		onDismissButton?: () => void;
		children?: Snippet;
	} = $props();

	const uid = $props.id();
	let panelEl = $state<HTMLDivElement | null>(null);
	let inputEl = $state<HTMLInputElement | null>(null);
	let primaryEl = $state<HTMLButtonElement | null>(null);

	const word = $derived(gate ? typedWord(gate) : null);
	const typedOk = $derived(gate == null || typedMatches(gate, typedValue));
	const hint = $derived(
		typedHint ?? (word == null ? '' : `Type ${word} to confirm${gate?.ignoreCase ? ' (any case)' : ''}`)
	);
	/** The right letters in the wrong case, for an exact word. */
	const caseOnly = $derived(
		word != null &&
			gate?.ignoreCase === false &&
			/[a-z]/i.test(word) &&
			!typedOk &&
			typedValue.trim().toLowerCase() === word.toLowerCase()
	);
	const armed = $derived(typedOk && !confirmDisabled);

	// Focus into the panel on open; hand it back to the opener on close.
	$effect(() => {
		const opener = document.activeElement instanceof HTMLElement ? document.activeElement : null;
		queueMicrotask(() => (word != null ? inputEl : focus === 'primary' ? (primaryEl ?? panelEl) : panelEl)?.focus());
		return () => {
			if (opener?.isConnected) opener.focus();
		};
	});

	function confirm(): void {
		if (armed && tapsArmed) onConfirm();
	}
	function cancel(): void {
		if (tapsArmed && !cancelDisabled) onCancel();
	}
	function dismissButton(): void {
		if (tapsArmed && !cancelDisabled) (onDismissButton ?? onCancel)();
	}

	function onDocKeydown(e: KeyboardEvent): void {
		if (e.key === 'Escape') {
			e.stopPropagation();
			cancel();
		}
	}

	/** Escape + the Tab trap for keys pressed inside the panel. */
	function onPanelKeydown(e: KeyboardEvent): void {
		e.stopPropagation();
		if (e.key === 'Escape') {
			e.preventDefault();
			cancel();
			return;
		}
		if (e.key !== 'Tab' || !panelEl) return;
		const focusables = [
			...panelEl.querySelectorAll<HTMLElement>('button:not([disabled]), input:not([disabled]), select:not([disabled])')
		];
		if (focusables.length === 0) {
			e.preventDefault();
			return;
		}
		const first = focusables[0];
		const last = focusables[focusables.length - 1];
		const at = document.activeElement;
		if (e.shiftKey && (at === first || at === panelEl)) {
			e.preventDefault();
			last.focus();
		} else if (!e.shiftKey && (at === last || !panelEl.contains(at))) {
			e.preventDefault();
			first.focus();
		}
	}
</script>

<svelte:document onkeydown={onDocKeydown} />

<div
	class="cd-scrim"
	role="presentation"
	onclick={cancel}
	onkeydown={(e) => {
		if (e.key === 'Enter' || e.key === ' ') cancel();
	}}
>
	<div
		class="cd-panel"
		role="dialog"
		aria-modal="true"
		aria-labelledby="{uid}-title"
		aria-describedby={message ? `${uid}-message` : undefined}
		tabindex="-1"
		bind:this={panelEl}
		onclick={(e) => e.stopPropagation()}
		onkeydown={onPanelKeydown}
	>
		<h2 class="cd-title" id="{uid}-title">{title}</h2>
		{#if message}
			<p class="cd-message" id="{uid}-message">{message}</p>
		{/if}
		{@render children?.()}

		{#if word != null}
			<input
				bind:this={inputEl}
				bind:value={typedValue}
				class="cd-input"
				type="text"
				{inputmode}
				autocomplete="off"
				autocapitalize={gate?.ignoreCase ? 'off' : 'characters'}
				spellcheck="false"
				placeholder={hint}
				aria-label={hint}
				aria-describedby={caseOnly ? `${uid}-case` : undefined}
				onkeydown={(e) => {
					if (e.key === 'Enter') {
						e.preventDefault();
						confirm();
					}
				}}
			/>
			{#if caseOnly}
				<p class="cd-helper" id="{uid}-case">
					{word === word.toUpperCase() ? `Use capitals: ${word}` : `Match the case: ${word}`}
				</p>
			{/if}
		{/if}

		<div class="cd-actions">
			<button type="button" class="st-btn st-btn-secondary" disabled={cancelDisabled} onclick={dismissButton}>
				{cancelLabel}
			</button>
			<button
				bind:this={primaryEl}
				type="button"
				class={['st-btn', danger ? 'st-btn-danger' : 'st-btn-primary']}
				disabled={!armed}
				onclick={confirm}
			>
				{confirmLabel}
			</button>
		</div>
	</div>
</div>

<style>
	.cd-scrim {
		position: fixed;
		inset: 0;
		background: rgba(0, 0, 0, 0.6);
		backdrop-filter: blur(4px);
		display: flex;
		align-items: center;
		justify-content: center;
		z-index: 1050;
		padding: 16px;
	}
	.cd-panel {
		background: var(--bg-surface);
		color: var(--fg-1);
		border: 1px solid rgba(var(--tint-rgb), 0.12);
		border-radius: 12px;
		box-shadow:
			0 24px 48px rgba(0, 0, 0, 0.4),
			0 4px 12px rgba(0, 0, 0, 0.25);
		max-width: 440px;
		max-height: calc(100dvh - 32px);
		overflow-y: auto;
		width: 100%;
		padding: 24px;
		display: flex;
		flex-direction: column;
		gap: 14px;
		outline: none;
		text-align: start;
	}
	.cd-title {
		margin: 0;
		font-family: var(--font-serif);
		font-size: 22px;
		font-weight: 500;
		line-height: 1.25;
	}
	.cd-message {
		margin: 0;
		font-size: 14px;
		line-height: 1.5;
		color: var(--fg-2);
		white-space: pre-line;
	}
	.cd-panel :global(.cd-note) {
		margin: 0;
		font-size: 13px;
		line-height: 1.45;
		color: var(--fg-3);
	}
	.cd-input {
		border: 1px solid rgba(var(--tint-rgb), 0.25);
		border-radius: 8px;
		padding: 9px 12px;
		background: rgba(var(--tint-rgb), 0.04);
		color: var(--fg-1);
		font-size: 15px;
		outline: none;
	}
	.cd-input:focus-visible {
		border-color: rgba(var(--tint-rgb), 0.6);
		background: rgba(var(--tint-rgb), 0.06);
	}
	.cd-helper {
		margin: -8px 0 0;
		font-size: 12px;
		color: var(--fg-3);
	}
	.cd-actions {
		display: flex;
		flex-wrap: wrap;
		gap: 8px;
		justify-content: flex-end;
		margin-top: 2px;
	}
</style>
