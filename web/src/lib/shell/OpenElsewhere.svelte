<script lang="ts">
	/**
	 * `OpenElsewhere`: what a second tab shows while another tab of this
	 * origin has the app (#1334). This tab reads and writes nothing, and never
	 * takes over: the other one may be running a shot.
	 */
	import ArrowClockwiseIcon from 'phosphor-svelte/lib/ArrowClockwiseIcon';
	import BrowsersIcon from 'phosphor-svelte/lib/BrowsersIcon';

	let { onReload = () => location.reload() }: { onReload?: () => void } = $props();
</script>

<main class="oe-shell">
	<section class="oe-card" role="status">
		<BrowsersIcon aria-hidden="true" class="oe-icon" />
		<h1 class="t-h3">Crema is open in another tab</h1>
		<p class="t-body-sm">Use that tab or window, or close it and try again.</p>
		<button type="button" class="oe-btn" onclick={onReload}>
			<ArrowClockwiseIcon aria-hidden="true" />
			<span>Try again</span>
		</button>
	</section>
</main>

<style>
	.oe-shell {
		display: flex;
		align-items: center;
		justify-content: center;
		min-height: 100vh;
		padding: var(--space-6);
	}
	.oe-card {
		max-width: 420px;
		display: flex;
		flex-direction: column;
		align-items: center;
		gap: var(--space-3);
		text-align: center;
		background: var(--bg-surface);
		border: 1px solid var(--hairline);
		border-radius: var(--radius-lg);
		box-shadow: var(--shadow-md);
		padding: var(--space-6);
	}
	.oe-card :global(.oe-icon) {
		font-size: 32px;
		color: var(--fg-3);
	}
	.oe-btn {
		display: inline-flex;
		align-items: center;
		gap: var(--space-2);
		margin-top: var(--space-2);
		padding: var(--space-2) var(--space-4);
		border-radius: var(--radius-sm);
		border: 1px solid var(--hairline);
		background: var(--bg-surface);
		color: var(--fg-accent);
		font-family: var(--font-sans);
		cursor: pointer;
	}
</style>
