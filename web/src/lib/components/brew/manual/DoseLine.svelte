<script lang="ts">
	/**
	 * `DoseLine` — under a recipe's dose for this cup: what followed it, the
	 * way to keep or scale that, and the way back. On a hand brew's card
	 * (`BrewDose`, #1215) and in Quick Controls for a recipe's one shot (X91).
	 * The words are the core's.
	 */
	import type { Control, PressGuard } from '#lib/brew/press-guard.js';

	let {
		line,
		rest,
		keep,
		backLabel,
		notes = [],
		guard,
		name,
		onBack,
		onKeep
	}: {
		/** What follows the dose, or stays. */
		line?: string;
		/** Said in the line's place while there is none. */
		rest?: string;
		/** Keep or scale it. */
		keep?: { label: string; value: boolean };
		backLabel?: string;
		/** The hot water behind a shot, and when it is limited. */
		notes?: readonly string[];
		/** The press guard: the buttons come and go, and others move into their place. */
		guard: PressGuard;
		/** Whose dose it is, for the guard. */
		name: string;
		onBack: () => void;
		/** Keep what follows the dose as the recipe has it, or scale it. */
		onKeep: (keep: boolean) => void;
	} = $props();

	const control = (label: string): Control => ({ id: `${name}|${label}`, starts: false, hand: true });
</script>

{#snippet action(label: string, act: () => void)}
	<button
		type="button"
		class="bd-act"
		onpointerdown={(e) => guard.down(control(label), e)}
		onkeydown={(e) => guard.key(e, control(label))}
		onblur={guard.blur}
		onclick={(e) => {
			if (guard.take(e, control(label))) act();
		}}>{label}</button
	>
{/snippet}

{#if line || rest}
	<div class="bd-line">
		<span class="bd-says" role="status">{line ?? rest}</span>
		{#if line && keep}
			{@const { label, value } = keep}
			{@render action(label, () => onKeep(value))}
		{/if}
		{#if line && backLabel}{@render action(backLabel, onBack)}{/if}
	</div>
{/if}
{#each notes as note (note)}<p class="bd-note">{note}</p>{/each}

<style>
	.bd-line {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 4px 14px;
		font-size: 13px;
		line-height: 1.45;
		color: var(--fg-3);
	}
	.bd-note {
		margin: 4px 0 0;
		font-size: 13px;
		line-height: 1.45;
		color: var(--fg-3);
	}
	.bd-act {
		padding: 4px 0;
		border: 0;
		background: none;
		font: inherit;
		font-weight: 600;
		color: var(--fg-accent);
		cursor: pointer;
	}
</style>
