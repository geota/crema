<script lang="ts">
	/**
	 * One step's sheet in the one editor (recipes-unified §6.2). A hand step
	 * shows Kind, Say, Target (Add or Total, grams), Time, Ends and More; a
	 * Shot its profile, dose, yield and temperature; Hot water its amount and
	 * temperature; Steam its milk and time ([SteamStepRows]). A step from a
	 * newer Crema can only move or be removed. Every change is one
	 * `recipe_edit` op, applied to the draft at once (nothing saves here).
	 *
	 * A Shot's Profile opens the profile chooser in the sheet's place
	 * ([ProfileChooser]), with a back arrow; on a wide screen the sheet widens
	 * for its preview. A Steam step's Jug opens the same way. A read-only recipe's Profile doesn't open it.
	 */
	import { MediaQuery } from 'svelte/reactivity';
	import ArrowLeftIcon from 'phosphor-svelte/lib/ArrowLeftIcon';
	import CheckIcon from 'phosphor-svelte/lib/CheckIcon';
	import CaretRightIcon from 'phosphor-svelte/lib/CaretRightIcon';
	import XIcon from 'phosphor-svelte/lib/XIcon';
	import type { Container, StepField, SteamStepTime, StepView } from '#lib/core/crema-core.js';
	import { ManualKind, StepAdvance, TargetMode, WaterMode } from '#lib/core/crema-core.js';
	import { recipeEditorBounds } from '#lib/core/bounds.js';
	import StStepper from '#lib/components/settings/StStepper.svelte';
	import StSegment from '#lib/components/settings/StSegment.svelte';
	import StSelect from '#lib/components/settings/StSelect.svelte';
	import StToggle from '#lib/components/settings/StToggle.svelte';
	import type { CremaProfile } from '#lib/profiles/index.js';
	import { getSettingsStore } from '#lib/settings/index.js';
	import { profileSubline } from '#lib/profiles/library-view.js';
	import { jugSub } from '#lib/steam/jug.js';
	import ProfileChooser from './ProfileChooser.svelte';
	import SteamStepRows from './SteamStepRows.svelte';
	import { stepIcon } from './step-glyph.js';

	let {
		step,
		profiles,
		jugs = [],
		steamTime = null,
		readOnly = false,
		wide: wideProp,
		onField,
		onLabel,
		onClose
	}: {
		/** The step as the current draft's view draws it. */
		step: StepView;
		/** The profiles a Shot can pin (the library, `store.all`). */
		profiles: readonly CremaProfile[];
		/** The containers a Steam step can name. */
		jugs?: readonly Container[];
		/** What a Steam step would steam for on this DE1, when known. */
		steamTime?: SteamStepTime | null;
		/** The recipe is read only: the Profile doesn't open the chooser. */
		readOnly?: boolean;
		/** Two-pane chooser; defaults to the window being wide (tests set it). */
		wide?: boolean;
		onField: (field: StepField) => void;
		onLabel: (label: string | undefined) => void;
		onClose: () => void;
	} = $props();

	// The core's recipe editor table (#1240), as Android's.
	const rb = recipeEditorBounds();
	const unit = $derived(getSettingsStore().current.weightUnit);
	const Icon = $derived(stepIcon(step.kind));
	const detail = $derived(step.detail);

	/** The profile or jug chooser is open in the sheet's place. */
	let choosing = $state(false);
	const wideQuery = new MediaQuery('(min-width: 960px)', false);
	const wide = $derived(wideProp ?? wideQuery.current);
	const shot = $derived(detail?.type === 'shot' ? detail.content : null);
	const shotProfile = $derived(shot ? profiles.find((p) => p.id === shot.profileId) : undefined);
	const shotProfileSub = $derived(shotProfile ? profileSubline(shotProfile) : 'Not in this library');

	function choose(p: CremaProfile): void {
		if (shot) onField({ type: 'profile', content: { profile: { id: p.id, name: p.name, beanProfile: shot.beanProfile } } });
		choosing = false;
	}

	function chooseJug(id: string | undefined): void {
		onField({ type: 'vesselId', content: { id } });
		choosing = false;
	}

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
		if (e.key === 'Escape' && !e.defaultPrevented) {
			e.preventDefault();
			// Escape backs out of the chooser first, then closes the sheet.
			if (choosing) choosing = false;
			else onClose();
		}
	}
</script>

