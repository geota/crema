<script lang="ts">
	/**
	 * The web screensaver (SS3, #841): a background (Clock, Photos or Black)
	 * under one overlay card, as Android's `SaverOverlay`. Mounted only while
	 * it shows. It changes pixels only: no idle deadline, no machine command.
	 *
	 * **Only a tap dismisses it** (#1077): a press that moves past the slop (a
	 * swipe, a drag) or is cancelled (the browser took the gesture, the tab
	 * went away) is not one, so leaving the tab or the app never dismisses it
	 * and never wakes the machine. The tap is taken on the saver's own `click`,
	 * not on `pointerup`, so the click that follows a touch can't land on the
	 * app underneath. Enter or Space dismiss it too (keyboard and screen
	 * readers).
	 *
	 * The core decides the wording (`saver_status_lines`, `saver_bean_line`),
	 * night hours and long idle, the corner swap, the drift and the row
	 * rotation (`saver_frame`). The slideshow's order is Android's `PhotoPass`.
	 */
	import { onMount, untrack } from 'svelte';
	import { fade } from 'svelte/transition';
	import { FreshnessPalette } from '#lib/saver/palette.js';
	import { SaverFreshness, SaverTone, SaverWeatherIcon, type SaverHeadline, type SaverPlace } from '#lib/core/crema-core.js';
	import type { SaverPrefs, SaverCorner } from '#lib/saver/prefs.svelte.js';
	import type { SaverSources } from '#lib/saver/feeds.svelte.js';
	import type { SaverPhoto, SaverPhotoSource } from '#lib/saver/photo-types.js';
	import { SAVER_RELIST_MS } from '#lib/saver/photo-types.js';
	import { saverFrame } from '#lib/saver/rules.js';
	import { saverClockText, saverRows, type SaverOverlayData, type SaverRow } from '#lib/saver/overlay.js';
	import { PhotoPass } from '#lib/saver/photo-pass.js';
	import Icon from '#lib/icons/Icon.svelte';
	import { prefersReducedMotion } from '#lib/a11y/motion.js';

	let {
		prefs,
		shownAt,
		idleMs,
		overlay,
		photos = null,
		edge = 2560,
		onTap,
		keepWeather,
		headlines,
		keepHeadlines,
		now = () => performance.now(),
		wallNow = () => Date.now()
	}: {
		prefs: SaverPrefs;
		/** `now()` when the saver showed. */
		shownAt: number;
		/** Since the last touch, from the display idle clock. */
		idleMs: () => number;
		overlay: (wallMs: number) => SaverOverlayData;
		photos?: SaverPhotoSource | null;
		/** The long edge photos are decoded at, px. */
		edge?: number;
		/** A real tap on the saver. */
		onTap: () => void;
		/** Keep the place's weather fresh until the returned function is called. */
		keepWeather?: (place: SaverPlace) => () => void;
		/** The headlines to show now, at most `count`. */
		headlines?: (rotation: number, count: number) => SaverHeadline[];
		/** Keep the headlines fresh until the returned function is called. */
		keepHeadlines?: (sources: SaverSources) => () => void;
		now?: () => number;
		wallNow?: () => number;
	} = $props();

	/** Pointer movement past this, CSS px, is a drag, not a tap. */
	const TAP_SLOP = 10;
	/** The cross-fade (Decenza's), and the cut with Reduce motion. */
	const FADE_MS = 2000;
	/** How often the clock and the frame refresh. */
	const TICK_MS = 10_000;

	let wallMs = $state(untrack(() => wallNow()));
	let perfMs = $state(untrack(() => now()));

	onMount(() => {
		const id = setInterval(() => {
			wallMs = wallNow();
			perfMs = now();
		}, TICK_MS);
		return () => clearInterval(id);
	});

	const frame = $derived.by(() => {
		const date = new Date(wallMs);
		return saverFrame({
			minuteOfDay: date.getHours() * 60 + date.getMinutes(),
			epochMinute: Math.floor(wallMs / 60_000),
			idleMs: idleMs(),
			visibleMs: perfMs - shownAt,
			nightOn: prefs.nightOn,
			nightStart: prefs.nightStart,
			nightEnd: prefs.nightEnd
		});
	});

	/** The minute changes the clock text; the 10 s tick doesn't. */
	const minute = $derived(Math.floor(wallMs / 60_000));
	const timeText = $derived(saverClockText(minute * 60_000));
	const data = $derived(overlay(minute * 60_000));
	const weather = $derived(prefs.weatherOn ? data.weather : null);
	const rows = $derived(saverRows(prefs.machineOn ? data.machine : [], prefs.beansOn ? data.bean : null, prefs.lastShotOn ? data.lastShot : null, frame.rotation, weather));

	// Only while the saver can be seen, and never behind the dim clock.
	let pageVisible = $state(document.visibilityState === 'visible');
	const weatherPlace = $derived(prefs.weatherOn && pageVisible && !frame.dimClock ? prefs.weatherPlace : null);
	$effect(() => (weatherPlace && keepWeather ? untrack(() => keepWeather(weatherPlace)) : undefined));
	const wantsHeadlines = $derived(prefs.headlinesOn && pageVisible && !frame.dimClock);
	$effect(() => {
		if (!wantsHeadlines || !keepHeadlines) return;
		const sources = { wikipediaOn: prefs.wikipediaOn, feeds: prefs.feeds };
		return untrack(() => keepHeadlines(sources));
	});

	/** As many headlines as fit under the other rows, with two lines each: the sizes in the styles below, px. */
	let innerHeight = $state(0);
	const headlineRoom = $derived.by(() => {
		const clock = prefs.clockOn || frame.dimClock ? (clockLook ? 71 : 53) : 0;
		const others = clock + 28 * rows.length + (weather ? 22 : 0) + (photoLook ? 32 : 0) + 7;
		return Math.floor((innerHeight - 48 - others) / 78);
	});
	const shownHeadlines = $derived(
		prefs.headlinesOn && headlines ? headlines(frame.rotation, Math.min(prefs.headlinesAtOnce, headlineRoom)) : []
	);

	const WEATHER_ICONS: Record<SaverWeatherIcon, string> = {
		[SaverWeatherIcon.Sun]: 'sun',
		[SaverWeatherIcon.Moon]: 'moon',
		[SaverWeatherIcon.CloudSun]: 'cloud-sun',
		[SaverWeatherIcon.CloudMoon]: 'cloud-moon',
		[SaverWeatherIcon.Cloud]: 'cloud',
		[SaverWeatherIcon.Fog]: 'cloud-fog',
		[SaverWeatherIcon.Rain]: 'cloud-rain',
		[SaverWeatherIcon.Snow]: 'cloud-snow',
		[SaverWeatherIcon.Thunder]: 'cloud-lightning'
	};

	/** Night hours or long idle: the dim clock, whatever the background. */
	const background = $derived(frame.dimClock ? 'clock' : prefs.background);
	const folder = $derived(photos?.folder ?? null);
	const folderPhotos = $derived(folder?.kind === 'ready' ? folder.photos : []);
	const wantsPhotos = $derived(background === 'photos' && photos !== null && folderPhotos.length > 0);

	// ── The slideshow ───────────────────────────────────────────────────────
	interface Shown {
		key: string;
		url: string;
	}
	let current = $state<Shown | null>(null);
	const reduceMotion = prefersReducedMotion();
	const pass = new PhotoPass();
	/** Object URLs still on screen or fading out, revoked once gone. */
	const urls = new Set<string>();

	function release(url: string, delay: number): void {
		setTimeout(() => {
			if (current?.url === url) return;
			URL.revokeObjectURL(url);
			urls.delete(url);
		}, delay);
	}

	/** Show the next photo that reads; skip the ones that don't. */
	async function advance(source: SaverPhotoSource, list: readonly SaverPhoto[]): Promise<void> {
		const byKey = new Map(list.map((p) => [p.key, p]));
		for (let tries = 0; tries < Math.min(list.length, 5); tries++) {
			const key = pass.next(list.map((p) => p.key));
			const photo = key === null ? undefined : byKey.get(key);
			if (!photo) return;
			const blob = await source.image(photo, edge);
			source.markRead(photo, blob !== null);
			if (blob === null) continue;
			if (!wantsPhotos) return;
			const url = URL.createObjectURL(blob);
			urls.add(url);
			const previous = current;
			current = { key: photo.key, url };
			if (previous) release(previous.url, (reduceMotion ? 0 : FADE_MS) + 500);
			return;
		}
	}

	// A new photo now, then one every "Every" seconds, while photos show.
	$effect(() => {
		const source = photos;
		if (!wantsPhotos || !source) {
			untrack(() => {
				if (current) release(current.url, 0);
				current = null;
			});
			return;
		}
		const list = folderPhotos;
		let stopped = false;
		const step = () => {
			if (!stopped) void advance(source, list);
		};
		const shown = untrack(() => current);
		if (shown === null || !list.some((p) => p.key === shown.key)) step();
		const id = setInterval(step, prefs.everySeconds * 1000);
		return () => {
			stopped = true;
			clearInterval(id);
		};
	});

	// The folder again every 15 min while the saver is up: new photos lead.
	$effect(() => {
		const source = photos;
		if (background !== 'photos' || !source) return;
		const id = setInterval(() => void source.refresh().catch(() => {}), SAVER_RELIST_MS);
		return () => clearInterval(id);
	});

	onMount(() => () => {
		for (const url of urls) URL.revokeObjectURL(url);
		urls.clear();
	});

	const photoLook = $derived(background === 'photos' && current !== null);
	const clockLook = $derived(background === 'clock' || (background === 'photos' && current === null));
	/** Black, night and long idle: the card at night brightness. */
	const dimmed = $derived(frame.dimClock || background === 'black');

	const OPPOSITE: Record<SaverCorner, SaverCorner> = {
		bottomLeft: 'topRight',
		bottomRight: 'topLeft',
		topLeft: 'bottomRight',
		topRight: 'bottomLeft'
	};
	const corner = $derived(frame.swapCorner ? OPPOSITE[prefs.corner] : prefs.corner);

	function rowColor(row: SaverRow): string {
		if (row.tone === SaverTone.Warning) return '#C58B8B';
		if (row.tone === SaverTone.Warm) return photoLook ? '#DBA764' : '#8A6A3E';
		if (row.tone === SaverTone.Normal) return photoLook ? '#EDE6DD' : '#8A8A8A';
		if (!photoLook) return '#6E6E6E';
		switch (row.freshness) {
			case SaverFreshness.Best:
				return FreshnessPalette.best;
			case SaverFreshness.Ok:
				return FreshnessPalette.ok;
			case SaverFreshness.Bad:
				return FreshnessPalette.bad;
			case SaverFreshness.Frozen:
				return FreshnessPalette.frozen;
			case SaverFreshness.Unknown:
				return FreshnessPalette.unknown;
			default:
				return '#EDE6DD';
		}
	}

	// ── The tap ─────────────────────────────────────────────────────────────
	let press: { id: number; x: number; y: number; moved: boolean } | null = null;

	function onpointerdown(e: PointerEvent): void {
		press = { id: e.pointerId, x: e.clientX, y: e.clientY, moved: false };
	}

	function onpointermove(e: PointerEvent): void {
		if (!press || e.pointerId !== press.id) return;
		if (Math.hypot(e.clientX - press.x, e.clientY - press.y) > TAP_SLOP) press.moved = true;
	}

	/** The browser took the gesture, or the tab went away: not a tap. */
	function cancel(): void {
		press = null;
	}

	function onclick(): void {
		const tapped = press !== null && !press.moved;
		press = null;
		if (tapped) onTap();
	}

	function onkeydown(e: KeyboardEvent): void {
		if (e.key !== 'Enter' && e.key !== ' ') return;
		e.preventDefault();
		onTap();
	}

	/** Focus the saver, so Enter and Space reach it. */
	function focusOnMount(el: HTMLElement): void {
		el.focus({ preventScroll: true });
	}

	onMount(() => {
		const hidden = () => {
			pageVisible = document.visibilityState === 'visible';
			if (!pageVisible) cancel();
		};
		document.addEventListener('visibilitychange', hidden);
		window.addEventListener('blur', cancel);
		return () => {
			document.removeEventListener('visibilitychange', hidden);
			window.removeEventListener('blur', cancel);
		};
	});
