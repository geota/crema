<script lang="ts">
	/**
	 * `PhoneShotRow` — one row of the phone shot log (Android `PhoneShotRow`):
	 * the spark, name and age, bean and grind, a note, then stars and the mono
	 * figures, with a cloud status glyph at the end.
	 */
	import CheckCircleIcon from 'phosphor-svelte/lib/CheckCircleIcon';
	import TargetIcon from 'phosphor-svelte/lib/TargetIcon';
	import PushPinIcon from 'phosphor-svelte/lib/PushPinIcon';
	import CircleIcon from 'phosphor-svelte/lib/CircleIcon';
	import CloudArrowUpIcon from 'phosphor-svelte/lib/CloudArrowUpIcon';
	import CloudCheckIcon from 'phosphor-svelte/lib/CloudCheckIcon';
	import CloudWarningIcon from 'phosphor-svelte/lib/CloudWarningIcon';
	import DeviceMobileIcon from 'phosphor-svelte/lib/DeviceMobileIcon';
	import MethodMark from '#lib/components/brewlog/MethodMark.svelte';
	import RecipeIcon from '#lib/components/recipes/RecipeIcon.svelte';
	import StarRating from '#lib/components/common/StarRating.svelte';
	import { shotTitle } from '#lib/brew/methods.js';
	import {
		grindLabel,
		hasTelemetry,
		isBrewLog,
		isLoggedByHand,
		methodOf,
		peaksOf,
		ratioLabel,
		yieldOf,
		estimatedYieldOf,
		type ShotRow
	} from '#lib/history/index.js';
	import { convertWeight, getSettingsStore } from '#lib/settings/index.js';
	import { relativeAgo } from '#lib/utils/relative-time.js';
	import type { RunRowView } from '#lib/core/crema-core.js';
	import RunRowTitle from './RunRowTitle.svelte';
	import SparkChart from './SparkChart.svelte';

	let {
		shot,
		recipe = null,
		toMatch = false,
		selecting = false,
		picked = false,
		dimmed = false,
		syncPip,
		syncTitle,
		onclick
	}: {
		/** The history row: its summary, no samples. */
		shot: ShotRow;
		/** What the row says about the recipe it came from; null = it came from none. */
		recipe?: RunRowView | null;
		/** The shot to match for its coffee and profile: a target, where a pinned shot has its pin. */
		toMatch?: boolean;
		/** Compare mode: a leading check, and a tap picks the row. */
		selecting?: boolean;
		picked?: boolean;
		/** Compare is full and this row isn't one of the picks. */
		dimmed?: boolean;
		syncPip: 'uploaded' | 'partial' | 'pending' | 'failed' | 'local';
		syncTitle: string;
		onclick: () => void;
	} = $props();

	const settings = getSettingsStore();
	const method = $derived(methodOf(shot));
	/**
	 * A curve to draw, from the row's stored spark (#310 P4w). A recipe's row
	 * wears its recipe's mark there instead, which also leaves its lines the room.
	 */
	const hasCurve = $derived(!recipe && hasTelemetry(shot) && shot.summary.spark != null);
	const beanLine = $derived.by(() => {
		// A run with no shot and no hand brew has nothing else to say here.
		if (recipe?.time != null) return recipe.note ?? '';
		const bean = [shot.bean?.roasterName?.trim(), shot.bean?.name?.trim()].filter(Boolean);
		// The recipe's name has the title's place.
		return [...bean, recipe && shot.profileName?.trim(), grindLabel(shot), recipe?.note].filter(Boolean).join(' · ');
	});
	const note = $derived(
		(shot.metadata.nextPlan?.trim() || shot.metadata.notes?.trim() || '').replace(/\s+/g, ' ')
	);
	/** Filter brews speak water-in where espresso speaks yield. */
	const out = $derived.by(() => {
		const water = method && method !== 'espresso' ? shot.metadata.waterG : null;
		const grams = water != null && water > 0 ? water : yieldOf(shot, peaksOf(shot));
		if (grams == null) {
			// No scale weighed it: the flow estimate, marked as one.
			const est = method && method !== 'espresso' ? null : estimatedYieldOf(shot);
			if (est == null) return '—';
			const m = convertWeight(est, settings.current.weightUnit);
			return `${m.value}${m.unit} est.`;
		}
		const m = convertWeight(grams, settings.current.weightUnit);
		return `${m.value}${m.unit}`;
	});
	const duration = $derived.by(() => {
		const total = Math.round(shot.record.duration / 1000);
		if (total <= 0) return '—';
		if (total < 90) return `${total}s`;
		return `${Math.floor(total / 60)}:${String(total % 60).padStart(2, '0')}`;
	});
	const pipIcon = $derived(
		{
			uploaded: CloudCheckIcon,
			partial: CloudArrowUpIcon,
			pending: CloudArrowUpIcon,
			failed: CloudWarningIcon,
			local: DeviceMobileIcon
		}[syncPip]
	);
