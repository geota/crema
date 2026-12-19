<script lang="ts">
	/**
	 * `DoseGrindStepper` — the combined Dose | Grind card, ported from the
	 * design's `DoseGrindStepper` in `quick-controls-v2.jsx`. The split-pill
	 * label is the toggle; one stepper edits whichever side is active.
	 */
	import type { BrewParamState } from './brew-params.svelte';
	import { quickControlBounds } from '#lib/core/bounds.js';
	import QuickSplitLabel from './QuickSplitLabel.svelte';
	import QuickStepper from './QuickStepper.svelte';
	import QuickChipRow from './QuickChipRow.svelte';
	import FollowedGrind from './FollowedGrind.svelte';
	import { phoneLayout } from '#lib/shell/phone.svelte.js';
	import { getSettingsStore, formatWeight } from '#lib/settings/index.js';
	import GrindMarker from '#lib/components/grinders/GrindMarker.svelte';
	import { grindChips, grindInputMode, grindNumber, grindText } from '#lib/bean/grinder.js';
	import type { GrindView } from '#lib/brew/grind-view.js';
	import { getBrewGrind } from '#lib/brew/grind-session.svelte.js';
	import type { DoseAction, DoseStepperView } from '#lib/brew/dose-brew.js';

	let {
		params,
		grind = null,
		dose = null,
		onDoseAction
	}: {
		params: BrewParamState;
		/**
		 * The dose scale's extras on the Dose side (#666, the DoseStates
		 * board): the badge, the line under the stepper (with the live weight
		 * while weighing; the value stays the dose ± steps from), and an action (Pause / Resume following, the one-scale
		 * "Use 18.3 g as dose", "Use ‹name› as cup scale"). Null: today's card.
		 */
		dose?: DoseStepperView | null;
		onDoseAction?: (kind: DoseAction) => void;
		/**
		 * The active grinder's scale and the unsaved-grind marker (#488). With
		 * none, today's 0–20 range from the core's table.
		 */
		grind?: GrindView | null;
	} = $props();
	/** The steppers' ranges, from the core's table (F8). */
	const b = quickControlBounds();

	const p = $derived(params.current);
	const prefs = $derived(getSettingsStore().current);
	/**
	 * Whether the live dose differs from the active profile / brew-default
	 * seed — drives the italics + copper tint on the value, and the tooltip
	 * ("Overriding default 18 g") on hover. Grind has no profile-side
	 * default (it lives only as a log field, not on the upload payload),
	 * so the indicator is dose-only.
	 */
	const doseOverridden = $derived(params.isOverridden('dose'));
	const doseSeedLabel = $derived(formatWeight(params.seedOf('dose'), prefs.weightUnit));

	/** The grind stepper's range: the active grinder's scale (#488). */
	const gs = $derived(grind?.scale ?? { min: b.grind.min, max: b.grind.max, step: b.grind.step, unit: '' });
	/**
	 * Brew's grind on the stepper (DESIGN "No grind set is its own state"):
	 * its number, or blank when not set; a grind that isn't a plain number
	 * shows as typed. The first ± from either goes to the core's start.
	 */
	const dial = $derived(grind?.dial ?? null);
	/** Single steps around Brew's grind (the core's chips); none when it isn't set. */
	const chips = $derived(grindChips(gs, grind?.recorded ?? null, phoneLayout.current ? 4 : 5).map((c) => c.value));
	/** A typed value outside the scale is kept as typed, with a warning. */
	const outOfRange = $derived(dial !== null && (dial < gs.min || dial > gs.max));
	/** The dial as a shot records it (`grind_text`): the stepper shows what is recorded. */
	const grindFmt = (v: number): string => grindText(v, gs);
	/** The chip with the bag's saved value gets a copper ring while the grind differs. */
	const ringed = $derived(grind?.marker ? grindNumber(grind.saved) : null);
	const brewGrind = getBrewGrind();
	const setGrind = (v: number): void => brewGrind.setDial(v, gs);
	/**
	 * A typed grind that isn't a plain number ("6 + a tooth") is Brew's grind
	 * as typed (#28, the core's text-grind rule): it shows and records as
	 * text, with no dial and no chips; the first ± goes to the scale's start.
	 */
	const setGrindText = (t: string): void => brewGrind.set(t);
	/** Follow mode (a connected grinder, spec grinder-ble §5): the collar sets the grind. */
	const follow = $derived(grind?.follow ?? null);
	/** An automatic grinder apply's note (GW3): it takes the side slot while shown. */
	const apply = $derived(grind?.apply ?? null);
</script>

