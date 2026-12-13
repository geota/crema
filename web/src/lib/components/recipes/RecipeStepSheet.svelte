<script lang="ts">
	/**
	 * One step's sheet in the one editor (recipes-unified §6.2). A hand step
	 * shows Kind, Say, Target (Add or Total, grams), Time, Ends and More; a
	 * Shot its profile, dose, yield and temperature; Hot water its amount and
	 * temperature. Steam waits for release 2 and a step from a newer Crema
	 * can only move or be removed, so both read only. Every change is one
	 * `recipe_edit` op, applied to the draft at once (nothing saves here).
	 */
	import XIcon from 'phosphor-svelte/lib/XIcon';
	import type { StepField, StepView } from '#lib/core/crema-core.js';
	import { ManualKind, StepAdvance, TargetMode, WaterMode } from '#lib/core/crema-core.js';
	import StStepper from '#lib/components/settings/StStepper.svelte';
	import StSegment from '#lib/components/settings/StSegment.svelte';
	import StSelect from '#lib/components/settings/StSelect.svelte';
	import StToggle from '#lib/components/settings/StToggle.svelte';
	import { stepIcon } from './step-glyph.js';

	let {
		step,
		profiles,
		onField,
		onLabel,
		onClose
	}: {
		/** The step as the current draft's view draws it. */
		step: StepView;
		/** The profiles a Shot can pin. */
		profiles: { id: string; name: string }[];
		onField: (field: StepField) => void;
		onLabel: (label: string | undefined) => void;
		onClose: () => void;
	} = $props();

	const Icon = $derived(stepIcon(step.kind));
	const detail = $derived(step.detail);

	const KIND_LABELS: Record<ManualKind, string> = {
		[ManualKind.Bloom]: 'Bloom',
		[ManualKind.Pour]: 'Pour',
		[ManualKind.Add]: 'Add',
		[ManualKind.Wait]: 'Wait',
		[ManualKind.Steep]: 'Steep',
		[ManualKind.Stir]: 'Stir',
		[ManualKind.Press]: 'Press',
		[ManualKind.Drawdown]: 'Drawdown',
		[ManualKind.Instruction]: 'Instruction'
	};
	const kindOptions = Object.values(ManualKind).map((k) => ({ value: k, label: KIND_LABELS[k] }));

	/** Commit a text field: blank clears it. */
	function text(e: Event): string | undefined {
		const v = (e.currentTarget as HTMLInputElement | HTMLTextAreaElement).value.trim();
		return v === '' ? undefined : v;
	}

	function onKey(e: KeyboardEvent): void {
		if (e.key === 'Escape') {
			e.preventDefault();
			onClose();
		}
	}
</script>

<svelte:window onkeydown={onKey} />

