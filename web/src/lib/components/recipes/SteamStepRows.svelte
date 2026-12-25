<script lang="ts">
	/**
	 * `SteamStepRows` — a Steam step's rows in its sheet (#856, design sections
	 * 1 to 5): by milk (grams, milk type, finish and jug, its time worked out
	 * from the calibration) or for a time. While the milk can't set the time,
	 * the step's own seconds do, and the row says why. With a milk probe that
	 * stops steam (#857) the finish is measured and the time is its backstop.
	 */
	import CaretRightIcon from 'phosphor-svelte/lib/CaretRightIcon';
	import { recipeEditorBounds } from '#lib/core/bounds.js';
	import type { Container, StepField, SteamStepTime } from '#lib/core/crema-core.js';
	import StSegment from '#lib/components/settings/StSegment.svelte';
	import StSelect from '#lib/components/settings/StSelect.svelte';
	import StStepper from '#lib/components/settings/StStepper.svelte';
	import { getSettingsStore } from '#lib/settings/index.js';
	import { flowText, milkName, secondsText, stepReason, timedByMilk, type SteamStepDetail } from '#lib/steam/copy.js';
	import { jugSub } from '#lib/steam/jug.js';
	import { steamStepOptions } from '#lib/steam/step-options.js';
	import BetaChip from '#lib/components/shared/BetaChip.svelte';
	import { probeName } from '#lib/steam/probe.js';
	import { getMilkProbeStore } from '#lib/steam/probe.svelte.js';
	import { getSteamMilkStore } from '#lib/steam/store.svelte.js';

	let {
		d,
		time,
		jugs,
		readOnly,
		onField,
		onChooseJug
	}: {
		d: SteamStepDetail;
		/** What it would steam for on this DE1, when known. */
		time: SteamStepTime | null;
		jugs: readonly Container[];
		readOnly: boolean;
		onField: (field: StepField) => void;
		onChooseJug: () => void;
	} = $props();

	const { milks: offered, newMilkG } = steamStepOptions();
	const steam = getSteamMilkStore();
	// The core's recipe editor table (#1240), as Android's.
	const rb = recipeEditorBounds();
	const prefs = $derived(getSettingsStore().current);
	const byMilk = $derived(d.milkG != null);
	const milk = $derived(d.milk ?? offered[0].id);
	/** A milk from a newer Crema stays in the list as it is. */
	const milks = $derived([...offered, ...(offered.some((m) => m.id === milk) ? [] : [{ id: milk, name: milk }])].map((m) => ({ value: m.id, label: m.name })));
	const jug = $derived(jugs.find((j) => j.id === d.vesselId));
	const worked = $derived(time !== null && timedByMilk(time) ? time : null);
	const reason = $derived(byMilk && time ? stepReason(d, time, jug?.name ?? null, steam.view?.flowMlS, prefs.weightUnit) : null);
	const probe = getMilkProbeStore();
	const measured = $derived(probe.allowed ? probe.view : null);
	/** The timer behind the probe, seconds. */
	const backstopS = $derived(measured ? (time?.backstopS ?? null) : null);
	const machineS = $derived(time?.seconds ?? prefs.qcSteamTimeS);
	const machineC = $derived(prefs.qcSteamTempC);
</script>

<div class="ss-row">
	<span class="ss-l">How long</span>
	<StSegment
		value={byMilk ? 'milk' : 'time'}
		options={[
			{ value: 'milk', label: 'By milk' },
			{ value: 'time', label: 'For a time' }
		]}
		onChange={(how) => onField({ type: 'milkG', content: { g: how === 'milk' ? newMilkG : undefined } })}
	/>
