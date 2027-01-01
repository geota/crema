<script lang="ts">
	/**
	 * `BehindLabel` — which earlier shot is behind the graph, above it, and the
	 * choice it opens (shot-insight spec, part B). The choice is the setting
	 * "Behind the graph" itself, the one in Settings.
	 */
	import CaretDownIcon from 'phosphor-svelte/lib/CaretDownIcon';
	import TargetIcon from 'phosphor-svelte/lib/TargetIcon';
	import { GraphBehind, type BehindLabel, type BehindLabelInput, type BehindShot } from '#lib/core/crema-core.js';
	import { getSettingsStore } from '#lib/settings/index.js';
	import { phoneLayout } from '#lib/shell/phone.svelte.js';
	import PhoneSheet from '#lib/shell/PhoneSheet.svelte';
	import { behindLabel } from '#lib/wasm/de1_wasm.js';

	let { shot }: { shot: BehindShot } = $props();

	const settings = getSettingsStore();
	const OPTIONS: readonly { id: GraphBehind; label: string; sub?: string }[] = [
		{ id: GraphBehind.Marked, label: 'Shot to match', sub: 'The one you marked for this coffee and profile' },
		{ id: GraphBehind.Last, label: 'Last shot', sub: 'With this coffee and profile' },
		{ id: GraphBehind.Off, label: 'Nothing' }
	];

	let open = $state(false);
	/** The label names the day, and Brew stays open overnight. */
	let nowMs = $state(Date.now());
	$effect(() => {
		const timer = setInterval(() => (nowMs = Date.now()), 60_000);
		return () => clearInterval(timer);
	});

	const words = $derived.by(() => {
		const input: BehindLabelInput = {
			nowMs,
			tzOffsetMin: -new Date(nowMs).getTimezoneOffset(),
			shotTzOffsetMin: -new Date(shot.completedAt).getTimezoneOffset(),
			weightUnit: settings.current.weightUnit
		};
		return JSON.parse(behindLabel(JSON.stringify({ ...shot, points: [] }), JSON.stringify(input))) as BehindLabel;
	});

	function pick(id: GraphBehind): void {
		open = false;
		settings.set('graphBehind', id);
	}
</script>

<button
	type="button"
	class="behind"
	aria-haspopup="dialog"
	aria-label={`Behind the graph: ${words.long}. Change it`}
	onclick={() => (open = true)}
>
	<TargetIcon class="behind-mark" aria-hidden="true" />
	<span class="behind-text">
		{#if phoneLayout.current}<b>{words.short}</b>{:else}Behind: <b>{words.long}</b>{/if}
	</span>
	<CaretDownIcon aria-hidden="true" />
</button>

<PhoneSheet {open} onClose={() => (open = false)} title="Behind the graph" dialog={!phoneLayout.current}>
	<ul class="behind-options">
		{#each OPTIONS as o (o.id)}
			{@const on = o.id === settings.current.graphBehind}
			<li>
				<button type="button" class="behind-option" aria-pressed={on} onclick={() => pick(o.id)}>
					<span class={['behind-radio', { 'is-on': on }]} aria-hidden="true"></span>
					<span>
						{o.label}
						{#if o.sub}<span class="behind-sub">{o.sub}</span>{/if}
					</span>
				</button>
			</li>
		{/each}
	</ul>
</PhoneSheet>

<style>
	.behind {
		display: inline-flex;
		align-items: center;
		gap: 7px;
		max-width: 100%;
		min-height: 32px;
		padding: 0 12px;
		border: 1px solid rgba(var(--tint-rgb), 0.14);
		border-radius: var(--radius-pill);
		background: transparent;
		color: var(--fg-3);
		font: 400 12.5px var(--font-sans);
		cursor: pointer;
	}
	.behind:focus-visible,
	.behind-option:focus-visible {
		outline: none;
		box-shadow: var(--shadow-focus);
	}
	.behind :global(svg) {
		flex: none;
		font-size: 12px;
	}
	.behind :global(.behind-mark) {
		font-size: 16px;
		color: var(--fg-accent);
	}
	.behind-text {
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.behind-text b {
		font-weight: 500;
		color: var(--fg-1);
	}
	.behind-options {
		margin: 0;
		padding: 0;
		list-style: none;
	}
	.behind-options li + li {
		border-top: 1px solid rgba(var(--tint-rgb), 0.08);
	}
	.behind-option {
		display: flex;
		align-items: flex-start;
		gap: 12px;
		width: 100%;
		min-height: 48px;
		padding: 12px 0;
		border: 0;
		background: transparent;
		color: var(--fg-1);
		font: 400 15px/1.35 var(--font-sans);
		text-align: left;
		cursor: pointer;
	}
	.behind-radio {
		flex: none;
		width: 20px;
		height: 20px;
		border: 2px solid var(--fg-3);
		border-radius: 50%;
	}
	.behind-radio.is-on {
		border: 6px solid var(--copper-500);
	}
	.behind-sub {
		display: block;
		font-size: 13px;
		color: var(--fg-3);
	}
</style>