<div class="ss-scrim" onclick={onClose} onkeydown={onKey} role="button" tabindex="-1" aria-label="Close step"></div>
<div class="ss" role="dialog" aria-modal="true" aria-labelledby="ss-title" tabindex="-1" data-testid="recipe-step-sheet">
	<header class="ss-head">
		<span class="ss-tile"><Icon aria-hidden="true" /><span class="ss-n">{step.number}</span></span>
		<h3 id="ss-title" class="ss-title">{step.label}</h3>
		<button class="ss-x" onclick={onClose} aria-label="Done"><XIcon aria-hidden="true" /></button>
	</header>
	<div class="ss-body">
		{#if !detail}
			<p class="ss-note">Made on a newer Crema. It stays in the recipe as it is: you can move it or remove it.</p>
		{:else}
			<label class="ss-row">
				<span class="ss-l">Say</span>
				<input
					class="ss-in"
					value={step.labelIsDefault ? '' : step.label}
					placeholder={step.label}
					onchange={(e) => onLabel(text(e))}
					data-testid="step-label"
				/>
			</label>
			{#if detail.type === 'hand'}
				{@const d = detail.content}
				<div class="ss-row">
					<span class="ss-l">Kind</span>
					<StSelect value={d.kind} options={kindOptions} onChange={(k) => onField({ type: 'handKind', content: { kind: k as ManualKind } })} />
				</div>
				<div class="ss-row">
					<span class="ss-l">Target</span>
					<StSegment
						value={d.target?.mode ?? 'none'}
						options={[
							{ value: 'none', label: 'None' },
							{ value: TargetMode.Add, label: 'Add' },
							{ value: TargetMode.Total, label: 'Total' }
						]}
						onChange={(m) =>
							onField({
								type: 'target',
								content: { target: m === 'none' ? undefined : { mode: m as TargetMode, g: d.target?.g ?? 50, on: d.target?.on } }
							})}
					/>
					{#if d.target}
						{@const t = d.target}
						<StStepper value={t.g} unit="g" min={1} max={2000} onCommit={(g) => onField({ type: 'target', content: { target: { ...t, g } } })} label="Target grams" />
					{/if}
				</div>
				<div class="ss-row">
					<span class="ss-l">Time</span>
					<StStepper value={d.durationS ?? 0} unit="s" step={5} min={0} max={3600} onCommit={(s) => onField({ type: 'durationS', content: { s: s > 0 ? s : undefined } })} label="Seconds" />
				</div>
				<div class="ss-row">
					<span class="ss-l">Ends</span>
					<StSegment
						value={d.advance}
						options={[
							{ value: StepAdvance.Auto, label: d.target ? 'At the weight' : 'On the timer' },
							{ value: StepAdvance.Manual, label: 'When you tap' }
						]}
						onChange={(a) => onField({ type: 'advance', content: { advance: a as StepAdvance } })}
					/>
				</div>
				<label class="ss-row ss-col">
					<span class="ss-l">More</span>
					<textarea class="ss-in" rows="2" value={step.body ?? ''} placeholder="Words for whoever follows it" onchange={(e) => onField({ type: 'body', content: { text: text(e) } })}></textarea>
				</label>
			{:else if detail.type === 'shot'}
				{@const d = detail.content}
				<div class="ss-row">
					<span class="ss-l">Profile</span>
					<StSelect
						value={d.profileId}
						options={profiles.some((p) => p.id === d.profileId) ? profiles.map((p) => ({ value: p.id, label: p.name })) : [{ value: d.profileId, label: d.profileName }, ...profiles.map((p) => ({ value: p.id, label: p.name }))]}
						onChange={(id) => onField({ type: 'profile', content: { profile: { id, name: profiles.find((p) => p.id === id)?.name ?? '', beanProfile: d.beanProfile } } })}
					/>
				</div>
				<div class="ss-row">
					<span class="ss-l">The bean's profile</span>
					<StToggle on={d.beanProfile} onChange={(on) => onField({ type: 'profile', content: { profile: { id: d.profileId, name: d.profileName, beanProfile: on } } })} label="Use the bag's linked profile" />
				</div>
				<div class="ss-row">
					<span class="ss-l">Dose</span>
					<StStepper value={d.doseG ?? 18} unit="g" step={0.1} decimals={1} min={1} max={40} onCommit={(g) => onField({ type: 'shotDoseG', content: { g } })} label="Dose" />
					{#if d.doseG != null}<button class="ss-clear" onclick={() => onField({ type: 'shotDoseG', content: {} })}>Profile's</button>{/if}
				</div>
				<div class="ss-row">
					<span class="ss-l">Yield</span>
					<StSegment
						value={d.yieldTarget?.mode ?? 'none'}
						options={[
							{ value: 'none', label: "Profile's" },
							{ value: 'grams', label: 'g' },
							{ value: 'ratio', label: '1:x' }
						]}
						onChange={(m) =>
							onField({
								type: 'shotYield',
								content: { yieldTarget: m === 'none' ? undefined : m === 'grams' ? { mode: 'grams', value: 36 } : { mode: 'ratio', value: 2 } }
							})}
					/>
					{#if d.yieldTarget}
						{@const y = d.yieldTarget}
						<StStepper
							value={y.value}
							unit={y.mode === 'grams' ? 'g' : '×'}
							step={y.mode === 'grams' ? 1 : 0.1}
							decimals={y.mode === 'grams' ? 0 : 1}
							min={y.mode === 'grams' ? 1 : 0.5}
							max={y.mode === 'grams' ? 500 : 20}
							onCommit={(value) => onField({ type: 'shotYield', content: { yieldTarget: { mode: y.mode, value } as typeof y } })}
							label="Yield"
						/>
					{/if}
				</div>
				<div class="ss-row">
					<span class="ss-l">Temperature</span>
					<StStepper value={d.tempOffsetC ?? 0} unit="°C ±" step={0.5} decimals={1} min={-10} max={10} onCommit={(c) => onField({ type: 'tempOffsetC', content: { c: c === 0 ? undefined : c } })} label="Offset from the profile" />
				</div>
			{:else if detail.type === 'water'}
				{@const d = detail.content}
				<div class="ss-row">
					<span class="ss-l">Amount</span>
					<StSegment
						value={d.mode}
						options={[
							{ value: WaterMode.Grams, label: 'g' },
							{ value: WaterMode.TimesShot, label: '× the shot' }
						]}
						onChange={(m) => onField({ type: 'waterAmount', content: { mode: m as WaterMode, value: m === WaterMode.Grams ? 100 : 3 } })}
					/>
					<StStepper
						value={d.value}
						unit={d.mode === WaterMode.Grams ? 'g' : '×'}
						step={d.mode === WaterMode.Grams ? 5 : 0.5}
						decimals={d.mode === WaterMode.Grams ? 0 : 1}
						min={d.mode === WaterMode.Grams ? 5 : 0.5}
						max={d.mode === WaterMode.Grams ? 500 : 20}
						onCommit={(value) => onField({ type: 'waterAmount', content: { mode: d.mode, value } })}
						label="Water"
					/>
				</div>
				<div class="ss-row">
					<span class="ss-l">Temperature</span>
					<StStepper value={d.tempC ?? 90} unit="°C" min={40} max={100} onCommit={(c) => onField({ type: 'waterTempC', content: { c } })} label="Water temperature" />
					{#if d.tempC != null}<button class="ss-clear" onclick={() => onField({ type: 'waterTempC', content: {} })}>Machine's</button>{/if}
				</div>
			{:else}
				<p class="ss-note">Steam steps arrive with release 2. This one stays in the recipe as it is.</p>
			{/if}
			<label class="ss-row ss-col">
				<span class="ss-l">Before it</span>
				<input class="ss-in" value={step.prep ?? ''} placeholder="Prep, e.g. Rinse the filter" onchange={(e) => onField({ type: 'prep', content: { text: text(e) } })} />
			</label>
		{/if}
		{#each step.issues as issue (issue.code + issue.text)}
			<p class="ss-issue" data-tier={issue.tier}>{issue.text}</p>
		{/each}
	</div>
</div>

<style>
	.ss-scrim {
		position: fixed;
		inset: 0;
		background: rgba(var(--scrim-rgb, 0, 0, 0), 0.55);
		z-index: 76;
	}
	.ss {
		position: fixed;
		left: 50%;
		bottom: 0;
		transform: translateX(-50%);
		width: min(560px, 100vw);
		max-height: 85dvh;
		background: var(--bg-page);
		border: 1px solid rgba(var(--tint-rgb), 0.14);
		border-radius: var(--radius-lg) var(--radius-lg) 0 0;
		z-index: 77;
		display: flex;
		flex-direction: column;
		box-shadow: var(--shadow-lg);
	}
	.ss-head {
		display: flex;
		align-items: center;
		gap: 12px;
		padding: 16px 18px 8px;
	}
	.ss-tile {
		position: relative;
		display: grid;
		place-items: center;
		width: 36px;
		height: 36px;
		border-radius: var(--radius-sm);
		background: rgba(var(--tint-rgb), 0.08);
		font-size: 18px;
	}
	.ss-n {
		position: absolute;
		right: -4px;
		bottom: -4px;
		font-size: 10px;
		min-width: 14px;
		text-align: center;
		border-radius: 7px;
		background: var(--bg-page);
		border: 1px solid rgba(var(--tint-rgb), 0.2);
	}
	.ss-title {
		flex: 1;
		margin: 0;
		font-size: 17px;
		font-weight: 600;
	}
	.ss-x {
		background: transparent;
		border: 0;
		color: var(--fg-3);
		font-size: 18px;
		cursor: pointer;
		padding: 4px;
	}
	.ss-body {
		overflow-y: auto;
		padding: 4px 18px 22px;
		display: flex;
		flex-direction: column;
		gap: 12px;
	}
	.ss-row {
		display: flex;
		align-items: center;
		gap: 10px;
		flex-wrap: wrap;
	}
	.ss-col {
		flex-direction: column;
		align-items: stretch;
	}
	.ss-l {
		width: 116px;
		flex: none;
		color: var(--fg-2);
		font-size: 13px;
	}
	.ss-in {
		flex: 1;
		min-width: 0;
		font: inherit;
		color: var(--fg-1);
		background: rgba(var(--tint-rgb), 0.05);
		border: 1px solid rgba(var(--tint-rgb), 0.14);
		border-radius: var(--radius-sm);
		padding: 8px 10px;
	}
	.ss-clear {
		background: transparent;
		border: 0;
		color: var(--fg-3);
		font-size: 12px;
		text-decoration: underline;
		cursor: pointer;
	}
	.ss-note {
		margin: 0;
		color: var(--fg-2);
		font-size: 14px;
	}
	.ss-issue {
		margin: 0;
		font-size: 13px;
		color: var(--warning);
	}
	.ss-issue[data-tier='info'] {
		color: var(--fg-3);
	}
	.ss-issue[data-tier='blocksSave'] {
		color: var(--danger);
	}
</style>
