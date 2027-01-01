<script lang="ts">
	/**
	 * `ShotRow` — one row in the History list, ported from `ShotRow` in
	 * `history-page.jsx`. Time, a tiny sparkline of the stored curve, the
	 * profile name, the ratio + yield metrics and a star rating.
	 */
	import type { ShotRow } from '#lib/history/index.js';
	import {
		grindLabel,
		hasTelemetry,
		isBrewLog,
		isLoggedByHand,
		methodOf,
		ratioLabel,
		peaksOf,
		yieldOf,
		estimatedYieldOf
	} from '#lib/history/index.js';
	import { shotTitle } from '#lib/brew/methods.js';
	import StarRating from '#lib/components/common/StarRating.svelte';
	import MethodMark from '#lib/components/brewlog/MethodMark.svelte';
	import RecipeIcon from '#lib/components/recipes/RecipeIcon.svelte';
	import { getSettingsStore, convertWeight } from '#lib/settings/index.js';
	import type { RunRowView } from '#lib/core/crema-core.js';
	import RunRowTitle from './RunRowTitle.svelte';
	import SparkChart from './SparkChart.svelte';
	import Icon from '#lib/icons/Icon.svelte';
	import TargetIcon from 'phosphor-svelte/lib/TargetIcon';
	import { relativeAgo } from '#lib/utils/relative-time.js';

	let {
		shot,
		recipe = null,
		toMatch = false,
		active = false,
		selectable = false,
		selected = false,
		selectionDisabled = false,
		syncPip = 'local',
		syncTitle,
		stacked = false,
		narrow = false,
		onclick
	}: {
		/** The history row this renders: its summary, no samples. */
		shot: ShotRow;
		/** What the row says about the recipe it came from; null = it came from none. */
		recipe?: RunRowView | null;
		/** The shot to match for its coffee and profile: a target, where a pinned shot has its pin. */
		toMatch?: boolean;
		/** Whether this row is the selected-detail one. */
		active?: boolean;
		/**
		 * Cloud status pip across every enabled destination — `uploaded`
		 * (🟢) when the shot is on all of them, `partial` (◐) when it is
		 * missing from one, `pending` (🟡) when it sits in the retry queue,
		 * `failed` (🔴) when the last attempt errored, `local` (⚪) when no
		 * destination is enabled.
		 */
		syncPip?: 'uploaded' | 'partial' | 'pending' | 'failed' | 'local';
		/** Tooltip naming the destinations, e.g. "On Visualizer · not on Decent". */
		syncTitle?: string;
		/**
		 * When true, the row is in **compare-select mode**: a leading
		 * checkbox replaces the active-row treatment, and clicking toggles
		 * {@link selected} via `onclick` instead of opening a detail view.
		 */
		selectable?: boolean;
		/** Whether the row is currently picked for compare (only meaningful when `selectable`). */
		selected?: boolean;
		/**
		 * When `true` (only checked in select mode), the row is disabled
		 * because the compare cap has been reached and this row is not one
		 * of the already-picked ones. The user can still click an
		 * already-picked row to unselect it.
		 */
		selectionDisabled?: boolean;
		/**
		 * Two lines: the figures and stars under the name. For text too large
		 * for the list's width to fit on one (#423); the list decides, so every
		 * row has the same height.
		 */
		stacked?: boolean;
		/** Too narrow for a recipe's ratio beside its name. */
		narrow?: boolean;
		/** Click handler — selects the shot in normal mode, or toggles its compare-selection in select mode. */
		onclick: () => void;
	} = $props();

	/** Wall-clock time of the shot, `HH:mm`. */
	const timeH = $derived(
		new Date(shot.completedAt).toLocaleTimeString('en-GB', {
			hour: '2-digit',
			minute: '2-digit'
		})
	);

	/**
	 * The row's second line — bean + the grind it was pulled at (issue #16:
	 * "what did I grind last time" is scannable without opening the detail),
	 * ending with the extraction time. Bean-less shots keep the original
	 * "Ns extraction" line.
	 */
	/** Row method — `null` for machine espresso (issue #10). */
	const method = $derived(methodOf(shot));
	/**
	 * A curve to draw, from the row's stored spark (#310 P4w). A recipe's row
	 * wears its recipe's mark there instead, which also leaves its lines the room.
	 */
	const hasCurve = $derived(!recipe && hasTelemetry(shot) && shot.summary.spark != null);
	/** Manually logged (no telemetry, no recipe run) → "logged" tag. */
	const manual = $derived(isLoggedByHand(shot));

	/** "0:27" / "3:05" — mm:ss reads right for both shot and pourover. */
	function fmtTime(ms: number): string {
		const total = Math.round(ms / 1000);
		if (total < 90) return `${total} s`;
		return `${Math.floor(total / 60)}:${String(total % 60).padStart(2, '0')}`;
	}

	const rowBeanLine = $derived.by(() => {
		// A run with no shot and no hand brew has nothing else to say here.
		if (recipe?.time != null) return recipe.note ?? '';
		const parts: string[] = [];
		const b = shot.bean;
		if (b) {
			const name = b.name?.trim();
			const roaster = b.roasterName?.trim();
			if (roaster && name) parts.push(`${roaster} · ${name}`);
			else if (name || roaster) parts.push((name || roaster) as string);
		}
		// The recipe's name has the title's place.
		if (recipe && shot.profileName?.trim()) parts.push(shot.profileName.trim());
		const label = grindLabel(shot);
		if (label) parts.push(label);
		// Manual logs may have no recorded time — omit rather than "0 s".
		if (shot.record.duration > 0) {
			const secs = fmtTime(shot.record.duration);
			// Filter brews aren't extractions in the espresso sense.
			if (parts.length === 0 && !recipe?.note) return `${secs} ${method && method !== 'espresso' ? 'brew' : 'extraction'}`;
			parts.push(secs);
		}
		if (recipe?.note) parts.push(recipe.note);
		return parts.join(' · ');
	});

	/** A relative "ago" label for the shot — shared compact vocabulary (issue 43). */
	const ago = $derived(relativeAgo(shot.completedAt));

	/** The row's stored peaks, from its summary. */
	const peaks = $derived(peaksOf(shot));
	/** Settled yield weight, grams (recorded `yieldOut`, else peak), for the metric. */
	const yieldOut = $derived(yieldOf(shot, peaks));
	/** The yield weight in the chosen weight unit (D1). */
	const settings = getSettingsStore();
	const yieldM = $derived(convertWeight(yieldOut, settings.current.weightUnit));
	/** No scale weighed it: the flow estimate, marked as one. */
	const estimateM = $derived.by(() => {
		const est = estimatedYieldOf(shot, peaks);
		return est == null ? null : convertWeight(est, settings.current.weightUnit);
	});

	/** Star rating (0..5); coerce undefined/null to 0 (unrated). */
	const rating = $derived(shot.metadata.rating ?? 0);

	/**
	 * One glance-able line of text: the forward-looking plan when set
	 * (what to do next time — the most actionable thing a row can say),
	 * else the tasting notes. Empty → the line is omitted entirely so
	 * untouched rows keep today's exact layout.
	 */
	const noteSnippet = $derived.by(() => {
		const text = shot.metadata.nextPlan?.trim() || shot.metadata.notes?.trim() || '';
		return text.replace(/\s+/g, ' ');
	});
