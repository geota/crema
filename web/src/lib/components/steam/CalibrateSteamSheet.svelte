<script lang="ts">
	/**
	 * `CalibrateSteamSheet` — one steaming the user judged right, saved as a
	 * calibration point (#848, design section 6). Milk fills in from the scale
	 * and Time from the steam the user stops; either can be typed. While it is
	 * open the core keeps the DE1's timer at 120 s. Open while the store holds a
	 * draft; mounted once in the root layout.
	 */
	import { MachineState, SteamCalibrating, SteamMilkStatus } from '#lib/core/crema-core.js';
	import { settingCopy } from '#lib/core/setting-copy.js';
	import PhoneSheet from '#lib/shell/PhoneSheet.svelte';
	import { phoneLayout } from '#lib/shell/phone.svelte.js';
	import StSegment from '#lib/components/settings/StSegment.svelte';
	import { convertWeight, getSettingsStore } from '#lib/settings/index.js';
	import type { CremaApp } from '#lib/state/index.js';
	import { getMachineReadout } from '#lib/state/machine-readout.svelte.js';
	import { finishText, flowText, milkText, secondsText } from '#lib/steam/copy.js';
	import { draftPoint, type SteamCalibrationDraft } from '#lib/steam/draft.js';
	import { jugName } from '#lib/steam/jug.js';
	import { getSteamMilkStore } from '#lib/steam/store.svelte.js';
	import { steamFinishesC } from '#lib/wasm/de1_wasm.js';

	let { app }: { app: CremaApp | null } = $props();

	const steam = getSteamMilkStore();
	const uid = $props.id();
	const prefs = $derived(getSettingsStore().current);
	const unit = $derived(prefs.weightUnit);
	const view = $derived(steam.view);
	const draft = $derived(steam.draft);
	/** Why the core refused the last Save; gone with the next change. */
	let refused = $derived.by<string | null>(() => {
		void draft;
		return null;
	});

	// Steam running now counts up in the Time field until it ends.
	const steaming = $derived(draft != null && view?.running != null);
	let nowMs = $state(0);
	$effect(() => {
		if (!steaming) return;
		nowMs = performance.now();
		const id = window.setInterval(() => (nowMs = performance.now()), 250);
		return () => window.clearInterval(id);
	});
	const liveS = $derived(steaming ? Math.floor((app?.steamSteamingElapsedMs(nowMs) ?? 0) / 1000) : null);

	// Brew's Steam chip and Stop, which this sheet covers (X55): the same
	// requests. None where only the group head does it. Steam waits for a DE1
	// at rest, as the sheet opens over a shot or a recipe too.
	const machine = getMachineReadout();
	const link = $derived(app?.state.current.de1State ?? 'idle');
	const inSteam = $derived(app?.state.current.machineStateName === MachineState.Steam);
	const control = $derived.by<'Steam' | 'Stop' | 'Purge' | null>(() => {
		if (inSteam) return view?.running?.appStop ? (view.running.puffing ? 'Purge' : 'Stop') : null;
		const linked = link !== 'idle' && link !== 'disconnected' && link !== 'failed';
		return linked && machine.appStopsSteam ? 'Steam' : null;
	});

	const jug = $derived(jugName(view?.containerId));
	const milkSub = $derived.by(() => {
		const where = jug ? ` in ${jug}` : '';
		if (draft?.milkTyped === null && view?.status === SteamMilkStatus.Weighing) return `Weighing${where}.`;
		if (draft?.milkTyped === null && draft.milkWeighedG !== null) return `Steady${where}.`;
		return settingCopy('steamCalibrationMilk').sub;
	});
	const milkShown = $derived(draft?.milkTyped ?? (draft?.milkWeighedG == null ? '' : convertWeight(draft.milkWeighedG, unit).value));
	const timeShown = $derived(
		liveS !== null ? String(liveS) : (draft?.timeTyped ?? (draft?.timeSteamedS == null ? '' : String(Math.round(draft.timeSteamedS))))
	);

	/** The point as it would be saved, its time of day left for Save. */
	const point = $derived(draft && !steaming ? draftPoint(draft, view?.flowMlS, unit, 0) : null);
	/** Another amount of milk to show the time for. */
	const exampleG = $derived(
		point && steam.exampleMilkG != null && Math.round(steam.exampleMilkG) !== Math.round(point.milkG) ? steam.exampleMilkG : null
	);

	function change(next: Partial<SteamCalibrationDraft>): void {
		if (steam.draft) steam.draft = { ...steam.draft, ...next };
	}
	async function save(): Promise<void> {
		if (!point) return;
		refused = await steam.addPoint({ ...point, atMs: Date.now() });
		if (refused === null) await steam.closeSheet();
	}