<svelte:window onkeydown={onKey} />

<div class="ss-scrim" onclick={onClose} onkeydown={onKey} role="button" tabindex="-1" aria-label="Close step"></div>
<div class="ss" class:is-choosing={choosing} class:is-wide={choosing && shot && wide} role="dialog" aria-modal="true" aria-labelledby="ss-title" tabindex="-1" data-testid="recipe-step-sheet">
	{#if choosing && detail?.type === 'steam'}
		{@const jugId = detail.content.vesselId}
		<header class="ss-head">
			<button class="ss-x ss-back" onclick={() => (choosing = false)} aria-label="Back to the step"><ArrowLeftIcon aria-hidden="true" /></button>
			<h3 id="ss-title" class="ss-title"><span class="ss-crumb">Step {step.number} · {step.label}</span>Choose a jug</h3>
			<button class="ss-x" onclick={onClose} aria-label="Done"><XIcon aria-hidden="true" /></button>
		</header>
		<div class="ss-body" data-testid="recipe-step-jugs">
			{#each [undefined, ...jugs] as jug (jug?.id)}
				{@const on = jug ? jug.id === jugId : !jugs.some((j) => j.id === jugId)}
				<button type="button" class="ss-pick ss-jug" aria-pressed={on} onclick={() => chooseJug(jug?.id)}>
					<span class="ss-pick-tx"><span class="ss-pick-nm">{jug?.name ?? 'Any jug'}</span><span class="ss-pick-sub">{jugSub(jug, unit)}</span></span>
					{#if on}<CheckIcon aria-hidden="true" />{/if}
				</button>
			{/each}
		</div>
	{:else if choosing && shot}
		<header class="ss-head">
			<button class="ss-x ss-back" onclick={() => (choosing = false)} aria-label="Back to the step"><ArrowLeftIcon aria-hidden="true" /></button>
			<h3 id="ss-title" class="ss-title"><span class="ss-crumb">Step {step.number} · {step.label}</span>Choose a profile</h3>
			<button class="ss-x" onclick={onClose} aria-label="Done"><XIcon aria-hidden="true" /></button>
		</header>
		<div class="ss-body ss-choose">
			<ProfileChooser {profiles} selectedId={shot.profileId} {wide} onChoose={choose} />
		</div>
	{:else}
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
						<StStepper value={t.g} unit="g" step={rb.pourG.step} min={rb.pourG.min} max={rb.pourG.max} onCommit={(g) => onField({ type: 'target', content: { target: { ...t, g } } })} label="Target grams" />
					{/if}
				</div>
				<div class="ss-row">
					<span class="ss-l">Time</span>
					<StStepper value={d.durationS ?? 0} unit="s" step={rb.waitS.step} min={rb.waitS.min} max={rb.waitS.max} onCommit={(s) => onField({ type: 'durationS', content: { s: s > 0 ? s : undefined } })} label="Seconds" />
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
					<button
						type="button"
						class="ss-pick"
						disabled={readOnly}
						onclick={() => (choosing = true)}
						aria-label={`Profile: ${d.profileName}. Choose another`}
						data-testid="recipe-step-profile"
					>
						<span class="ss-pick-tx"><span class="ss-pick-nm">{d.profileName}</span><span class="ss-pick-sub">{shotProfileSub}</span></span>
						{#if !readOnly}<CaretRightIcon aria-hidden="true" />{/if}
					</button>
				</div>
				<div class="ss-row">
					<span class="ss-l">The bean's profile</span>
					<StToggle on={d.beanProfile} onChange={(on) => onField({ type: 'profile', content: { profile: { id: d.profileId, name: d.profileName, beanProfile: on } } })} label="Use the bag's linked profile" />
				</div>
				<div class="ss-row">
					<span class="ss-l">Dose</span>
					<StStepper value={d.doseG ?? 18} unit="g" step={rb.shotDoseG.step} decimals={1} min={rb.shotDoseG.min} max={rb.shotDoseG.max} onCommit={(g) => onField({ type: 'shotDoseG', content: { g } })} label="Dose" />
					{#if d.doseG != null}<button class="ss-clear" onclick={() => onField({ type: 'shotDoseG', content: {} })}>Profile's</button>{/if}
				</div>
				{#if d.doseG != null && d.doseG > rb.shotDoseG.max}
					<!-- A dose saved above the range is kept; the brew clamps it (#1274). -->
					<p class="ss-issue" data-tier="info" data-testid="ss-dose-runs-as">Runs as {rb.shotDoseG.max} g</p>
				{/if}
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
							step={y.mode === 'grams' ? rb.shotYieldG.step : rb.shotYieldRatio.step}
							decimals={y.mode === 'grams' ? 0 : 1}
							min={y.mode === 'grams' ? rb.shotYieldG.min : rb.shotYieldRatio.min}
							max={y.mode === 'grams' ? rb.shotYieldG.max : rb.shotYieldRatio.max}
							onCommit={(value) => onField({ type: 'shotYield', content: { yieldTarget: { mode: y.mode, value } as typeof y } })}
							label="Yield"
						/>
					{/if}
				</div>
				<div class="ss-row">
					<span class="ss-l">Temperature</span>
					<StStepper value={d.tempOffsetC ?? 0} unit="°C ±" step={rb.shotTempOffsetC.step} decimals={1} min={rb.shotTempOffsetC.min} max={rb.shotTempOffsetC.max} onCommit={(c) => onField({ type: 'tempOffsetC', content: { c: c === 0 ? undefined : c } })} label="Offset from the profile" />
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
						onChange={(m) => onField({ type: 'waterAmount', content: { mode: m as WaterMode, value: m === WaterMode.Grams ? 100 : Math.min(3, d.timesShotMax ?? 3) } })}
					/>
					<StStepper
						value={d.value}
						unit={d.mode === WaterMode.Grams ? 'g' : '×'}
						step={d.mode === WaterMode.Grams ? rb.waterG.step : rb.waterTimesShot.step}
						decimals={d.mode === WaterMode.Grams ? 0 : 1}
						min={d.mode === WaterMode.Grams ? rb.waterG.min : rb.waterTimesShot.min}
						max={d.mode === WaterMode.Grams ? rb.waterG.max : (d.timesShotMax ?? rb.waterTimesShot.max)}
						onCommit={(value) => onField({ type: 'waterAmount', content: { mode: d.mode, value } })}
						label="Water"
					/>
				</div>
				{#if d.runsAs}
					<!-- Past what the machine is sent; the step keeps its value (X68). -->
					<p class="ss-issue" data-tier="info" data-testid="ss-water-runs-as">{d.runsAs}</p>
				{/if}
				<div class="ss-row">
					<span class="ss-l">Temperature</span>
					<StStepper value={d.tempC ?? 90} unit="°C" step={rb.waterTempC.step} min={rb.waterTempC.min} max={rb.waterTempC.max} onCommit={(c) => onField({ type: 'waterTempC', content: { c } })} label="Water temperature" />
					{#if d.tempC != null}<button class="ss-clear" onclick={() => onField({ type: 'waterTempC', content: {} })}>Machine's</button>{/if}
				</div>
			{:else}
				<SteamStepRows d={detail.content} time={steamTime} {jugs} {readOnly} {onField} onChooseJug={() => (choosing = true)} />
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
	{/if}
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
	.ss.is-choosing {
		height: 85dvh;
	}
	.ss.is-wide {
		width: min(920px, 100vw);
	}
	.ss-choose {
		flex: 1;
		min-height: 0;
		overflow: hidden;
	}
	.ss-crumb {
		display: block;
		font-size: 12px;
		font-weight: 500;
		color: var(--fg-3);
	}
	.ss-pick {
		flex: 1;
		min-width: 0;
		display: flex;
		align-items: center;
		gap: 10px;
		padding: 8px 10px;
		font: inherit;
		color: var(--fg-1);
		text-align: left;
		background: rgba(var(--tint-rgb), 0.05);
		border: 1px solid rgba(var(--tint-rgb), 0.14);
		border-radius: var(--radius-sm);
		cursor: pointer;
	}
	.ss-jug {
		flex: none;
	}
	.ss-jug[aria-pressed='true'] {
		background: rgba(var(--copper-rgb), 0.18);
	}
	.ss-pick:disabled {
		cursor: default;
		opacity: 0.7;
	}
	.ss-pick-tx {
		flex: 1;
		min-width: 0;
		display: flex;
		flex-direction: column;
	}
	.ss-pick-nm {
		font-weight: 500;
		white-space: nowrap;
		overflow: hidden;
		text-overflow: ellipsis;
	}
	.ss-pick-sub {
		font-size: 12px;
		color: var(--fg-3);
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