</script>

<button
	type="button"
	class={['psr', { 'is-picked': picked, 'is-dimmed': dimmed }]}
	data-scroll-key={shot.id}
	aria-pressed={selecting ? picked : undefined}
	disabled={selecting && dimmed}
	{onclick}
>
	{#if selecting}
		<span class="psr-check" aria-hidden="true">
			{#if picked}<CheckCircleIcon weight="fill" />{:else}<CircleIcon />{/if}
		</span>
	{/if}
	<span class={['psr-spark', { 'is-mark': !hasCurve, 'is-recipe': recipe }]}>
		{#if hasCurve}
			<SparkChart spark={shot.summary.spark} width={58} height={36} />
		{:else if recipe}
			<RecipeIcon icon={recipe.icon} method={recipe.method} size={28} />
		{:else}
			<MethodMark {method} size={16} />
		{/if}
	</span>
	<span class="psr-main">
		<span class="psr-top">
			<span class={['psr-name', { 'has-recipe': recipe, 'has-match': toMatch }]}>
				{#if recipe}<RunRowTitle {recipe} />{:else}<span class="psr-title">{shotTitle(shot)}</span>{/if}{#if isLoggedByHand(shot)}<span class="psr-logged">{' · logged'}</span>{/if}{#if shot.replay}<span class="psr-logged" title="A replay of a capture: never uploaded">{' · replay'}</span>{/if}{#if toMatch}<span class="psr-match" title="Shot to match"
						><TargetIcon aria-label="Shot to match" /></span
					>{:else if shot.pinned}<span class="psr-pin" title="Pinned"
						><PushPinIcon weight="fill" aria-label="Pinned" /></span
					>{/if}
			</span>
			<span class="psr-ago">{relativeAgo(shot.completedAt)}</span>
		</span>
		{#if recipe?.parts}<span class="psr-parts">{recipe.parts}</span>{/if}
		<!-- No bean and no grind: no line, never a lone "—". -->
		{#if beanLine}<span class="psr-bean">{beanLine}</span>{/if}
		{#if note}<span class="psr-note">{note}</span>{/if}
		<span class="psr-foot">
			<span class="psr-stars"><StarRating
				rating={shot.metadata.rating ?? 0}
				size={11}
				emptyColor="rgba(var(--tint-rgb), 0.3)"
			/></span>
			{#if recipe?.time != null}
				<span>{recipe.time}</span>
			{:else}
				<span>{ratioLabel(shot)}</span>
				<span>{out}</span>
				<span>{duration}</span>
			{/if}
		</span>
	</span>
	{#if !isBrewLog(shot)}
		{@const PipIcon = pipIcon}
		<span class={['psr-pip', `is-${syncPip}`]} title={syncTitle} role="img" aria-label={syncTitle}>
			<PipIcon aria-hidden="true" />
		</span>
	{/if}
</button>

<style>
	.psr {
		display: flex;
		align-items: center;
		gap: 12px;
		width: 100%;
		min-height: 64px;
		padding: 9px 6px;
		border: 0;
		border-radius: 12px;
		background: transparent;
		color: var(--fg-1);
		font-family: var(--font-sans);
		text-align: left;
		cursor: pointer;
	}
	.psr:focus-visible {
		outline: none;
		box-shadow: var(--shadow-focus);
	}
	.psr.is-picked {
		background: rgba(var(--copper-rgb), 0.12);
		box-shadow: inset 0 0 0 1.5px var(--copper-500);
	}
	.psr.is-dimmed {
		opacity: 0.4;
		cursor: not-allowed;
	}
	.psr-check {
		flex: none;
		display: inline-flex;
		font-size: 22px;
		color: var(--fg-3);
	}
	.is-picked .psr-check {
		color: var(--copper-500);
	}
	.psr-spark {
		flex: none;
		display: inline-flex;
		align-items: center;
		justify-content: center;
		width: 58px;
		height: 36px;
		overflow: hidden;
		border-radius: 8px;
		background: var(--bg-surface);
	}
	/* No curve to draw: a bare mark, so the name keeps the chart's width. */
	.psr-spark.is-mark {
		width: 20px;
		background: none;
		color: var(--fg-accent);
		opacity: 0.8;
	}
	/* A recipe's icon, on its badge. */
	.psr-spark.is-recipe {
		width: 30px;
		height: 30px;
		border-radius: 10px;
		background: rgba(var(--tint-rgb), 0.045);
		opacity: 1;
	}
	.psr-main {
		flex: 1 1 auto;
		display: flex;
		flex-direction: column;
		gap: 2px;
		min-width: 0;
	}
	.psr-top {
		display: flex;
		align-items: baseline;
		justify-content: space-between;
		gap: 8px;
	}
	.psr-name {
		flex: 1 1 auto;
		min-width: 0;
		overflow: hidden;
		font-size: 14px;
		font-weight: 500;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	/* A long name gives way to the target. */
	.psr-name.has-match {
		display: flex;
		align-items: baseline;
		gap: 4px;
	}
	.has-match .psr-title {
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
	}
	.psr-match {
		flex: none;
		font-size: 14px;
		color: var(--fg-accent);
	}
	.psr-match :global(svg) {
		display: inline;
		vertical-align: -2px;
	}
	.psr-pin {
		margin-left: 4px;
		font-size: 12px;
		color: var(--accent);
	}
	.psr-logged {
		font-weight: 400;
		font-size: 11px;
		color: var(--fg-3);
	}
	.psr-ago {
		flex: none;
		font-family: var(--font-mono);
		font-size: 11px;
		color: var(--fg-3);
	}
	.psr-bean,
	.psr-note {
		overflow: hidden;
		font-size: 12px;
		text-overflow: ellipsis;
		white-space: nowrap;
		color: var(--fg-3);
	}
	.psr-note {
		font-style: italic;
		color: rgba(var(--tint-rgb), 0.65);
	}
	/* The recipe's name gives way to its tags. */
	.psr-name.has-recipe {
		display: flex;
		align-items: baseline;
		gap: 6px;
	}
	.psr-parts {
		overflow: hidden;
		font-family: var(--font-mono);
		font-size: 12px;
		font-variant-numeric: tabular-nums;
		text-overflow: ellipsis;
		white-space: nowrap;
		color: var(--fg-2);
	}
	.psr-foot {
		display: flex;
		align-items: center;
		gap: 10px;
		font-family: var(--font-mono);
		font-size: 11px;
		font-variant-numeric: tabular-nums;
		color: var(--fg-3);
	}
	.psr-stars {
		display: inline-flex;
	}
	.psr-pip {
		flex: none;
		display: inline-flex;
		font-size: 16px;
		color: rgba(var(--tint-rgb), 0.35);
	}
	.psr-pip.is-uploaded {
		color: var(--success);
	}
	.psr-pip.is-partial,
	.psr-pip.is-pending {
		color: #dba764;
	}
	.psr-pip.is-failed {
		color: var(--danger);
	}
</style>
