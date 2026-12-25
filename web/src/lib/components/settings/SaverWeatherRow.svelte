<script lang="ts">
	/**
	 * Settings › Display › Screensaver › Weather (#1368, D4): the switch, and
	 * the search that sets its place. Android's `SaverWeatherRow`. Nothing is
	 * asked of Open-Meteo before the user searches.
	 */
	import type { SaverPlace } from '#lib/core/crema-core.js';
	import { getSaverPrefs, type SaverPrefsStore } from '#lib/saver/prefs.svelte.js';
	import { getSaverWeather, type SaverWeatherStore } from '#lib/saver/weather.svelte.js';
	import StRow from './StRow.svelte';
	import StButton from './StButton.svelte';
	import StToggle from './StToggle.svelte';

	let {
		prefs = getSaverPrefs(),
		weather = getSaverWeather()
	}: { prefs?: SaverPrefsStore; weather?: SaverWeatherStore } = $props();

	const place = $derived(prefs.current.weatherPlace);
	const id = $props.id();
	let choosing = $state(false);
	let name = $state('');
	let searching = $state(false);
	let found = $state.raw<SaverPlace[]>([]);
	let message = $state('');

	async function search(e: SubmitEvent): Promise<void> {
		e.preventDefault();
		if (searching || name.trim() === '') return;
		searching = true;
		message = '';
		const places = await weather.places(name).catch(() => null);
		found = places ?? [];
		if (!places) message = 'Couldn’t reach Open-Meteo. Check the connection and try again.';
		else if (places.length === 0) message = 'No place found with that name.';
		searching = false;
	}

	function close(): void {
		choosing = false;
		name = '';
		found = [];
		message = '';
	}

	function use(p: SaverPlace): void {
		weather.choose(p);
		close();
	}

	const position = (p: SaverPlace): string =>
		`${p.latitude.toFixed(2)}, ${p.longitude.toFixed(2)}`.replaceAll('-', '−');
</script>

<StRow
	title={place ? `Weather · ${place.name}` : 'Weather'}
	sub={place
		? 'Open-Meteo, free, no account · every 30 min while the screensaver is up'
		: 'Set a place to show its weather.'}
>
	{#snippet control()}
		<div class="weather-control">
			{#if choosing}
				<StButton label="Done" onClick={close} />
			{:else}
				<StButton label={place ? 'Change' : 'Set a place'} onClick={() => (choosing = true)} />
			{/if}
			<!-- On needs a place first; choosing one turns it on. -->
			<StToggle
				on={prefs.current.weatherOn}
				onChange={(on) => {
					if (on && !place) choosing = true;
					else prefs.update({ weatherOn: on });
				}}
				label="Weather"
			/>
		</div>
	{/snippet}
</StRow>
{#if choosing}
	<section class="weather-place" aria-label="Weather location">
		<form onsubmit={search}>
			<label for="{id}-name">Type a place</label>
			<div class="weather-search">
				<input id="{id}-name" type="search" autocomplete="off" enterkeyhint="search" bind:value={name} />
				<button type="submit" class="st-btn st-btn-secondary" disabled={searching || name.trim() === ''}>
					{searching ? 'Searching…' : 'Search'}
				</button>
			</div>
		</form>
		<div role="status">{message}</div>
		{#each found as p (p.label + position(p))}
			<div class="weather-found">
				<div>
					<div>{p.label}</div>
					<div class="weather-small">{position(p)} · stored rounded to about 1 km</div>
				</div>
				<button type="button" class="st-btn st-btn-primary" aria-label="Use {p.label}" onclick={() => use(p)}>Use</button>
			</div>
		{/each}
		{#if place}
			<div class="weather-found">
				<div>Now: {place.label}</div>
				<StButton
					label="Remove"
					variant="danger"
					onClick={() => {
						weather.forget();
						close();
					}}
				/>
			</div>
		{/if}
		<p class="weather-small">
			Open-Meteo gets the name you search for. After that, only the rounded position is sent, in the weather request. Not in
			backups. Weather data by <a href="https://open-meteo.com" target="_blank" rel="noreferrer noopener">Open-Meteo.com</a> (CC
			BY 4.0).
		</p>
	</section>
{/if}

<style>
	.weather-control,
	.weather-search,
	.weather-found {
		display: flex;
		align-items: center;
		gap: 8px;
	}
	.weather-place {
		display: flex;
		flex-direction: column;
		gap: 12px;
		padding: 12px 18px 16px;
		border-bottom: 1px solid var(--hairline);
		font-size: 13px;
		color: var(--fg-1);
	}
	.weather-place form {
		display: flex;
		flex-direction: column;
		gap: 6px;
	}
	.weather-search input {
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
	.weather-found {
		justify-content: space-between;
	}
	.weather-small {
		margin: 0;
		font-size: 11px;
		line-height: 1.5;
		color: var(--fg-2);
	}
</style>