</script>

<button
	class="hi-row"
	data-scroll-key={shot.id}
	class:is-active={active && !selectable}
	class:is-selected={selectable && selected}
	class:is-selectmode={selectable}
	class:is-mark={!hasCurve}
	class:is-recipe={recipe != null}
	class:is-stacked={stacked}
	aria-current={active && !selectable ? 'true' : undefined}
	aria-pressed={selectable ? selected : undefined}
	disabled={selectable && selectionDisabled && !selected}
	{onclick}
>
	{#if selectable}
		<div class="hi-row-check" aria-hidden="true">
			<Icon name={selected ? 'check-square' : 'square'} weight="fill" />
		</div>
	{/if}
	<div class="hi-row-time">
		<div class="hi-row-time-h">{timeH}</div>
		<div class="hi-row-time-d">{ago}</div>
	</div>
	<div class="hi-row-spark">
		{#if hasCurve}
			<SparkChart spark={shot.summary.spark} width={96} height={32} />
		{:else if recipe}
			<RecipeIcon icon={recipe.icon} method={recipe.method} size={28} />
		{:else}
			<MethodMark {method} size={16} />
		{/if}
	</div>
	<div class="hi-row-main">
		<div class={['hi-row-name', { 'has-recipe': recipe, 'has-match': toMatch }]}>
			{#if recipe}<RunRowTitle {recipe} />{:else}<span class="hi-row-title">{shotTitle(shot)}</span>{/if}
			{#if manual}<span class="hi-row-logged">· logged</span>{/if}
			{#if shot.replay}<span class="hi-row-logged" title="A replay of a capture: never uploaded">· replay</span>{/if}
			{#if toMatch}<span class="hi-row-match" title="Shot to match"
					><TargetIcon aria-label="Shot to match" /></span
				>{:else if shot.pinned}<span class="hi-row-pin" title="Pinned"
					><Icon cls="ph-fill ph-push-pin" aria-label="Pinned" /></span
				>{/if}
		</div>
		{#if recipe?.parts}<div class="hi-row-parts">{recipe.parts}</div>{/if}
		<div class="hi-row-bean">{rowBeanLine}</div>
		{#if noteSnippet}
			<div class="hi-row-note">{noteSnippet}</div>
		{/if}
	</div>
	<div class="hi-row-metric hi-row-ratio">
		{#if recipe?.time == null && !(recipe && narrow)}
			<div class="hi-row-metric-val">{ratioLabel(shot)}</div>
			<div class="hi-row-metric-l">ratio</div>
		{/if}
	</div>
	<div class="hi-row-metric hi-row-out">
		{#if recipe?.time != null}
			<div class="hi-row-metric-val">{recipe.time}</div>
			<div class="hi-row-metric-l">time</div>
		{:else if method && method !== 'espresso' && (shot.metadata.waterG ?? 0) > 0}
			<div class="hi-row-metric-val">
				{Math.round(shot.metadata.waterG ?? 0)}<em>g</em>
			</div>
			<div class="hi-row-metric-l">water</div>
		{:else}
			{#if estimateM}
				<div class="hi-row-metric-val" title="Estimated from the machine's flow; no scale">
					{estimateM.value}<em>{estimateM.unit}</em>
				</div>
				<div class="hi-row-metric-l">yield est.</div>
			{:else}
				<div class="hi-row-metric-val">
					{yieldM.value}<em>{yieldM.unit}</em>
				</div>
				<div class="hi-row-metric-l">yield</div>
			{/if}
		{/if}
	</div>
	<div class="hi-row-stars" class:is-unrated={rating <= 0}>
			<StarRating rating={rating} />
		</div>
	{#if isBrewLog(shot)}
		<!-- Brew Log rows are local-only (issue #10): no cloud pip, the cell
		     stays so the row grid keeps its columns. -->
		<div class="hi-row-pip hi-pip-none" aria-hidden="true"></div>
	{:else}
	<div
		class="hi-row-pip hi-pip-{syncPip}"
		title={syncTitle ??
			(syncPip === 'uploaded'
				? 'Uploaded'
				: syncPip === 'partial'
					? 'Missing from a destination'
					: syncPip === 'pending'
						? 'Upload pending — will retry'
						: syncPip === 'failed'
							? 'Upload failed — open settings to retry'
							: 'Not uploaded — local only')}
		aria-label="Cloud status: {syncPip}"
	></div>
	{/if}
</button>

<style>
	.hi-row {
		display: grid;
		/* Slot 2 (96 px) holds the SparkChart — the recorded shot's
		   pressure / flow / weight silhouette, the row's at-a-glance hook. */
		grid-template-columns: 60px 96px 1fr auto auto auto 8px;
		gap: 12px;
		align-items: center;
		padding: 10px 12px;
		background: transparent;
		border: 0;
		border-radius: var(--radius-sm);
		cursor: pointer;
		text-align: left;
		color: var(--fg-1);
		transition: background var(--dur-1) var(--ease);
	}
	.hi-row.is-selectmode {
		/* Reserve a slot for the leading checkbox without shifting the rest. */
		grid-template-columns: 22px 60px 96px 1fr auto auto auto 8px;
	}
	/* No curve to draw: a bare mark in a narrow slot, so the name and bean keep
	   the chart's width. */
	.hi-row.is-mark {
		grid-template-columns: 60px 20px 1fr auto auto auto 8px;
	}
	.hi-row.is-mark.is-selectmode {
		grid-template-columns: 22px 60px 20px 1fr auto auto auto 8px;
	}
	.hi-row.is-recipe {
		grid-template-columns: 60px 34px 1fr auto auto auto 8px;
	}
	.hi-row.is-recipe.is-selectmode {
		grid-template-columns: 22px 60px 34px 1fr auto auto auto 8px;
	}
	/* Stacked (#423: large text for the list's width): the figures and stars
	   go on a second line under the name, which beside them would be squeezed
	   to nothing. */
	.hi-row.is-stacked {
		grid-template-columns: auto minmax(0, 1fr) auto auto 8px;
		grid-template-areas:
			'time main main main pip'
			'spark stars ratio yield pip';
		row-gap: 6px;
	}
	.hi-row.is-stacked.is-selectmode {
		grid-template-columns: 22px auto minmax(0, 1fr) auto auto 8px;
		grid-template-areas:
			'check time main main main pip'
			'check spark stars ratio yield pip';
	}
	.is-stacked .hi-row-check {
		grid-area: check;
	}
	.is-stacked .hi-row-time {
		grid-area: time;
	}
	.is-stacked .hi-row-spark {
		grid-area: spark;
		justify-content: flex-start;
	}
	.is-stacked .hi-row-main {
		grid-area: main;
	}
	.is-stacked .hi-row-ratio {
		grid-area: ratio;
	}
	.is-stacked .hi-row-out {
		grid-area: yield;
	}
	.is-stacked .hi-row-stars {
		grid-area: stars;
	}
	.is-stacked .hi-row-pip {
		grid-area: pip;
	}
	.hi-row.is-mark:not(.is-recipe) .hi-row-spark {
		color: var(--fg-accent);
		opacity: 0.8;
	}
	/* A recipe's icon, on its badge. */
	.hi-row.is-recipe .hi-row-spark {
		justify-content: center;
		width: 34px;
		height: 34px;
		border-radius: 10px;
		background: rgba(var(--tint-rgb), 0.045);
	}
	.hi-row:hover:not(:disabled) {
		background: rgba(var(--tint-rgb), 0.04);
	}
	.hi-row.is-active {
		background: rgba(193, 116, 75, 0.1);
		box-shadow: inset 2px 0 0 var(--copper-500);
	}
	.hi-row.is-selected {
		background: rgba(193, 116, 75, 0.14);
		box-shadow: inset 2px 0 0 var(--copper-500);
	}
	.hi-row:disabled {
		opacity: 0.42;
		cursor: not-allowed;
	}
	.hi-row-check {
		display: inline-flex;
		align-items: center;
		justify-content: center;
		color: var(--fg-muted);
		font-size: 18px;
	}
	.hi-row.is-selected .hi-row-check {
		color: var(--fg-accent);
	}
	.hi-row-time {
		display: flex;
		flex-direction: column;
		gap: 2px;
	}
	.hi-row-time-h {
		font-family: var(--font-mono);
		font-variant-numeric: tabular-nums;
		font-size: 12px;
		color: var(--fg-1);
	}
	.hi-row-time-d {
		font-family: var(--font-sans);
		font-size: 10px;
		color: var(--fg-muted);
	}
	.hi-row-spark {
		display: flex;
		align-items: center;
		justify-content: center;
	}
	.hi-row-main {
		display: flex;
		flex-direction: column;
		gap: 2px;
		min-width: 0;
	}
	.hi-row-name {
		font-family: var(--font-sans);
		font-size: 13px;
		font-weight: 500;
		color: var(--fg-1);
		white-space: nowrap;
		overflow: hidden;
		text-overflow: ellipsis;
	}
	/* The recipe's name gives way to its tags. */
	.hi-row-name.has-recipe {
		display: flex;
		align-items: baseline;
		gap: 6px;
	}
	.hi-row-parts {
		font-family: var(--font-mono);
		font-variant-numeric: tabular-nums;
		font-size: 12px;
		color: var(--fg-2);
		white-space: nowrap;
		overflow: hidden;
		text-overflow: ellipsis;
	}
	/* Quiet provenance tag on manually logged brews. */
	/* A long name gives way to the target. */
	.hi-row-name.has-match {
		display: flex;
		align-items: baseline;
		gap: 4px;
	}
	.has-match .hi-row-title {
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
	}
	.hi-row-match {
		flex: none;
		font-size: 14px;
		color: var(--fg-accent);
	}
	.hi-row-match :global(svg) {
		display: inline;
		vertical-align: -2px;
	}
	.hi-row-pin {
		margin-left: 4px;
		font-size: 12px;
		color: var(--accent);
	}
	.hi-row-logged {
		font-weight: 400;
		font-size: 11px;
		color: var(--fg-muted);
	}
	.hi-row-bean {
		font-family: var(--font-sans);
		font-size: 11px;
		color: var(--fg-muted);
		white-space: nowrap;
		overflow: hidden;
		text-overflow: ellipsis;
	}
	.hi-row-note {
		font-family: var(--font-sans);
		font-size: 11px;
		font-style: italic;
		color: rgba(var(--tint-rgb), 0.65);
		white-space: nowrap;
		overflow: hidden;
		text-overflow: ellipsis;
	}
	.hi-row-metric {
		text-align: right;
	}
	.hi-row-metric-val {
		font-family: var(--font-mono);
		font-variant-numeric: tabular-nums;
		font-size: 13px;
		color: var(--fg-1);
	}
	.hi-row-metric-val em {
		font-style: normal;
		font-size: 10px;
		color: var(--fg-muted);
		margin-left: 1px;
	}
	.hi-row-metric-l {
		font-family: var(--font-sans);
		font-size: 9px;
		letter-spacing: var(--track-allcaps);
		text-transform: uppercase;
		color: var(--fg-muted);
	}
	.hi-row-stars {
		font-family: var(--font-sans);
		font-size: 11px;
		color: var(--fg-accent);
		letter-spacing: -1px;
		white-space: nowrap;
	}
	/* An unrated shot still shows five (dim) glyphs, keeping the column rhythm. */
	.hi-row-stars.is-unrated {
		color: var(--fg-muted);
	}

	/* Visualizer sync status pip — a tiny dot at the row's trailing edge. */
	.hi-row-pip {
		width: 6px;
		height: 6px;
		border-radius: 50%;
		justify-self: end;
		background: rgba(var(--tint-rgb), 0.2);
	}
	.hi-pip-none {
		visibility: hidden;
	}
	.hi-pip-uploaded {
		background: var(--success, #2faa5a);
	}
	/* On some enabled destinations but not all — a hollow ring. */
	.hi-pip-partial {
		background: transparent;
		box-shadow: inset 0 0 0 1.5px var(--success, #2faa5a);
	}
	.hi-pip-pending {
		background: var(--warning, #d9a55a);
		animation: hi-pip-pulse 1.6s ease-in-out infinite;
	}
	.hi-pip-failed {
		background: var(--danger, #cc4c4c);
	}
	@keyframes hi-pip-pulse {
		0%, 100% { opacity: 0.45; }
		50% { opacity: 1; }
	}

	.hi-spin {
		animation: hi-spin 1.1s linear infinite;
	}
	@keyframes hi-spin {
		from { transform: rotate(0); }
		to { transform: rotate(360deg); }
	}
</style>
