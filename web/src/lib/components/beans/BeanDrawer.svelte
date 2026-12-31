<script lang="ts">
	import { formatCalendarDay } from '#lib/utils/calendar-day.js';
	import { safeExternalUrl } from '#lib/utils/safe-url.js';
	import Icon from '#lib/icons/Icon.svelte';
	import StarRating from '#lib/components/common/StarRating.svelte';
	import CoffeeIcon from 'phosphor-svelte/lib/CoffeeIcon';
	import MagnifyingGlassPlusIcon from 'phosphor-svelte/lib/MagnifyingGlassPlusIcon';
	import PencilSimpleIcon from 'phosphor-svelte/lib/PencilSimpleIcon';
	import SnowflakeIcon from 'phosphor-svelte/lib/SnowflakeIcon';
	import XIcon from 'phosphor-svelte/lib/XIcon';
	/**
	 * `BeanDrawer` — read-only detail panel that slides in from the right
	 * when a bean tile is clicked. Mirrors the design's `BeanDrawer.svelte`
	 * structure: a hero + status strip + collapsible groups (Identity,
	 * Origin, Bag + Grinder, Dates, Tasting, Buy-again, Shots) and a
	 * footer with Set-active / Edit / Archive / Delete.
	 *
	 * Editing happens elsewhere — the design's drawer is *display*, not
	 * an input surface. Clicking the Edit footer button fires `onEdit(id)`
	 * which the parent uses to navigate to the full editor route.
	 */
	import {
		daysOffRoast,
		beanDaysOffRoast,
		roastBand5,
		roasterMarkTone,
		beanFreshness,
		freshnessColor,
		type Bean,
		type Roaster,
		getBeanStore
	} from '#lib/bean/index.js';
	import {
		DEFAULT_GRIND_SCALE,
		NO_GRINDER_ID,
		bagGrindSlots,
		eachKeys,
		formatGrind,
		isLiveGrinder,
		grindScaleRefusal
	} from '#lib/bean/grinder.js';
	import { getHistoryStore, effectiveGrindSetting, yieldOf } from '#lib/history/index.js';
	import { bagRows, getHistoryReads } from '#lib/history/reads.svelte.js';
	import { getProfileStore } from '#lib/profiles/index.js';
	import { restoreFocus, trapTab } from '#lib/a11y/focus.js';
	import { methodLabel, shotTitle } from '#lib/brew/methods.js';
	import BeanImage from './BeanImage.svelte';
	import BeanPhotoViewer from './BeanPhotoViewer.svelte';
	import RoastSlider from './RoastSlider.svelte';
	import BeanDeleteSplit from './BeanDeleteSplit.svelte';
	import { brews_remaining_estimate } from '#lib/wasm/de1_wasm.js';

	let {
		bean,
		roaster,
		isActive,
		onClose,
		screen = false,
		onSetActive,
		onEdit,
		onToggleArchived,
		onToggleFavourite,
		onOpenShot,
		onSeeAllShots,
		onLogBrew = null
	}: {
		bean: Bean;
		roaster: Roaster | null;
		isActive: boolean;
		onClose: () => void;
		/**
		 * Render as a pushed phone screen in the page (Android
		 * `PhoneBeanDetailScreen`), not a modal: the top bar carries the name,
		 * star, edit and back, so the drawer's own head stays out.
		 */
		screen?: boolean;
		onSetActive: (id: string) => void;
		onEdit: (id: string) => void;
		onToggleArchived: (id: string) => void;
		onToggleFavourite: (id: string) => void;
		/** Open one of this bag's shots in History (detail selected). */
		onOpenShot: (shotId: string) => void;
		/** Open History filtered to this bag ("See all N shots"). */
		onSeeAllShots: () => void;
		/**
		 * Open the Log-brew form pre-filled with this bag (issue #10) —
		 * the "bag in hand, log what you just used" door. Optional so
		 * embedding surfaces without the dialog can omit it.
		 */
		onLogBrew?: ((beanId: string) => void) | null;
	} = $props();

	const history = getHistoryStore();
	const profiles = getProfileStore();
	const library = getBeanStore();

	/**
	 * The bag's saved grinds, read-only (#488): the grinder's name as on
	 * Devices (the saved copy once it's gone), with a hand-brew row's method
	 * ("Niche Zero · Pour over", #936), ★ on this bag's grinder, and the value
	 * with that grinder's unit. One row per (grinder, family): the core's slot.
	 */
	const savedGrinds = $derived.by(() => {
		const rows = bean.grinds ?? [];
		const slots = bagGrindSlots(rows);
		const keys = eachKeys(slots.map((s) => s.key));
		return rows.map((g, i) => {
			const none = g.grinderId === NO_GRINDER_ID;
			const grinder = none ? null : library.getGrinder(g.grinderId);
			const live = none || (grinder !== null && isLiveGrinder(grinder));
			const scale = grinder && grindScaleRefusal(grinder.scale) === null ? grinder.scale : DEFAULT_GRIND_SCALE;
			const name = none ? 'No grinder' : (live ? grinder?.name : null) || g.grinderName || 'Unknown grinder';
			const family = slots[i].family ?? null;
			return {
				key: keys[i],
				name: family === null ? name : `${name} · ${methodLabel(family)}`,
				starred: g.starred,
				live,
				value: formatGrind(g.grind, scale)
			};
		});
	});

	/**
	 * The bag's linked profile, resolved for display. A dangling id (profile
	 * deleted, or a cross-device import of a device-local custom) is tolerated
	 * everywhere else, so it is tolerated here too — the row reads "(missing
	 * profile)" rather than going blank, which is the difference between "no
	 * link" and "a link that no longer resolves".
	 */
	const linkedProfileLabel = $derived.by<string | null>(() => {
		if (!bean.linkedProfileId) return null;
		return profiles.all.find((p) => p.id === bean.linkedProfileId)?.name ?? '(missing profile)';
	});

	/** Full-size photo overlay — only reachable when a photo exists. */
	let photoOpen = $state(false);

	const mt = $derived(roasterMarkTone(roaster));
	const days = $derived(beanDaysOffRoast(bean));
	const freshness = $derived(beanFreshness(bean));
	const freshColor = $derived(freshnessColor(freshness));
	const freshLabel = $derived(
		freshness === 'best'
			? 'In window'
			: freshness === 'ok'
				? 'Fading'
				: freshness === 'bad'
					? 'Stale'
					: 'Unknown'
	);

	const isFrozen = $derived(!!bean.frozenOn && !bean.defrostedOn);
	const isArchived = $derived(bean.archivedAt != null);
	const openedDays = $derived(bean.openedOn ? daysOffRoast(bean.openedOn) : null);

	const burnPct = $derived.by<number>(() => {
		if (bean.bagSize <= 0) return 0;
		return Math.max(0, Math.min(100, (bean.remaining / bean.bagSize) * 100));
	});
	// This bag's shots, newest first, by a query (#310 W3).
	const bagShots = getHistoryReads().watch(() => bagRows(bean.id), []);
	const shotsWithThis = $derived(bagShots.value);

	/**
	 * "≈ N brews" left in the bag — the core's `brews_remaining_estimate`
	 * (this bag's own mean dose over its newest 10 records, 18 g fallback),
	 * shared with Android (issue #10). Untracked bags (no size) show none.
	 */
	const brewsRemaining = $derived.by<number>(() => {
		if (bean.bagSize <= 0) return 0;
		const doses = Float32Array.from(shotsWithThis.map((s) => s.metadata.dose ?? 0));
		return brews_remaining_estimate(bean.remaining, doses);
	});

	// Group open/closed state — match the design's defaults.
	let openIdentity = $state(true);
	let openDates = $state(true);
	let openBag = $state(true);
	let openOrigin = $state(true);
	let openTasting = $state(true);
	let openBuyAgain = $state(false);
	let openShots = $state(true);

	// A stored day is a calendar day: read it as local midnight, not UTC.
	const fmtDate = (s: string | null): string => formatCalendarDay(s);

	function onKey(e: KeyboardEvent): void {
		// A dialog stacked on top (ConfirmDialog) handles its own Escape first.
		if (e.key === 'Escape' && !e.defaultPrevented && !screen) {
			e.preventDefault();
			onClose();
		}
	}

	/*
	 * Modal focus handling (cohort review 07 #10): the drawer takes focus when
	 * it mounts, Tab stays inside it, and closing hands focus back to the
	 * card that opened it (when that card still exists).
	 */
	function modalFocus(node: HTMLElement): () => void {
		const opener = document.activeElement;
		node.focus({ preventScroll: true });
		return () => {
			restoreFocus(opener);
		};
	}