{#snippet rangeWarning()}
	<span class="qdg-warn">Outside {gs.min}–{gs.max}</span>
{/snippet}

<div>
	<div class="qdg-label-row">
		<QuickSplitLabel
			options={[
				{ id: 'dose', label: 'Dose' },
				{ id: 'grind', label: 'Grind' }
			]}
			value={p.doseGrindMode}
			onChange={(v) => params.set('doseGrindMode', v as 'dose' | 'grind')}
		/>
		{#if p.doseGrindMode === 'dose' && dose?.badge}
			<span class={['qdg-badge', { 'is-typed': dose.badge === 'Typed' }]}>{dose.badge}</span>
		{/if}
		{#if !follow?.suggest && !follow?.note && !apply}
			{#if p.doseGrindMode === 'grind' && grind?.marker}
				<span class="qcs-sup qdg-marker"><GrindMarker text={grind.marker} title={grind.markerTitle} /></span>
			{/if}
		{:else}
			<span class="qdg-side">
				{#if apply}
					<span class={['qdg-note', { 'qdg-warn': apply.failed }]} role="status" title={apply.message}
						>{apply.message}{apply.pending ? '\u2026' : ''}</span
					>
					{#if apply.onUndo}
						<button type="button" class="qdg-follow-btn" onclick={apply.onUndo}>Undo</button>
					{/if}
				{:else if follow?.suggest}
					{@const s = follow.suggest}
					<button
						type="button"
						class="qdg-follow-btn"
						title="{s.name} is connected"
						onclick={() => follow.onUse(s.grinderId)}>Use {s.name}</button
					>
				{:else if follow?.note}
					<span class="qdg-note">{follow.note}</span>
					{#if follow.canResume}
						<button type="button" class="qdg-follow-btn" onclick={follow.onResume}>Resume</button>
					{/if}
				{/if}
				{#if p.doseGrindMode === 'grind' && grind?.marker}
					<span class="qcs-sup qdg-marker"><GrindMarker text={grind.marker} title={grind.markerTitle} /></span>
				{/if}
			</span>
		{/if}
	</div>
	{#if p.doseGrindMode === 'dose'}
		<QuickStepper
			value={p.dose}
			name="Dose"
			dimension="weight"
			min={b.doseG.min}
			max={b.doseG.max}
			step={b.doseG.step}
			onChange={(v) => params.set('dose', v)}
			overridden={doseOverridden}
			overriddenTooltip="Overriding default {doseSeedLabel}"
		/>
		{#if dose?.line || dose?.action}
			<div class="qdg-dose" data-testid="dose-follow-line">
				{#if dose.line}<span class="qdg-dose-line">{dose.line}</span>{/if}
				{#if dose.action}
					{@const action = dose.action}
					<button type="button" class="qdg-follow-btn" onclick={() => onDoseAction?.(action.kind)}
						>{action.label}</button
					>
				{/if}
			</div>
		{/if}
		<div style="height:8px"></div>
		<QuickChipRow
			options={phoneLayout.current ? [16, 18, 19, 20] : [16, 17, 18, 19, 20]}
			value={p.dose}
			name="Dose"
			dimension="weight"
			onChange={(v) => params.set('dose', v)}
		/>
	{:else if follow?.following}
		<FollowedGrind {follow} unit={gs.unit} />
	{:else}
		<QuickStepper
			value={dial}
			blankStart={grind?.startFromBlank ?? gs.min}
			blankText={dial === null ? (grind?.recorded ?? '') : ''}
			name="Grind"
			unit={gs.unit}
			min={gs.min}
			max={gs.max}
			step={gs.step}
			precision={6}
			clampTyped={false}
			onChange={setGrind}
			fmt={grindFmt}
			parse={grindNumber}
			onText={setGrindText}
			inputmode={grindInputMode(gs)}
			sub={outOfRange ? rangeWarning : undefined}
		/>
		<div style="height:8px"></div>
		<QuickChipRow
			options={chips}
			value={dial ?? Number.NaN}
			name="Grind"
			unit={gs.unit}
			ringed={ringed}
			onChange={setGrind}
			fmt={grindFmt}
		/>
	{/if}
</div>

<style>
	.qdg-label-row {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 8px;
	}
	.qdg-marker {
		display: inline-flex;
	}
	.qdg-side {
		display: inline-flex;
		align-items: center;
		gap: 6px;
		min-width: 0;
	}
	/* Follow mode's notes and buttons sit in the label row, inside its
	   height: small type, no vertical padding. */
	.qdg-note {
		font-size: 11px;
		color: var(--fg-3);
		white-space: nowrap;
		overflow: hidden;
		text-overflow: ellipsis;
	}
	.qdg-follow-btn {
		border: 1px solid rgba(var(--copper-rgb), 0.5);
		border-radius: var(--radius-sm);
		background: transparent;
		color: var(--fg-accent);
		font-size: 11px;
		line-height: 16px;
		padding: 0 6px;
		cursor: pointer;
		white-space: nowrap;
	}
	.qdg-follow-btn:hover {
		background: rgba(var(--copper-rgb), 0.12);
	}
	.qdg-badge {
		padding: 1px 6px;
		border-radius: 999px;
		background: rgba(var(--copper-rgb), 0.16);
		color: var(--fg-accent);
		font-size: 10px;
		font-weight: 700;
		letter-spacing: var(--track-allcaps);
		text-transform: uppercase;
	}
	.qdg-badge.is-typed {
		background: rgba(var(--tint-rgb), 0.08);
		color: var(--fg-3);
	}
	.qdg-dose {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 4px 8px;
		margin-top: 6px;
	}
	.qdg-dose-line {
		font-size: 11px;
		color: var(--fg-3);
	}
	.qdg-warn {
		color: var(--warning, #d9a54a);
	}
</style>
