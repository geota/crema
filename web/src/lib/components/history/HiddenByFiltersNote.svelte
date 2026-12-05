<script lang="ts">
	/**
	 * "Hidden by your filters · Clear" (X6, #629): a shot opened from
	 * elsewhere (Brew's last-shot card, a `?shot=` link, a just-saved brew)
	 * shows in the detail while the filters keep it out of the list. Clear
	 * resets every filter so the list shows it. Android shows the same note.
	 */
	import FunnelIcon from 'phosphor-svelte/lib/FunnelIcon';

	let { onclear }: { onclear: () => void } = $props();
</script>

<div class="hi-hidden-note" role="status">
	<FunnelIcon aria-hidden="true" />
	<span>Hidden by your filters</span>
	<button type="button" onclick={onclear}>Clear</button>
</div>

<style>
	.hi-hidden-note {
		display: flex;
		align-items: center;
		gap: 8px;
		padding: 4px 0;
		color: var(--fg-3);
		font-size: 14px;
	}
	.hi-hidden-note button {
		border: none;
		background: transparent;
		color: var(--copper-500);
		font: inherit;
		font-weight: 600;
		cursor: pointer;
		padding: 4px 8px;
	}
</style>