</script>

{#snippet foot()}
	<p class="sf-error" role="alert">{refused ?? ''}</p>
	{#if point}
		<p class="note">
			{milkText(point.milkG, unit)} in {secondsText(point.seconds)} at {flowText(point.flowMlS)}{#if exampleG != null}{#await steam.preview(point, exampleG) then s}{s ==
					null
						? '.'
						: `, so ${milkText(exampleG, unit)} would steam for ${secondsText(s)}.`}{/await}{:else}.{/if}
		</p>
	{:else if view?.calibrating === SteamCalibrating.Set}
		<p class="note">The DE1’s timer is at 120 s while this is open, so it won’t stop first. Your own time comes back after.</p>
	{/if}
	<div class="sf-foot">
		<button type="button" class="sf-btn" onclick={steam.closeSheet}>Cancel</button>
		<button type="button" class="sf-btn is-filled" disabled={!point} onclick={save}>Save</button>
	</div>
{/snippet}

<PhoneSheet open={draft !== null} onClose={steam.closeSheet} title="Calibrate steam" dialog={!phoneLayout.current} {foot}>
	{#if draft}
		<div class="sf-rows">
			<div class="sf-row">
				<div>
					<div class="sf-title">Steam flow</div>
					<div class="sf-sub">What the DE1 is set to now.</div>
				</div>
				<span class="sf-num"><span class="flow">{view?.flowMlS == null ? '—' : view.flowMlS.toFixed(1)}</span>ml/s</span>
			</div>
			<div class="sf-row">
				<div>
					<label class="sf-title" for="{uid}-milk">Milk</label>
					<div class="sf-sub" id="{uid}-milk-sub">{milkSub} Start with it fridge-cold.</div>
				</div>
				<span class="sf-num">
					<input
						id="{uid}-milk"
						type="text"
						inputmode="decimal"
						aria-describedby="{uid}-milk-sub"
						value={milkShown}
						oninput={(e) => change({ milkTyped: e.currentTarget.value })}
					/>{unit}
				</span>
			</div>
			<div class="sf-row">
				<div>
					<label class="sf-title" for="{uid}-time">Time</label>
					<div class="sf-sub" id="{uid}-time-sub">
						{!steaming && draft.timeSteamedS !== null && draft.timeTyped === null
							? 'From the steam you just stopped. Type over it, or steam again.'
							: 'Steam it, and stop when it’s right. Crema counts only while steam flows.'}
					</div>
				</div>
				<span class="sf-num">
					<!-- A new button for each: a press begun on Stop never lands on Purge, with the jug still on, or on Steam. -->
					{#key control}
						{#if control === 'Steam'}
							<button type="button" class="sf-btn go" disabled={link !== 'ready' || !app?.atRest} onclick={() => void app?.requestMachineState(MachineState.Steam)}>Steam</button>
						{:else if control}
							<button type="button" class="sf-btn go" onclick={() => void app?.requestMachineState(MachineState.Idle)}>{control}</button>
						{/if}
					{/key}
					<input
						id="{uid}-time"
						class={{ 'is-live': steaming }}
						type="text"
						inputmode="decimal"
						aria-describedby="{uid}-time-sub"
						readonly={steaming}
						value={timeShown}
						oninput={(e) => change({ timeTyped: e.currentTarget.value })}
					/>s
				</span>
			</div>
			<div class="sf-row is-stacked">
				<div>
					<div class="sf-title">About how hot was it?</div>
					<div class="sf-sub">
						Your guess. Crema doesn’t measure the milk. Too hot to hold is about {finishText(60, prefs.tempUnit).slice(2)}.
					</div>
				</div>
				<StSegment
					label="About how hot was it?"
					value={String(draft.finishC)}
					options={Array.from(steamFinishesC(), (c) => ({ value: String(c), label: finishText(c, prefs.tempUnit) }))}
					onChange={(v) => change({ finishC: Number(v) })}
				/>
			</div>
		</div>
	{/if}
</PhoneSheet>

<style>
	.flow {
		font-size: 16px;
		color: var(--fg-1);
	}
	.note {
		margin: 0 0 10px;
		font: 13px/1.45 var(--font-sans);
		color: var(--fg-3);
	}
	input.is-live {
		border-color: var(--mc-steam);
		color: var(--mc-steam);
	}
	/* Brew's Stop, at one width for its three labels. */
	.go {
		width: 84px;
		padding: 0;
		background: rgba(var(--tint-rgb), 0.12);
	}
	.go:not(:focus-visible) {
		box-shadow: none;
	}
	.sf-btn:disabled {
		opacity: 0.45;
		cursor: default;
	}
</style>