</div>
{#if d.milkG != null}
	<div class="ss-row">
		<span class="ss-l">Milk</span>
		<StStepper value={d.milkG} unit="g" step={rb.milkG.step} min={rb.milkG.min} max={rb.milkG.max} onCommit={(g) => onField({ type: 'milkG', content: { g } })} label="Milk" labelHidden />
	</div>
	<div class="ss-row">
		<span class="ss-l">Milk type</span>
		<StSelect value={milk} options={milks} onChange={(m) => onField({ type: 'milk', content: { milk: m } })} />
	</div>
	<div class="ss-row">
		<span class="ss-l">Finish</span>
		{#if !measured}<span class="about">≈</span>{/if}
		<StStepper value={d.finishC ?? d.milkFinishC} unit="°C" step={rb.finishC.step} min={rb.finishC.min} max={rb.finishC.max} onCommit={(c) => onField({ type: 'finishC', content: { c } })} label="Finish" labelHidden />
		{#if d.finishC != null}<button class="ss-clear" onclick={() => onField({ type: 'finishC', content: {} })}>{milkName(milk)}’s {d.milkFinishC} °C</button>{/if}
		{#if measured}<span class="src long measured">Measured by {probeName(measured.source)} <BetaChip label="Alpha" small /></span>
		{:else}<span class="src long">{d.finishC == null ? `${milkName(milk)}’s. ` : ''}Estimated, not measured</span>{/if}
	</div>
	<div class="ss-row">
		<span class="ss-l">Jug</span>
		<button type="button" class="pick" disabled={readOnly} onclick={onChooseJug} aria-label={`Jug: ${jug?.name ?? 'Any jug'}. Choose another`} data-testid="recipe-step-jug">
			<span class="pick-tx"><span class="pick-nm">{jug?.name ?? 'Any jug'}</span><span class="src">{jugSub(jug, prefs.weightUnit)}</span></span>
			{#if !readOnly}<CaretRightIcon aria-hidden="true" />{/if}
		</button>
	</div>
{/if}
<div class="ss-row">
	<span class="ss-l">{backstopS === null ? 'Steam time' : 'Backstop'}</span>
	{#if worked && backstopS !== null}
		<span class="ro">{secondsText(backstopS)}</span>
		<span class="src long">The timer, if the probe doesn’t stop it first</span>
	{:else if worked}
		<span class="ro">≈ {secondsText(worked.seconds ?? 0)}</span>
		<span class="src long">From your calibration at {flowText(steam.view?.flowMlS)}</span>
	{:else}
		<StStepper value={d.steamS ?? machineS} unit="s" step={rb.steamS.step} min={rb.steamS.min} max={rb.steamS.max} onCommit={(s) => onField({ type: 'steamS', content: { s } })} label="Steam time" labelHidden />
		{#if d.steamS != null}<button class="ss-clear" onclick={() => onField({ type: 'steamS', content: {} })}>Machine’s</button>{:else}<span class="src">Machine’s</span>{/if}
		{#if !byMilk}<span class="src long">Up to 120 s</span>{/if}
	{/if}
	{#if reason}
		<p class={['why', { warn: reason.tone === 'warn' }]}>
			{reason.text}{#if reason.calibrate}{' '}<button type="button" class="sm-link" onclick={steam.openSheet}>Calibrate</button>{/if}
		</p>
	{/if}
</div>
<div class="ss-row">
	<span class="ss-l">Steam heater</span>
	<StStepper value={d.steamTempC ?? machineC} unit="°C" step={rb.steamTempC.step} min={rb.steamTempC.min} max={rb.steamTempC.max} onCommit={(c) => onField({ type: 'steamTempC', content: { c } })} label="Steam heater" labelHidden />
	{#if d.steamTempC != null}<button class="ss-clear" onclick={() => onField({ type: 'steamTempC', content: {} })}>Machine’s</button>{:else}<span class="src">Machine’s</span>{/if}
</div>

<style>
	.measured {
		display: inline-flex;
		align-items: center;
		gap: 6px;
	}
	.ss-row {
		display: flex;
		align-items: center;
		gap: 10px;
		flex-wrap: wrap;
	}
	.ss-l {
		width: 116px;
		flex: none;
		color: var(--fg-2);
		font-size: 13px;
	}
	.ss-clear {
		background: transparent;
		border: 0;
		color: var(--fg-3);
		font-size: 12px;
		text-decoration: underline;
		cursor: pointer;
	}
	.pick {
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
	.pick:disabled {
		cursor: default;
		opacity: 0.7;
	}
	.pick-tx {
		flex: 1;
		min-width: 0;
		display: flex;
		flex-direction: column;
	}
	.pick-nm {
		font-weight: 500;
	}
	.src {
		font-size: 12px;
		color: var(--fg-3);
	}
	.about {
		margin-right: -4px;
		color: var(--fg-2);
		font-family: var(--font-mono);
	}
	.ro {
		font: 500 15px var(--font-mono);
		color: var(--fg-1);
	}
	.why {
		flex: 1 0 100%;
		margin: 0;
		padding-left: 126px;
		box-sizing: border-box;
		font-size: 13px;
		line-height: 1.45;
		color: var(--fg-2);
	}
	.why.warn {
		color: var(--warning);
	}
	@media (max-width: 560px) {
		.src.long {
			flex: 1 0 100%;
			padding-left: 126px;
			margin-top: -6px;
		}
	}
</style>