</script>

{#if !screen}
	<div
		class="bn-drawer-scrim"
		onclick={onClose}
		onkeydown={onKey}
		role="button"
		tabindex="-1"
		aria-label="Close detail"
	></div>
{/if}

<!-- The drawer is a modal dialog: the scrim covers the page, focus moves in
     on open and is trapped, Escape (window-level, below) closes it, and focus
     returns to the opening card. -->
<svelte:window onkeydown={onKey} />
<!-- svelte-ignore a11y_no_noninteractive_tabindex: a dialog except on the phone screen, where it has no tabindex -->
<div
	{@attach screen ? undefined : modalFocus}
	class={['bn-drawer', { 'is-screen': screen }]}
	role={screen ? undefined : 'dialog'}
	aria-modal={screen ? undefined : 'true'}
	aria-labelledby={screen ? undefined : 'bn-drawer-name'}
	tabindex={screen ? undefined : -1}
	onkeydown={(e) => {
		if (!screen) trapTab(e, e.currentTarget);
	}}
>
	{#if !screen}
	<header class="bn-drawer-head">
		<div class="bn-drawer-roaster">
			<span class="bn-drawer-roaster-mark" style="--tone: {mt.tone}">{mt.mark}</span>
			<span class="bn-drawer-roaster-name">{roaster?.name ?? 'No roaster'}</span>
		</div>
		<div class="bn-drawer-actions">
			{#if isActive}
				<span class="bn-drawer-pill bn-drawer-pill-on">
					<span class="bn-drawer-pill-dot"></span> Active
				</span>
			{/if}
			<button
				class="bn-drawer-icon"
				onclick={() => onToggleFavourite(bean.id)}
				title={bean.favourite ? 'Remove from favorites' : 'Add to favorites'}
				aria-label={bean.favourite ? 'Remove from favorites' : 'Add to favorites'}
			>
				<Icon
					cls={bean.favourite ? 'ph-fill ph-star' : 'ph ph-star'}
					color={bean.favourite ? 'var(--copper-400)' : undefined}
				 />
			</button>
			<button
				class="bn-drawer-icon"
				onclick={() => onEdit(bean.id)}
				title="Edit"
				aria-label="Edit"
			>
				<PencilSimpleIcon aria-hidden="true" />
			</button>
			<button
				class="bn-drawer-icon"
				onclick={onClose}
				title="Close"
				aria-label="Close"
			>
				<XIcon aria-hidden="true" />
			</button>
		</div>
	</header>
	{/if}

	<div class="bn-drawer-scroll">
		<!-- Hero. With a photo the tile becomes a button into the full-size
		     viewer — a bag label is unreadable at 96 px, which is the whole
		     complaint in issue 61. Without one it stays inert chrome. -->
		<div class="bn-drawer-hero">
			{#snippet photoInner(zoomable: boolean)}
				<BeanImage ref={bean.imageRef} className="bn-drawer-photo-img">
					{#snippet fallback()}
						<div class="bn-drawer-photo-mark">{mt.mark}</div>
					{/snippet}
				</BeanImage>
				{#if zoomable}
					<span class="bn-drawer-photo-zoom" aria-hidden="true">
						<MagnifyingGlassPlusIcon />
					</span>
				{/if}
				{#if isFrozen}
					<div class="bn-drawer-photo-frozen" title="Frozen storage">
						<SnowflakeIcon weight="fill" aria-hidden="true" />
					</div>
				{/if}
			{/snippet}
			{#if bean.imageRef}
				<button
					class="bn-drawer-photo is-zoomable"
					style="--tone: {mt.tone}"
					onclick={() => (photoOpen = true)}
					title="View photo"
					aria-label={`View ${bean.name || 'bag'} photo`}
				>
					{@render photoInner(true)}
				</button>
			{:else}
				<div class="bn-drawer-photo" style="--tone: {mt.tone}">
					{@render photoInner(false)}
				</div>
			{/if}
			<div class="bn-drawer-hero-text">
				<div class="bn-drawer-name" id="bn-drawer-name">
					{bean.name || 'Untitled bag'}
				</div>
				<div class="bn-drawer-origin">
					{#if bean.origin.country}
						{bean.origin.country}{bean.origin.region
							? ' · ' + bean.origin.region
							: ''}
					{:else}
						No origin set
					{/if}
				</div>
				<div class="bn-drawer-pills">
					{#if bean.roastLevel != null}
						<span class="bn-tile-roastpill"
							>{roastBand5(bean.roastLevel)} · {bean.roastLevel}/10</span
						>
					{/if}
					{#if bean.mix === 'blend'}
						<span class="bn-tile-pill">Blend</span>
					{/if}
					{#if bean.decaf}
						<span class="bn-tile-pill">Decaf</span>
					{/if}
					<span class="bn-drawer-rating">
						<StarRating rating={bean.rating} />
					</span>
				</div>
			</div>
		</div>

		<!-- Status strip -->
		<div class="bn-drawer-status">
			<div class="bn-drawer-status-row">
				<div class="bn-drawer-status-cell">
					<div class="bn-cell-label">Off roast</div>
					<div class="bn-cell-val">
						<span class="bn-status-dot" style:background={freshColor}></span>{days ??
							'—'}<em>{days != null ? 'd' : ''}</em>
					</div>
					<div class="bn-cell-sub">{freshLabel}</div>
				</div>
				<div class="bn-drawer-status-cell">
					<div class="bn-cell-label">Opened</div>
					<div class="bn-cell-val">{openedDays ?? '—'}<em>{openedDays != null ? 'd' : ''}</em></div>
					<div class="bn-cell-sub">{fmtDate(bean.openedOn)}</div>
				</div>
				<div class="bn-drawer-status-cell">
					<div class="bn-cell-label">Remaining</div>
					<div class="bn-cell-val">{bean.remaining.toFixed(0)}<em>g</em></div>
					<div class="bn-cell-sub">
						of {bean.bagSize.toFixed(0)}<em>g</em>
						{#if brewsRemaining > 0}· ≈{brewsRemaining} brews{/if}
					</div>
				</div>
				<div class="bn-drawer-status-cell">
					<div class="bn-cell-label">Brews</div>
					<div class="bn-cell-val">{shotsWithThis.length}</div>
					<div class="bn-cell-sub">
						{bean.qualityScore ? bean.qualityScore + ' score' : 'in history'}
					</div>
				</div>
			</div>
			{#if bean.bagSize > 0}
				<div class="bn-drawer-burn">
					<div class="bn-drawer-burn-track">
						<div class="bn-drawer-burn-fill" style:width="{burnPct}%"></div>
					</div>
				</div>
			{/if}
		</div>

		<!-- Identity -->
		<section class="bn-group" class:is-collapsed={!openIdentity}>
			<header class="bn-group-head">
				<div class="bn-group-title">Identity</div>
				<button
					class="bn-group-toggle"
					onclick={() => (openIdentity = !openIdentity)}
					aria-label={openIdentity ? 'Collapse' : 'Expand'}
				>
					<Icon cls={openIdentity ? 'ph ph-caret-up' : 'ph ph-caret-down'} />
				</button>
			</header>
			{#if openIdentity}
				<div class="bn-group-body">
					<div class="bn-row"><div class="bn-row-label">Name</div><div class="bn-row-val">{bean.name || '—'}</div></div>
					<div class="bn-row"><div class="bn-row-label">Roaster</div><div class="bn-row-val">{roaster?.name ?? '—'}</div></div>
					<div class="bn-row">
						<div class="bn-row-label">Roast level</div>
						<div class="bn-row-val"><RoastSlider value={bean.roastLevel} /></div>
					</div>
					<div class="bn-row">
						<div class="bn-row-label">Roasted for</div>
						<div class="bn-row-val">
							{bean.roastType
								? bean.roastType.charAt(0).toUpperCase() + bean.roastType.slice(1)
								: '—'}
						</div>
					</div>
					<div class="bn-row"><div class="bn-row-label">Mix</div><div class="bn-row-val">{bean.mix === 'blend' ? 'Blend' : bean.mix === 'single' ? 'Single origin' : '—'}</div></div>
					<div class="bn-row"><div class="bn-row-label">Decaf</div><div class="bn-row-val">{bean.decaf ? 'Yes' : 'No'}</div></div>
					<div class="bn-row">
						<div class="bn-row-label">Linked profile</div>
						<div class="bn-row-val">{linkedProfileLabel ?? '—'}</div>
					</div>
					{#if bean.tags.length > 0}
						<div class="bn-row">
							<div class="bn-row-label">Tags</div>
							<div class="bn-row-val bn-row-tags">
								{#each bean.tags as t (t)}
									<span class="bn-tile-pill bn-tile-pill-tag">{t}</span>
								{/each}
							</div>
						</div>
					{/if}
				</div>
			{/if}
		</section>

		<!-- Dates -->
		<section class="bn-group" class:is-collapsed={!openDates}>
			<header class="bn-group-head">
				<div class="bn-group-title">Dates</div>
				<button
					class="bn-group-toggle"
					onclick={() => (openDates = !openDates)}
					aria-expanded={openDates}
					aria-label={openDates ? 'Collapse Dates' : 'Expand Dates'}
				>
					<Icon cls={openDates ? 'ph ph-caret-up' : 'ph ph-caret-down'} />
				</button>
			</header>
			{#if openDates}
				<div class="bn-group-body">
					<div class="bn-row"><div class="bn-row-label">Roasted on</div><div class="bn-row-val">{fmtDate(bean.roastedOn)}{days != null ? ` · ${days}d ago` : ''}</div></div>
					<div class="bn-row"><div class="bn-row-label">Opened on</div><div class="bn-row-val">{fmtDate(bean.openedOn)}{openedDays != null ? ` · ${openedDays}d ago` : ''}</div></div>
					<div class="bn-row"><div class="bn-row-label">Frozen since</div><div class="bn-row-val">{fmtDate(bean.frozenOn)}</div></div>
					<div class="bn-row"><div class="bn-row-label">Defrosted on</div><div class="bn-row-val">{fmtDate(bean.defrostedOn)}</div></div>
				</div>
			{/if}
		</section>

		<!-- Bag + Grinder -->
		<section class="bn-group" class:is-collapsed={!openBag}>
			<header class="bn-group-head">
				<div class="bn-group-title">Bag &amp; grinder</div>
				<button
					class="bn-group-toggle"
					onclick={() => (openBag = !openBag)}
					aria-expanded={openBag}
					aria-label={openBag ? 'Collapse Bag' : 'Expand Bag'}
				>
					<Icon cls={openBag ? 'ph ph-caret-up' : 'ph ph-caret-down'} />
				</button>
			</header>
			{#if openBag}
				<div class="bn-group-body">
					<div class="bn-row"><div class="bn-row-label">Bag size</div><div class="bn-row-val">{bean.bagSize > 0 ? `${bean.bagSize.toFixed(0)}g` : '—'}</div></div>
					<div class="bn-row"><div class="bn-row-label">Remaining</div><div class="bn-row-val">{bean.bagSize > 0 || bean.remaining > 0 ? `${bean.remaining.toFixed(0)}g` : '—'}</div></div>
					{#each savedGrinds as g (g.key)}
						<div class={['bn-row', { 'is-gone': !g.live }]}>
							<div class="bn-row-label">
								{g.name}{#if g.starred}&nbsp;<span class="bn-star" aria-hidden="true">★</span><span class="bn-sr">, this bag's grinder</span>{/if}{#if !g.live}<span class="bn-sr">, no longer on Devices</span>{/if}
							</div>
							<div class="bn-row-val">{g.value}</div>
						</div>
					{:else}
						<div class="bn-row"><div class="bn-row-label">Grind</div><div class="bn-row-val">—</div></div>
					{/each}
				</div>
			{/if}
		</section>

		<!-- Origin -->
		<section class="bn-group" class:is-collapsed={!openOrigin}>
			<header class="bn-group-head">
				<div class="bn-group-title">Origin</div>
				<button
					class="bn-group-toggle"
					onclick={() => (openOrigin = !openOrigin)}
					aria-expanded={openOrigin}
					aria-label={openOrigin ? 'Collapse Origin' : 'Expand Origin'}
				>
					<Icon cls={openOrigin ? 'ph ph-caret-up' : 'ph ph-caret-down'} />
				</button>
			</header>
			{#if openOrigin}
				<div class="bn-group-body">
					<div class="bn-row"><div class="bn-row-label">Country</div><div class="bn-row-val">{bean.origin.country || '—'}</div></div>
					<div class="bn-row"><div class="bn-row-label">Region</div><div class="bn-row-val">{bean.origin.region || '—'}</div></div>
					<div class="bn-row"><div class="bn-row-label">Farm</div><div class="bn-row-val">{bean.origin.farm || '—'}</div></div>
					<div class="bn-row"><div class="bn-row-label">Farmer</div><div class="bn-row-val">{bean.origin.farmer || '—'}</div></div>
					<div class="bn-row"><div class="bn-row-label">Variety</div><div class="bn-row-val">{bean.origin.variety || '—'}</div></div>
					<div class="bn-row"><div class="bn-row-label">Elevation</div><div class="bn-row-val">{bean.origin.elevation || '—'}</div></div>
					<div class="bn-row"><div class="bn-row-label">Processing</div><div class="bn-row-val">{bean.origin.processing || '—'}</div></div>
					<div class="bn-row"><div class="bn-row-label">Harvest</div><div class="bn-row-val">{bean.origin.harvestTime || '—'}</div></div>
				</div>
			{/if}
		</section>

		<!-- Tasting -->
		<section class="bn-group" class:is-collapsed={!openTasting}>
			<header class="bn-group-head">
				<div class="bn-group-title">Tasting</div>
				<button
					class="bn-group-toggle"
					onclick={() => (openTasting = !openTasting)}
					aria-expanded={openTasting}
					aria-label={openTasting ? 'Collapse Tasting' : 'Expand Tasting'}
				>
					<Icon cls={openTasting ? 'ph ph-caret-up' : 'ph ph-caret-down'} />
				</button>
			</header>
			{#if openTasting}
				<div class="bn-group-body">
					<div class="bn-row"><div class="bn-row-label">Score</div><div class="bn-row-val">{bean.qualityScore || '—'}</div></div>
					<div class="bn-row"><div class="bn-row-label">Rating</div><div class="bn-row-val bn-row-rating">
							<StarRating rating={bean.rating} />
						
					</div></div>
					{#if bean.tastingNotes}
						<div class="bn-row bn-row-stack">
							<div class="bn-row-label">Tasting notes</div>
							<div class="bn-row-val bn-row-notes">{bean.tastingNotes}</div>
						</div>
					{/if}
					<!-- The free-form box, distinct from tasting notes. It had no
					     read-only surface at all before issue 61 — the editor was
					     the only place it existed. -->
					{#if bean.notes}
						<div class="bn-row bn-row-stack">
							<div class="bn-row-label">Notes</div>
							<div class="bn-row-val bn-row-notes">{bean.notes}</div>
						</div>
					{/if}
				</div>
			{/if}
		</section>

		<!-- Buy again -->
		<section class="bn-group" class:is-collapsed={!openBuyAgain}>
			<header class="bn-group-head">
				<div class="bn-group-title">Buy again</div>
				<button
					class="bn-group-toggle"
					onclick={() => (openBuyAgain = !openBuyAgain)}
					aria-expanded={openBuyAgain}
					aria-label={openBuyAgain ? 'Collapse Buy again' : 'Expand Buy again'}
				>
					<Icon cls={openBuyAgain ? 'ph ph-caret-up' : 'ph ph-caret-down'} />
				</button>
			</header>
			{#if openBuyAgain}
				<div class="bn-group-body">
					<div class="bn-row"><div class="bn-row-label">Place</div><div class="bn-row-val">{bean.placeOfPurchase || '—'}</div></div>
					<div class="bn-row">
						<div class="bn-row-label">Cost</div>
						<div class="bn-row-val">{bean.cost != null ? bean.cost.toFixed(2) : '—'}</div>
					</div>
					<div class="bn-row">
						<div class="bn-row-label">URL</div>
						<div class="bn-row-val">
							{#if bean.url && safeExternalUrl(bean.url)}
								<a
									class="bn-link"
									href={safeExternalUrl(bean.url)}
									target="_blank"
									rel="noopener noreferrer">{bean.url.replace(/^https?:\/\//, '')}</a
								>
							{:else if bean.url}
								{bean.url}
							{:else}
								—
							{/if}
						</div>
					</div>
				</div>
			{/if}
		</section>

		<!-- Shots with this bean -->
		{#if shotsWithThis.length > 0}
			<section class="bn-group" class:is-collapsed={!openShots}>
				<header class="bn-group-head">
					<div class="bn-group-title">
						Shots <span class="bn-group-count">{shotsWithThis.length}</span>
					</div>
					<button
						class="bn-group-toggle"
						onclick={() => (openShots = !openShots)}
						aria-expanded={openShots}
						aria-label={openShots ? 'Collapse Shots' : 'Expand Shots'}
					>
						<Icon cls={openShots ? 'ph ph-caret-up' : 'ph ph-caret-down'} />
					</button>
				</header>
				{#if openShots}
					<div class="bn-group-body">
						<div class="bn-shotrows">
							{#each shotsWithThis.slice(0, 5) as s (s.id)}
								{@const sRating = s.metadata.rating ?? 0}
								{@const sGrind = effectiveGrindSetting(s)}
								{@const sYield = yieldOf(s)}
								{@const sNote = s.metadata.nextPlan?.trim() || s.metadata.notes?.trim() || ''}
								<button
									class="bn-shotrow"
									onclick={() => onOpenShot(s.id)}
									title="Open this shot in History"
								>
									<div class="bn-shotrow-time">
										{new Date(s.completedAt).toLocaleDateString(undefined, {
											month: 'short',
											day: 'numeric'
										})}
									</div>
									<div class="bn-shotrow-meta">
										<span class="bn-shotrow-profile">{shotTitle(s)}</span>
										<span class="bn-shotrow-dial">
											{[
												sGrind ? `Grind ${sGrind}` : null,
												sYield != null ? `${sYield.toFixed(1)} g` : null,
												`${Math.round(s.record.duration / 1000)} s`
											]
												.filter(Boolean)
												.join(' · ')}
										</span>
										{#if sNote}
											<span class="bn-shotrow-note">{sNote}</span>
										{/if}
									</div>
									<div class="bn-shotrow-rating">
										<StarRating rating={sRating} />
									</div>
								</button>
							{/each}
						</div>
						{#if shotsWithThis.length > 5}
							<button class="bn-shots-all" onclick={onSeeAllShots}>
								See all {shotsWithThis.length} shots
							</button>
						{/if}
					</div>
				{/if}
			</section>
		{/if}

		<div class="bn-drawer-foot">
			<button
				class="bn-foot-btn bn-foot-btn-danger"
				onclick={() => onToggleArchived(bean.id)}
			>
				<Icon cls={isArchived ? 'ph ph-archive-box' : 'ph ph-archive'} />
				{isArchived ? 'Restore' : 'Archive'}
			</button>
			<BeanDeleteSplit
				beanId={bean.id}
				beanName={bean.name || 'this bag'}
				label="Delete"
				size="md"
				onDeleted={onClose}
			/>
			{#if onLogBrew && !isArchived}
				<!-- The inventory-first door to the Brew Log (issue #10):
				     bag in hand, log what you just used. -->
				<button class="bn-foot-btn" onclick={() => onLogBrew?.(bean.id)}>
					<Icon cls="ph ph-plus-circle" aria-hidden="true" /> Log a brew
				</button>
			{/if}
			{#if !isActive && !isArchived}
				<button class="bn-foot-btn bn-foot-btn-primary" onclick={() => onSetActive(bean.id)}>
					<CoffeeIcon aria-hidden="true" /> Set active
				</button>
			{/if}
		</div>
	</div>
</div>

{#if photoOpen}
	<BeanPhotoViewer
		imageRef={bean.imageRef}
		caption={bean.name || 'Untitled bag'}
		onClose={() => (photoOpen = false)}
	/>
{/if}

<style>
	/* Phone width: the pushed detail screen flows in the page, which scrolls. */
	@media (max-width: 600px) {
		.bn-drawer.is-screen {
			position: static;
			width: auto;
			min-height: 0;
			border: 0;
			box-shadow: none;
		}
		.bn-drawer.is-screen .bn-drawer-scroll {
			overflow: visible;
		}
	}
	.bn-drawer-scrim {
		position: fixed;
		inset: 0;
		background: rgba(var(--scrim-rgb, 0, 0, 0), 0.4);
		z-index: 68;
	}
	/* The panel takes focus as the dialog; keep its own shadow rather than
	   the global focus ring around the whole drawer. */
	.bn-drawer:focus-visible {
		outline: none;
		box-shadow: -16px 0 48px rgba(0, 0, 0, 0.18);
	}
	.bn-drawer {
		position: fixed;
		top: 0;
		right: 0;
		bottom: 0;
		width: min(440px, 100vw);
		background: var(--bg-page);
		border-left: 1px solid rgba(var(--tint-rgb), 0.12);
		z-index: 69;
		display: flex;
		flex-direction: column;
		box-shadow: -16px 0 48px rgba(0, 0, 0, 0.18);
	}
	.bn-drawer-head {
		display: flex;
		justify-content: space-between;
		align-items: center;
		padding: 14px 18px;
		border-bottom: 1px solid rgba(var(--tint-rgb), 0.08);
		gap: 12px;
		flex-shrink: 0;
	}
	.bn-drawer-roaster {
		display: inline-flex;
		align-items: center;
		gap: 8px;
		min-width: 0;
	}
	.bn-drawer-roaster-mark {
		width: 24px;
		height: 24px;
		border-radius: 50%;
		background: var(--tone, var(--copper-500));
		color: #fff;
		display: inline-flex;
		align-items: center;
		justify-content: center;
		font-family: var(--font-sans);
		font-weight: 700;
		font-size: 10px;
		letter-spacing: 0.04em;
		flex-shrink: 0;
	}
	.bn-drawer-roaster-name {
		font-family: var(--font-sans);
		font-size: 12px;
		font-weight: 600;
		color: var(--fg-1);
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.bn-drawer-actions {
		display: inline-flex;
		align-items: center;
		gap: 4px;
	}
	.bn-drawer-pill {
		display: inline-flex;
		align-items: center;
		gap: 5px;
		padding: 3px 9px;
		border-radius: var(--radius-pill);
		font-family: var(--font-sans);
		font-size: 9.5px;
		font-weight: 700;
		text-transform: uppercase;
		letter-spacing: var(--track-allcaps);
	}
	.bn-drawer-pill-on {
		background: var(--copper-500);
		color: var(--fg-on-accent);
	}
	.bn-drawer-pill-dot {
		width: 5px;
		height: 5px;
		border-radius: 50%;
		background: currentColor;
	}
	.bn-drawer-icon {
		background: transparent;
		border: 0;
		color: var(--fg-3);
		font-size: 14px;
		padding: 6px;
		border-radius: var(--radius-sm);
		cursor: pointer;
		display: inline-flex;
		align-items: center;
		justify-content: center;
	}
	.bn-drawer-icon:hover {
		background: rgba(var(--tint-rgb), 0.08);
		color: var(--fg-1);
	}

	.bn-drawer-scroll {
		flex: 1 1 auto;
		overflow-y: auto;
		padding: 16px 18px 20px;
		display: flex;
		flex-direction: column;
		gap: 14px;
	}

	/* Hero */
	.bn-drawer-hero {
		display: flex;
		gap: 14px;
		align-items: flex-start;
	}
	.bn-drawer-photo {
		position: relative;
		width: 96px;
		height: 96px;
		flex-shrink: 0;
		border-radius: var(--radius-md);
		background:
			linear-gradient(135deg, color-mix(in srgb, var(--tone) 88%, transparent), var(--tone)),
			var(--tone);
		display: flex;
		align-items: center;
		justify-content: center;
		overflow: hidden;
		box-shadow: inset 0 1px 0 rgba(255, 255, 255, 0.1);
		/* Reset the <button> chrome the zoomable variant renders as. */
		padding: 0;
		border: 0;
		font: inherit;
		color: inherit;
	}
	.bn-drawer-photo.is-zoomable {
		cursor: zoom-in;
	}
	/* The magnifier only appears on hover/focus: a persistent badge over a
	   96 px thumbnail competes with the photo it is advertising. */
	.bn-drawer-photo-zoom {
		position: absolute;
		inset: 0;
		display: flex;
		align-items: center;
		justify-content: center;
		background: rgba(0, 0, 0, 0.42);
		color: #fff;
		font-size: 20px;
		opacity: 0;
		transition: opacity var(--dur-1) var(--ease);
	}
	.bn-drawer-photo.is-zoomable:hover .bn-drawer-photo-zoom,
	.bn-drawer-photo.is-zoomable:focus-visible .bn-drawer-photo-zoom {
		opacity: 1;
	}
	:global(.bn-drawer-photo-img) {
		width: 100%;
		height: 100%;
		object-fit: cover;
		display: block;
	}
	.bn-drawer-photo-mark {
		font-family: var(--font-serif);
		font-weight: 500;
		font-size: 38px;
		color: rgba(255, 255, 255, 0.92);
		letter-spacing: -0.02em;
	}
	.bn-drawer-photo-frozen {
		position: absolute;
		top: 6px;
		right: 6px;
		width: 24px;
		height: 24px;
		display: inline-flex;
		align-items: center;
		justify-content: center;
		background: rgba(125, 160, 205, 0.95);
		color: #fff;
		border-radius: 50%;
		font-size: 12px;
	}
	.bn-drawer-hero-text {
		flex: 1 1 auto;
		min-width: 0;
		display: flex;
		flex-direction: column;
		gap: 4px;
	}
	.bn-drawer-name {
		font-family: var(--font-serif);
		font-size: 21px;
		font-weight: 500;
		line-height: 1.2;
		color: var(--fg-1);
		letter-spacing: -0.01em;
	}
	.bn-drawer-origin {
		font-family: var(--font-sans);
		font-size: 12px;
		color: var(--fg-3);
	}
	.bn-drawer-pills {
		display: flex;
		flex-wrap: wrap;
		gap: 4px;
		margin-top: 4px;
		align-items: center;
	}
	.bn-tile-roastpill {
		display: inline-flex;
		align-items: center;
		font-family: var(--font-sans);
		font-size: 9.5px;
		font-weight: 600;
		padding: 2px 7px;
		border-radius: var(--radius-pill);
		background: rgba(var(--copper-rgb), 0.14);
		color: var(--fg-accent);
		border: 1px solid rgba(var(--copper-rgb), 0.28);
		letter-spacing: 0.02em;
	}
	.bn-tile-pill {
		display: inline-flex;
		font-family: var(--font-sans);
		font-size: 9.5px;
		font-weight: 600;
		padding: 2px 7px;
		border-radius: var(--radius-pill);
		background: rgba(var(--tint-rgb), 0.06);
		color: var(--fg-3);
		border: 1px solid rgba(var(--tint-rgb), 0.1);
		letter-spacing: 0.02em;
	}
	.bn-tile-pill-tag {
		background: rgba(var(--copper-rgb), 0.08);
		color: var(--fg-accent);
		border-color: rgba(var(--copper-rgb), 0.22);
		font-weight: 500;
	}
	.bn-drawer-rating {
		display: inline-flex;
		gap: 1px;
		margin-left: 4px;
		font-size: 11px;
		color: var(--fg-accent);
	}
	.bn-drawer-rating :global(svg) {
		color: var(--fg-muted);
	}

	/* Status strip */
	.bn-drawer-status {
		display: flex;
		flex-direction: column;
		gap: 8px;
		background: rgba(var(--tint-rgb), 0.04);
		border: 1px solid rgba(var(--tint-rgb), 0.06);
		border-radius: var(--radius-md);
		padding: 12px 14px;
	}
	.bn-drawer-status-row {
		display: grid;
		grid-template-columns: repeat(4, 1fr);
		gap: 10px;
	}
	.bn-drawer-status-cell {
		display: flex;
		flex-direction: column;
		gap: 2px;
		min-width: 0;
	}
	.bn-cell-label {
		font-family: var(--font-sans);
		font-size: 9px;
		letter-spacing: var(--track-allcaps);
		text-transform: uppercase;
		font-weight: 600;
		color: var(--fg-muted);
	}
	.bn-cell-val {
		font-family: var(--font-mono);
		font-variant-numeric: tabular-nums;
		font-size: 16px;
		font-weight: 600;
		color: var(--fg-1);
		display: inline-flex;
		align-items: center;
		gap: 5px;
	}
	.bn-cell-val em {
		font-style: normal;
		color: var(--fg-muted);
		font-size: 11px;
	}
	.bn-status-dot {
		width: 6px;
		height: 6px;
		border-radius: 50%;
	}
	.bn-cell-sub {
		font-family: var(--font-sans);
		font-size: 10px;
		color: var(--fg-muted);
		white-space: nowrap;
		overflow: hidden;
		text-overflow: ellipsis;
	}
	.bn-cell-sub em {
		font-style: normal;
	}
	.bn-drawer-burn {
		display: flex;
		flex-direction: column;
		gap: 4px;
	}
	.bn-drawer-burn-track {
		height: 4px;
		background: rgba(var(--tint-rgb), 0.08);
		border-radius: 999px;
		overflow: hidden;
	}
	.bn-drawer-burn-fill {
		height: 100%;
		background: linear-gradient(90deg, var(--copper-500), var(--copper-400));
		border-radius: 999px;
	}

	/* Collapsible groups */
	.bn-group {
		border: 1px solid rgba(var(--tint-rgb), 0.06);
		border-radius: var(--radius-md);
		background: rgba(var(--tint-rgb), 0.02);
	}
	.bn-group-head {
		display: flex;
		justify-content: space-between;
		align-items: center;
		padding: 10px 14px;
	}
	.bn-group-title {
		font-family: var(--font-sans);
		font-size: 11px;
		font-weight: 700;
		letter-spacing: var(--track-allcaps);
		text-transform: uppercase;
		color: var(--fg-1);
	}
	.bn-group-count {
		font-family: var(--font-mono);
		font-size: 9px;
		color: var(--fg-muted);
		margin-left: 4px;
		font-weight: 500;
	}
	.bn-group-toggle {
		background: transparent;
		border: 0;
		color: var(--fg-muted);
		cursor: pointer;
		font-size: 11px;
		padding: 4px;
	}
	.bn-group-toggle:hover {
		color: var(--fg-1);
	}
	.bn-group-body {
		padding: 4px 14px 12px;
		display: flex;
		flex-direction: column;
		gap: 6px;
	}
	.bn-row {
		display: grid;
		grid-template-columns: 96px 1fr;
		gap: 12px;
		font-family: var(--font-sans);
		font-size: 12px;
		align-items: baseline;
	}
	.bn-row-stack {
		grid-template-columns: 1fr;
	}
	.bn-row-label {
		color: var(--fg-3);
		font-size: 11px;
		font-weight: 500;
	}
	.bn-row.is-gone .bn-row-val {
		color: var(--fg-3);
	}
	.bn-star {
		color: var(--fg-accent);
	}
	.bn-sr {
		position: absolute;
		width: 1px;
		height: 1px;
		margin: -1px;
		padding: 0;
		overflow: hidden;
		clip-path: inset(50%);
		white-space: nowrap;
		border: 0;
	}
	.bn-row-val {
		color: var(--fg-1);
		min-width: 0;
		overflow-wrap: anywhere;
	}
	.bn-row-tags {
		display: flex;
		flex-wrap: wrap;
		gap: 4px;
	}
	.bn-row-rating {
		display: inline-flex;
		gap: 1px;
		color: var(--fg-accent);
	}
	.bn-row-rating :global(svg) {
		color: var(--fg-muted);
	}
	.bn-row-notes {
		white-space: pre-wrap;
		line-height: 1.45;
		padding: 8px 0 0;
	}
	.bn-link {
		color: var(--fg-accent);
		text-decoration: none;
	}
	.bn-link:hover {
		text-decoration: underline;
	}

	.bn-shotrows {
		display: flex;
		flex-direction: column;
		gap: 4px;
	}
	.bn-shotrow {
		display: grid;
		grid-template-columns: auto 1fr auto;
		gap: 12px;
		align-items: center;
		padding: 6px 0;
		font-family: var(--font-sans);
		font-size: 11px;
		border-top: 1px solid rgba(var(--tint-rgb), 0.05);
		/* Row is a button now (tap-through to History) — keep the flat
		   list look, gain focus/hover affordances. */
		background: transparent;
		border-left: 0;
		border-right: 0;
		border-bottom: 0;
		width: 100%;
		text-align: left;
		cursor: pointer;
		color: inherit;
		border-radius: var(--radius-sm);
		transition: background var(--dur-1) var(--ease);
	}
	.bn-shotrow:hover {
		background: rgba(var(--tint-rgb), 0.06);
	}
	.bn-shotrow:first-child {
		border-top: 0;
	}
	.bn-shotrow-meta {
		display: flex;
		flex-direction: column;
		gap: 1px;
		min-width: 0;
	}
	.bn-shotrow-dial {
		color: var(--fg-3);
		font-size: 10px;
		white-space: nowrap;
		overflow: hidden;
		text-overflow: ellipsis;
	}
	.bn-shotrow-note {
		color: rgba(var(--tint-rgb), 0.65);
		font-size: 10px;
		font-style: italic;
		white-space: nowrap;
		overflow: hidden;
		text-overflow: ellipsis;
	}
	.bn-shots-all {
		margin-top: 6px;
		background: transparent;
		border: 1px solid rgba(var(--tint-rgb), 0.2);
		border-radius: var(--radius-sm);
		padding: 4px 10px;
		font-family: var(--font-sans);
		font-size: 10.5px;
		font-weight: 600;
		color: var(--fg-1);
		cursor: pointer;
		transition: background var(--dur-1) var(--ease);
	}
	.bn-shots-all:hover {
		background: rgba(var(--tint-rgb), 0.08);
	}
	.bn-shotrow-time {
		font-family: var(--font-mono);
		color: var(--fg-3);
		font-variant-numeric: tabular-nums;
	}
	.bn-shotrow-profile {
		color: var(--fg-1);
		font-weight: 500;
	}
	.bn-shotrow-rating {
		display: inline-flex;
		gap: 1px;
		color: var(--fg-accent);
		font-size: 10px;
	}
	.bn-shotrow-rating :global(svg) {
		color: var(--fg-muted);
	}

	/* Footer */
	.bn-drawer-foot {
		display: flex;
		gap: 8px;
		flex-wrap: wrap;
		padding-top: 6px;
	}
	.bn-foot-btn {
		display: inline-flex;
		align-items: center;
		gap: 6px;
		background: rgba(var(--tint-rgb), 0.06);
		border: 1px solid rgba(var(--tint-rgb), 0.1);
		color: var(--fg-1);
		font-family: var(--font-sans);
		font-size: 12px;
		font-weight: 500;
		padding: 8px 14px;
		border-radius: var(--radius-pill);
		cursor: pointer;
		transition: all var(--dur-1) var(--ease);
	}
	.bn-foot-btn:hover {
		background: rgba(var(--tint-rgb), 0.1);
	}
	.bn-foot-btn-primary {
		background: var(--copper-500);
		color: var(--fg-on-accent);
		font-weight: 600;
		border-color: transparent;
		margin-left: auto;
	}
	.bn-foot-btn-primary:hover {
		background: var(--copper-600);
	}
	.bn-foot-btn-danger:hover {
		color: var(--danger);
		border-color: rgba(var(--danger-rgb), 0.4);
		background: rgba(var(--danger-rgb), 0.08);
	}
</style>
