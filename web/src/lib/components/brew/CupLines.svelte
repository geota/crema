<script lang="ts">
	/**
	 * `CupLines` — Brew's ready-card lines for the next cup (#662): "Back to
	 * 36 g · 93 °C for next cup · Save" after a kept shot, and the unsaved
	 * grind ("Grind 13.5 isn't saved to Guji (saved 14) · Save"). The words
	 * and the button come from the core (`cup_view`).
	 */
	import type { CupLine } from '#lib/core/crema-core.js';

	let {
		lines,
		onAction
	}: {
		/** The core's lines. */
		lines: CupLine[];
		/** A line's button. */
		onAction: (line: CupLine) => void;
	} = $props();
</script>

{#if lines.length > 0}
	<div class="cup-lines">
		{#each lines as line (line.kind)}
			<div class="cup-line">
				<span class="cup-line-text">{line.text}</span>
				<button type="button" class="cup-line-btn" onclick={() => onAction(line)}
					>{line.action === 'undo' ? 'Undo' : 'Save'}</button
				>
			</div>
		{/each}
	</div>
{/if}

<style>
	.cup-lines {
		display: flex;
		flex-direction: column;
		gap: 4px;
		margin: 6px 0;
	}
	.cup-line {
		display: flex;
		align-items: center;
		gap: 8px;
		font-size: 13px;
		color: var(--fg-muted);
	}
	.cup-line-text {
		flex: 1 1 auto;
	}
	.cup-line-btn {
		border: 0;
		background: transparent;
		color: var(--copper-400);
		font-size: 13px;
		cursor: pointer;
		padding: 2px 4px;
	}
</style>
