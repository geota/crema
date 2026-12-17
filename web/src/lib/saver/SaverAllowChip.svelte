<script lang="ts">
	/**
	 * `SaverAllowChip` — "Screensaver folder · Allow" (SS3, #841), on Brew.
	 *
	 * After every Crema tab has closed, Chrome needs a click before Crema can
	 * read the linked folder again (unless Crema is installed or "Allow on
	 * every visit" was chosen). The saver can't ask by itself and shows the
	 * clock meanwhile, so this chip asks the next time someone uses the app.
	 * It shows only while the folder waits for permission.
	 */
	import { getSaverPhotoLibrary, type SaverPhotoLibrary } from './photo-library.svelte.js';

	let { library = getSaverPhotoLibrary() }: { library?: SaverPhotoLibrary } = $props();

	let asking = $state(false);

	function allow(): void {
		if (asking) return;
		asking = true;
		// Asked synchronously, inside the click.
		library
			.allow()
			.catch(() => false)
			.finally(() => (asking = false));
	}
</script>

{#if library.folder.kind === 'needsPermission'}
	<button
		type="button"
		class="saver-allow-chip"
		disabled={asking}
		aria-label={`Allow Crema to read the screensaver folder ${library.folder.name}`}
		onclick={allow}
	>
		<span>Screensaver folder</span>
		<span aria-hidden="true">·</span>
		<strong>Allow</strong>
	</button>
{/if}

<style>
	.saver-allow-chip {
		display: inline-flex;
		align-items: center;
		gap: 8px;
		min-height: 36px;
		padding: 0 14px;
		border: 0;
		border-radius: var(--radius-pill);
		background: rgba(var(--copper-rgb), 0.18);
		color: var(--fg-accent);
		font-family: var(--font-sans);
		font-size: 13px;
		font-weight: 600;
		cursor: pointer;
	}
	.saver-allow-chip:hover {
		background: rgba(var(--copper-rgb), 0.26);
	}
	.saver-allow-chip:focus-visible {
		outline: none;
		box-shadow: var(--shadow-focus);
	}
	.saver-allow-chip:disabled {
		cursor: default;
		opacity: 0.6;
	}
</style>
