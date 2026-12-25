<script lang="ts">
	/**
	 * Settings › Display › Screensaver › Headlines (#1368, D5): the switch,
	 * Wikipedia's own, the person's feeds and how many show. Android's
	 * `SaverHeadlineRows`. A feed's link can hold a secret, so once added only
	 * its name and host are on the page. The headlines read last are here with
	 * links to their pages (#1379), as the saver itself has none.
	 */
	import { onDestroy } from 'svelte';
	import type { SaverRecentHeadline } from '#lib/core/crema-core.js';
	import { saverFeedsMax, saverWikipediaKey } from '#lib/wasm/de1_wasm.js';
	import { getSaverFeeds, type SaverFeedCheck, type SaverFeedsStore } from '#lib/saver/feeds.svelte.js';
	import { getSaverPrefs, type SaverPrefsStore } from '#lib/saver/prefs.svelte.js';
	import ArrowSquareOutIcon from 'phosphor-svelte/lib/ArrowSquareOutIcon';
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
	let showRecent = $state(false);
	const recent = $derived(showRecent && p.headlinesOn ? feeds.recent() : []);
	let link = $state('');
	let checking = $state.raw<AbortController | null>(null);
	let result = $state.raw<SaverFeedCheck | null>(null);

	const joined = (...parts: (string | null)[]): string => parts.filter((part) => part !== null).join(' · ');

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

{#snippet words(headline: SaverRecentHeadline)}
	<span class="recent-words">
		<span class="recent-text">{headline.text}</span>
		<span class="feed-small">{headline.detail}</span>
	</span>
{/snippet}

<StRow
	title="Headlines"
	sub="Off by default. They sit under the other rows with their source, and change every 20 s. They aren’t links."
>
	{#snippet control()}
		<StToggle
			on={p.headlinesOn}
			onChange={(on) => {
				if (!on) {
					close();
					showRecent = false;
				}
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
		sub="Feeds you add are read directly by this device, on your terms with the publisher. Up to {saverFeedsMax()}; no images or articles."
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
					<div>{result.feed.name} · {feeds.count(result.reading)}</div>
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
	<StRow title="Recent headlines" sub="The last 20, with links, to read in your browser.">
		{#snippet control()}
			<button
				type="button"
				class="st-btn st-btn-secondary"
				aria-label="{showRecent ? 'Hide' : 'Show'} recent headlines"
				aria-expanded={showRecent}
				aria-controls={showRecent ? `${id}-recent` : undefined}
				onclick={() => (showRecent = !showRecent)}
			>
				{showRecent ? 'Hide' : 'Show'}
			</button>
		{/snippet}
	</StRow>
	{#if showRecent}
		<section class="feed-add" id="{id}-recent" aria-label="Recent headlines">
			<p class="feed-small">
				{recent.length === 0
					? 'Nothing read yet. Headlines are read while the screensaver is showing.'
					: 'Tap one to open its page in a new tab.'}
			</p>
			{#if recent.length > 0}
				<ul class="recent">
					{#each recent as headline, i (i)}
						<li>
							<!-- From a feed, so untrusted: the core leaves only https, and the page it opens learns nothing of this one. -->
							{#if headline.link}
								<a class="recent-item" href={headline.link} target="_blank" rel="external noopener noreferrer">
									{@render words(headline)}
									<ArrowSquareOutIcon aria-hidden="true" />
								</a>
							{:else}
								<div class="recent-item">{@render words(headline)}</div>
							{/if}
						</li>
					{/each}
				</ul>
			{/if}
		</section>
	{/if}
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
	.recent {
		margin: 0;
		padding: 0;
		list-style: none;
	}
	.recent li {
		border-top: 1px solid var(--hairline);
	}
	.recent-item {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 12px;
		min-height: 56px;
		padding: 10px 0;
		color: inherit;
		text-decoration: none;
	}
	a.recent-item:hover .recent-text {
		text-decoration: underline;
	}
	.recent-item > :global(svg) {
		flex: none;
		font-size: 18px;
		color: var(--fg-2);
	}
	.recent-words {
		display: flex;
		flex-direction: column;
		gap: 2px;
		min-width: 0;
		overflow-wrap: anywhere;
	}
	.recent-text {
		font-family: var(--font-serif);
		font-size: 16px;
		line-height: 1.35;
	}
	.feed-small {
		margin: 0;
		font-size: 11px;
		line-height: 1.5;
		color: var(--fg-2);
	}
</style>
