<script lang="ts">
	/**
	 * Settings › Display › Screensaver › Headlines (#1368, D5): the switch,
	 * Wikipedia's own, the person's feeds and how many show. Android's
	 * `SaverHeadlineRows`. A feed's link can hold a secret, so once added only
	 * its name and host are on the page.
	 */
	import { onDestroy } from 'svelte';
	import { saverFeedsMax, saverWikipediaKey } from '#lib/wasm/de1_wasm.js';
	import { getSaverFeeds, type SaverFeedCheck, type SaverFeedsStore } from '#lib/saver/feeds.svelte.js';
	import { getSaverPrefs, type SaverPrefsStore } from '#lib/saver/prefs.svelte.js';
	import StRow from './StRow.svelte';
	import StButton from './StButton.svelte';
	import StSegment from './StSegment.svelte';
	import StToggle from './StToggle.svelte';

	let {
		prefs = getSaverPrefs(),
		feeds = getSaverFeeds()
	}: { prefs?: SaverPrefsStore; feeds?: SaverFeedsStore } = $props();

	const p = $derived(prefs.current);
	const id = $props.id();
	let adding = $state(false);
	let link = $state('');
	let checking = $state.raw<AbortController | null>(null);
	let result = $state.raw<SaverFeedCheck | null>(null);

	const joined = (...parts: (string | null)[]): string => parts.filter((part) => part !== null).join(' · ');
	const items = (n: number): string => (n === 1 ? '1 item' : `${n} items`);

	/** Stop a check, and forget what the last one found. */
	function reset(): void {
		checking?.abort();
		checking = null;
		result = null;
	}

	async function check(e: SubmitEvent): Promise<void> {
		e.preventDefault();
		if (checking || link.trim() === '') return;
		result = null;
		const stop = new AbortController();
		checking = stop;
		const found = await feeds.check(link, stop.signal);
		// What was found belongs to the link as it was.
		if (stop.signal.aborted) return;
		checking = null;
		result = found;
	}

	function close(): void {
		reset();
		adding = false;
		link = '';
	}

	onDestroy(() => checking?.abort());
</script>

<StRow
	title="Headlines"
	sub="Off by default. They sit under the other rows with their source, and change every 20 s. They aren’t links."
>
	{#snippet control()}
		<StToggle
			on={p.headlinesOn}
			onChange={(on) => {
				if (!on) close();
				prefs.update({ headlinesOn: on });
			}}
			label="Headlines"
		/>
	{/snippet}
</StRow>
{#if p.headlinesOn}
	<StRow title="Wikipedia · In the news" sub={joined('Built in · Wikimedia’s free feed · CC BY-SA', feeds.row(saverWikipediaKey()))}>
		{#snippet control()}
			<StToggle on={p.wikipediaOn} onChange={(on) => prefs.update({ wikipediaOn: on })} label="Wikipedia" />
		{/snippet}
	</StRow>
	{#each p.feeds as feed (feed.key)}
		<StRow title={feed.name} sub={joined(feed.host === feed.name ? null : feed.host, feeds.row(feed.key))}>
			{#snippet control()}
				<button type="button" class="st-btn st-btn-secondary" aria-label="Remove {feed.name}" onclick={() => feeds.remove(feed.key)}>
					Remove
				</button>
			{/snippet}
		</StRow>
	{/each}
	<StRow
		title="Your feeds"
		sub="Feeds you add are read directly by this device, on your terms with the publisher. Up to {saverFeedsMax()}; titles only, no images."
	>
		{#snippet control()}
			{#if adding}
				<StButton label="Cancel" onClick={close} />
			{:else}
				<StButton label="Add a feed" disabled={!feeds.hasRoom} onClick={() => (adding = true)} />
			{/if}
		{/snippet}
	</StRow>
	{#if adding}
		<section class="feed-add" aria-label="Add a feed">
			<form onsubmit={check}>
				<label for="{id}-link">Paste an RSS, Atom or JSON Feed link</label>
				<div class="feed-line">
					<input
						id="{id}-link"
						type="text"
						inputmode="url"
						autocomplete="off"
						autocapitalize="off"
						spellcheck="false"
						enterkeyhint="go"
						bind:value={link}
						oninput={reset}
					/>
					{#if result?.kind !== 'found'}
						<button type="submit" class="st-btn st-btn-secondary" disabled={checking !== null || link.trim() === ''}>
							{checking ? 'Checking the feed…' : result ? 'Check again' : 'Check'}
						</button>
					{/if}
				</div>
			</form>
			<div role="status">
				{#if result?.kind === 'refused'}
					{result.why}
				{:else if result?.kind === 'found'}
					<div>{result.feed.name} · {items(result.reading.items.length)}</div>
					{#if result.reading.items.length > 0}
						<div class="feed-title">“{result.reading.items[0].title}”</div>
					{/if}
				{/if}
			</div>
			{#if result?.kind === 'found'}
				{@const found = result}
				<div>
					<StButton
						label="Add"
						variant="primary"
						onClick={() => {
							feeds.add(found);
							close();
						}}
					/>
				</div>
			{/if}
			<p class="feed-small">
				Shown with its name as the source. Many sites don’t let a browser read their feed. Those may work in the Android app.
			</p>
		</section>
	{/if}
	<StRow title="How many at a time" sub="Fewer show when the screen is too short.">
		{#snippet control()}
			<StSegment
				equalWidth
				value={String(p.headlinesAtOnce)}
				options={[
					{ value: '1', label: '1' },
					{ value: '2', label: '2' },
					{ value: '3', label: '3' }
				]}
				onChange={(n) => prefs.update({ headlinesAtOnce: Number(n) })}
			/>
		{/snippet}
	</StRow>
{/if}

<style>
	.feed-add,
	.feed-add form {
		display: flex;
		flex-direction: column;
	}
	.feed-add {
		gap: 12px;
		padding: 12px 18px 16px;
		border-bottom: 1px solid var(--hairline);
		font-size: 13px;
		color: var(--fg-1);
	}
	.feed-add form {
		gap: 6px;
	}
	.feed-line {
		display: flex;
		align-items: center;
		gap: 8px;
	}
	.feed-line input {
		flex: 1;
		min-width: 0;
		min-height: 40px;
		font: inherit;
		font-size: 16px; /* iOS zooms into anything smaller */
		background: var(--bg-sunken);
		color: var(--fg-1);
		border: 1px solid var(--hairline-strong);
		border-radius: 8px;
		padding: 4px 12px;
	}
	.feed-title {
		overflow-wrap: anywhere;
		color: var(--fg-2);
	}
	.feed-small {
		margin: 0;
		font-size: 11px;
		line-height: 1.5;
		color: var(--fg-2);
	}
</style>
