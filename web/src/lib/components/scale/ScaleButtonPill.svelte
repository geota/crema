<script lang="ts">
	/**
	 * `ScaleButtonPill` — what a press of the scale's own button did
	 * (`scale-buttons.md` § Feedback, the ButtonToasts board): a pill that
	 * drops from the top over whatever screen is open, with the button's glyph,
	 * the core's sentence, which press it was and at most one action ("Set
	 * up", "Wake"). One at a time, the newest replaces the last; the store
	 * (`#lib/scale/button-feedback`) owns the timing. Mounted once in the root
	 * layout. The live region stays mounted so screen readers hear each pill.
	 */
	import { fly } from 'svelte/transition';
	import { getScaleButtonFeedback } from '#lib/scale/button-feedback.svelte.js';
	import { prefersReducedMotion } from '#lib/a11y/motion.js';

	const feedback = getScaleButtonFeedback();
	const pill = $derived(feedback.pill);

	function runAction(): void {
		const run = pill?.action?.run;
		feedback.dismiss();
		run?.();
	}
</script>

<div class="sbp-region" role="status" aria-live="polite">
	{#if pill}
		{#key pill.id}
			<div
				class={['sbp-pill', `is-${pill.tone}`]}
				data-testid="scale-button-pill"
				transition:fly={{ y: -24, duration: prefersReducedMotion() ? 0 : 180 }}
			>
				<span class="sbp-icon" aria-hidden="true">
					<span class={['sbp-glyph', `is-${pill.shape}`]}></span>
				</span>
				<span class="sbp-text">
					<span class="sbp-title">{pill.title}</span>
					<span class="sbp-sub">{pill.sub}</span>
				</span>
				{#if pill.action}
					<button type="button" class="sbp-act" onclick={runAction}>{pill.action.label}</button>
				{/if}
			</div>
		{/key}
	{/if}
</div>

<style>
	.sbp-region {
		position: fixed;
		top: calc(env(safe-area-inset-top, 0px) + 18px);
		left: var(--sidebar-w, 0px);
		right: 0;
		z-index: 1100;
		display: flex;
		justify-content: center;
		pointer-events: none;
		padding: 0 16px;
	}
	.sbp-pill {
		pointer-events: auto;
		display: flex;
		align-items: center;
		gap: 12px;
		max-width: 100%;
		padding: 8px 10px 8px 8px;
		border-radius: var(--radius-pill, 999px);
		background: var(--bg-surface-2);
		border: 1px solid rgba(var(--tint-rgb), 0.16);
		box-shadow: var(--shadow-lg, 0 16px 32px rgba(0, 0, 0, 0.45));
		color: var(--fg-1);
		font-family: var(--font-sans);
	}
	.sbp-pill.is-refused {
		border-color: rgba(var(--warning-rgb), 0.5);
	}
	.sbp-icon {
		flex: none;
		display: flex;
		align-items: center;
		justify-content: center;
		width: 36px;
		height: 36px;
		border-radius: 50%;
		background: rgba(var(--tint-rgb), 0.08);
		color: var(--fg-accent);
	}
	.is-done .sbp-icon {
		background: color-mix(in srgb, var(--copper-500) 20%, transparent);
	}
	.is-refused .sbp-icon {
		background: rgba(var(--warning-rgb), 0.16);
		color: var(--warning);
	}
	.is-unmapped .sbp-icon {
		color: var(--fg-3);
	}
	.sbp-glyph {
		width: 12px;
		height: 12px;
		border: 2px solid currentColor;
		box-sizing: border-box;
	}
	.sbp-glyph.is-circle {
		border-radius: 50%;
	}
	.sbp-glyph.is-square {
		border-radius: 2px;
	}
	.sbp-text {
		display: flex;
		flex-direction: column;
		gap: 1px;
		min-width: 0;
		padding-right: 8px;
	}
	.sbp-title {
		font-size: 14px;
		font-weight: 600;
		overflow-wrap: anywhere;
	}
	.sbp-sub {
		font-family: var(--font-mono);
		font-size: 11px;
		color: var(--fg-3);
	}
	.sbp-act {
		flex: none;
		min-height: 36px;
		padding: 0 14px;
		border: 0;
		border-radius: var(--radius-pill, 999px);
		background: color-mix(in srgb, var(--copper-500) 18%, transparent);
		color: var(--fg-accent);
		font: inherit;
		font-size: 13px;
		font-weight: 600;
		cursor: pointer;
	}
	.sbp-act:focus-visible {
		outline: none;
		box-shadow: var(--shadow-focus);
	}
	@media (max-width: 600px) {
		.sbp-region {
			left: 0;
		}
	}
</style>