</script>

<svelte:window bind:innerHeight />

<div
	{@attach focusOnMount}
	class="saver"
	role="button"
	tabindex="0"
	aria-label="Dismiss screensaver"
	data-background={background}
	{onpointerdown}
	{onpointermove}
	onpointercancel={cancel}
	{onclick}
	{onkeydown}
>
	{#if photoLook && current}
		{#key current.url}
			<img
				class={['photo', { fit: prefs.fit }]}
				src={current.url}
				alt=""
				draggable="false"
				transition:fade={{ duration: reduceMotion ? 0 : FADE_MS }}
			/>
		{/key}
		<div class="dim" style:opacity={1 - prefs.brightness / 100}></div>
	{/if}
	<div class={['place', clockLook ? 'center' : corner]}>
		<div
			class={['card', { pill: photoLook, dimmed, big: clockLook }]}
			style:translate={`${frame.driftX}px ${frame.driftY}px`}
		>
			{#if prefs.clockOn || frame.dimClock}
				<div class="clock" style:color={photoLook ? '#EDE6DD' : '#8A8A8A'}>{timeText}</div>
			{/if}
			{#each rows as row, i (i)}
				<div class="row" style:color={rowColor(row)}>
					{#if row.icon}<Icon cls="ph ph-{WEATHER_ICONS[row.icon]}" aria-hidden="true" />{/if}
					{row.text}
				</div>
			{/each}
			{#if weather}
				<!-- CC BY 4.0 asks for the credit wherever the data shows. -->
				<div class="credit" style:color={photoLook ? '#EDE6DD' : '#6E6E6E'}>{weather.credit}</div>
			{/if}
			{#each shownHeadlines as headline, i (i)}
				<div class={['headline', { ruled: i === 0 }]} style:color={photoLook ? '#EDE6DD' : '#8A8A8A'}>
					<div class="headline-text">{headline.text}</div>
					<div class="headline-source" style:color={photoLook ? '#A89F93' : '#6E6E6E'}>{headline.source}</div>
				</div>
			{/each}
		</div>
	</div>
</div>

<style>
	/* Always dark, light theme included: no bright full-screen white. */
	.saver {
		position: fixed;
		inset: 0;
		z-index: 1200;
		background: #000;
		overflow: hidden;
		touch-action: none;
		user-select: none;
		-webkit-user-select: none;
		cursor: default;
		outline: none;
	}
	.photo {
		position: absolute;
		inset: 0;
		width: 100%;
		height: 100%;
		object-fit: cover;
		object-position: center;
		pointer-events: none;
	}
	.photo.fit {
		object-fit: contain;
	}
	/* The photo brightness: a flat dark layer, no filter. */
	.dim {
		position: absolute;
		inset: 0;
		background: #000;
		pointer-events: none;
	}
	.place {
		position: absolute;
		inset: 24px;
		display: flex;
		pointer-events: none;
	}
	.place.center {
		align-items: center;
		justify-content: center;
	}
	.place.bottomLeft {
		align-items: flex-end;
		justify-content: flex-start;
	}
	.place.bottomRight {
		align-items: flex-end;
		justify-content: flex-end;
	}
	.place.topLeft {
		align-items: flex-start;
		justify-content: flex-start;
	}
	.place.topRight {
		align-items: flex-start;
		justify-content: flex-end;
	}
	.card {
		display: flex;
		flex-direction: column;
		align-items: flex-start;
		font-family: var(--font-mono);
	}
	.card.big {
		align-items: center;
		text-align: center;
	}
	/* A flat translucent pill on photos; no backdrop-filter on low-end tablets. */
	.card.pill {
		background: rgba(0, 0, 0, 0.72);
		border-radius: 16px;
		padding: 16px;
	}
	.card.dimmed {
		opacity: 0.6;
	}
	.clock {
		font-size: 48px;
		font-weight: 500;
		letter-spacing: -1px;
		line-height: 1.1;
		font-variant-numeric: tabular-nums;
	}
	.card.big .clock {
		font-size: 64px;
	}
	.row {
		display: flex;
		align-items: center;
		gap: 8px;
		font-size: 15px;
		line-height: 1.35;
		padding-top: 7px;
	}
	.credit {
		font-size: 11px;
		padding-top: 7px;
	}
	.headline {
		max-width: min(560px, 100%);
		padding-top: 9px;
	}
	/* A thin line sets the first apart from the rows above. */
	.headline.ruled {
		margin-top: 9px;
		padding-top: 7px;
		border-top: 1px solid rgba(138, 138, 138, 0.35);
	}
	.headline-text {
		font-family: var(--font-serif);
		font-size: 17px;
		line-height: 23px;
		overflow-wrap: anywhere;
		display: -webkit-box;
		-webkit-box-orient: vertical;
		-webkit-line-clamp: 2;
		line-clamp: 2;
		overflow: hidden;
	}
	.headline-source {
		font-size: 11px;
		line-height: 15px;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
</style>
