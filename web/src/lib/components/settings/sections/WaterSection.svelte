<script lang="ts">
	import InfoIcon from 'phosphor-svelte/lib/InfoIcon';
	/**
	 * Water & maintenance section — filter life, descaling, clean cycle, and the
	 * water-chemistry block.
	 *
	 * ## Real vs. stubbed
	 *
	 * **Real** — the maintenance cards are driven by `#lib/maintenance/index.js`: the
	 * DE1 has no water-volume counter, so the shell integrates group flow over
	 * time (the de1app's approach) into a persisted litre total. The filter
	 * capacity, litres-since-descale and hours-since-clean all derive from
	 * that counter plus the stored intervals; "Mark complete" rebaselines the
	 * relevant counter. The Descale / Clean / SteamRinse cards also expose a
	 * "Run now" button that fires the matching `requestMachineState` after a
	 * confirm dialog — the firmware drives the cycle to completion, then the
	 * user manually taps "Mark complete" once the puck-side hardware is reset.
	 * The Tank group's low-water threshold is a `#lib/settings/index.js` pref — this
	 * row is only the input; the core's monitor decides when to warn (`WaterLow`)
	 * and `app.svelte.ts` shows the toast.
	 *
	 * **UI-only** — the water-chemistry inputs are faithful UI; they are not
	 * app preferences the rest of the app reads, so they are kept as local
	 * state with a `// TODO`.
	 *
	 * ## Backflush → Clean rename
	 *
	 * The DE1 firmware state for the high-pressure puck-side cleaning cycle is
	 * `MachineState::Clean`; reaprime calls the button "Clean" and TCL never
	 * uses the word "backflush" at all. Crema previously called the tracker
	 * "Backflush" — the rename here (and in the store) brings the
	 * user-visible vocabulary in line with the firmware. The cycle is the
	 * same; the wire is the same.
	 */
	import { getMaintenanceStore } from '#lib/maintenance/index.js';
	import { getBeanStore } from '#lib/bean/index.js';
	import { getSettingsStore } from '#lib/settings/index.js';
	import { MachineState } from '#lib/core/crema-core.js';
	import { maintenanceRequestAllowed } from '#lib/wasm/de1_wasm.js';
	import type { CremaApp } from '#lib/state/index.js';
	import {
		INITIAL_SNAPSHOT,
		defaultRefillPointMm,
		maintenanceProgressText,
		maintenanceTitle,
		waterConstants
	} from '#lib/state/index.js';
	import StSectionHead from '../StSectionHead.svelte';
	import StGroup from '../StGroup.svelte';
	import StRow from '../StRow.svelte';
	import StSegment from '../StSegment.svelte';
	import StStepper from '../StStepper.svelte';
	import StToggle from '../StToggle.svelte';
	import StMaintenanceRow from '../StMaintenanceRow.svelte';
	import { gateFor } from '#lib/components/shared/confirm-dialog.svelte.js';

	let { app }: { app: CremaApp | null } = $props();

	/** Live UI snapshot — drives the connection + machine-state gates on the Run-now buttons. */
	const snapshot = $derived(app?.state.current ?? INITIAL_SNAPSHOT);
	const connected = $derived(snapshot.de1State === 'ready');
	/**
	 * Whether the app may start a cycle now — the core's rule (Idle or Sleep),
	 * the one `request_machine_state` enforces (F16).
	 */
	const machineIdle = $derived(maintenanceRequestAllowed(snapshot.machineStateName ?? undefined));

	const maintenance = getMaintenanceStore();
	/** The derived filter / descale / clean readouts — reactive. */
	const readout = $derived(maintenance.readout);
	/** The persisted maintenance state — for the intervals and last-done dates. */
	const m = $derived(maintenance.current);
	/**
	 * One burr row per owned grinder: its readout, or a fresh one for a
	 * grinder that hasn't ground a shot here yet.
	 */
	const burrRows = $derived(
		getBeanStore().grinders.map((g) => {
			const b = readout.burrs.find((r) => r.grinderId === g.id);
			return {
				id: g.id,
				name: g.name,
				sinceKg: b?.sinceKg ?? 0,
				intervalKg: b?.intervalKg ?? 450,
				usedPercent: b?.usedPercent ?? 0,
				ok: b?.ok ?? true,
				enabled: b?.enabled ?? true,
				changedAtMs: b?.changedAtMs ?? null
			};
		})
	);
	/** The shower screen's progress: whichever interval is nearer. */
	const screenPct = $derived(
		Math.max(
			readout.screenSinceShots / readout.screenIntervalShots,
			readout.screenSinceDays / readout.screenIntervalDays
		) * 100
	);

	/** Format a Unix-ms timestamp as a short `18 May` date. */
	function shortDate(ms: number): string {
		return new Date(ms).toLocaleDateString('en-GB', { day: 'numeric', month: 'short' });
	}

	// ── Low-water warning (#33 follow-up) ───────────────────────────────
	//
	// This row is only the input — the core's low-water monitor warns once per
	// dip (with refill hysteresis) and app.svelte.ts shows the toast. Canonical
	// unit is ml: `null` = unset (the core falls back to its 110 ml default),
	// an explicit `0` = disabled. The dial converts to percent when the
	// user's tank unit pref (Display section) says so.

	const settings = getSettingsStore();
	const prefs = $derived(settings.current);

	// The core's water constants (Android's settings use the same): a typical
	// full fill, the warning default (~10 % of it) and de1app's refill range.
	const water = waterConstants();
	const TANK_FULL_ML = water.tankFullMl;
	const WATER_WARN_DEFAULT_ML = water.warnDefaultMl;

	/** Store the low-water threshold and tell the core, which re-arms the warning. */
	function setWarnMl(ml: number): void {
		settings.set('waterWarnMl', ml);
		void app?.applyWaterWarnMl(ml);
	}

	/** Whether the warning is armed — unset (default on) or an explicit positive ml. */
	const warnOn = $derived((prefs.waterWarnMl ?? WATER_WARN_DEFAULT_ML) > 0);
	/** The ml the dial shows — falls back to the default while unset or off. */
	const warnEffectiveMl = $derived.by(() => {
		const ml = prefs.waterWarnMl ?? WATER_WARN_DEFAULT_ML;
		return ml > 0 ? ml : WATER_WARN_DEFAULT_ML;
	});

	/**
	 * The machine's own refill point (raw sensor mm) — the DE1's
	 * `StartFillLevel`. Falls back to core's 5 mm default while unset.
	 */
	const refillPointMm = $derived(prefs.waterRefillPointMm ?? defaultRefillPointMm());
	
	/** de1app's own refill-point slider range (`-from 3 -to 70`); the core clamps writes to it too. */
	const REFILL_POINT_MIN_MM = water.refillPointMinMm;
	const REFILL_POINT_MAX_MM = water.refillPointMaxMm;

	// TODO: water chemistry is not yet wired into a store the app reads; local
	// state only, so the segment / chips feel real while previewing the IA.
	let waterSource = $state('bottled');
	let hardness = $state(38);
	let tds = $state(148);

	// ── Cycle confirmation modal ────────────────────────────────────────
	//
	// The three Run-now buttons (Descale, Clean, SteamRinse) all go through
	// one shared confirm modal. Type-to-confirm is overkill — the cycle is
	// user-initiated and reversible by power-cycling — so a single click
	// + a clear "Run cycle" / "Cancel" pair is enough. After the user taps
	// "Run cycle" we fire `requestMachineState` and close; we do NOT
	// auto-reset the tracker since the cycle running != the cycle
	// completing properly. The user marks complete manually.

	type CycleKind = 'descale' | 'clean' | 'steamrinse';
	/** A cycle's gate, from the core's table (#602): a plain yes. */
	const cycleGate = gateFor({ type: 'startMaintenance' });
	type CycleSpec = {
		title: string;
		copy: string;
		runLabel: string;
		state: MachineState;
	};
	const CYCLES: Record<CycleKind, CycleSpec> = {
		descale: {
			title: 'Run descale cycle?',
			copy:
				'This will pump descaling solution through the group head. The cycle takes ~15 minutes. Make sure the drip tray is empty.',
			runLabel: 'Run cycle',
			state: MachineState.Descale
		},
		clean: {
			title: 'Run cleaning cycle?',
			copy:
				'Install a blind basket with cleaning tablet. The cycle pumps water through the puck-side at high pressure.',
			runLabel: 'Run cycle',
			state: MachineState.Clean
		},
		steamrinse: {
			title: 'Run steam rinse?',
			copy:
				'Clears the steam line. Make sure the wand is over the drip tray.',
			runLabel: 'Run cycle',
			state: MachineState.SteamRinse
		}
	};

	/** Which cycle is being confirmed, or `null` when no modal is open. */
	let pendingCycle = $state<CycleKind | null>(null);
	/** Whether the request is in-flight — disables the Run button. */
	let running = $state(false);

	const pendingSpec = $derived<CycleSpec | null>(
		pendingCycle ? CYCLES[pendingCycle] : null
	);

	function openCycle(kind: CycleKind): void {
		if (!connected || !machineIdle) return;
		pendingCycle = kind;
	}

	function cancelCycle(): void {
		if (running) return;
		pendingCycle = null;
	}

	async function confirmCycle(): Promise<void> {
		if (pendingCycle == null || pendingSpec == null || !app) return;
		running = true;
		try {
			await app.requestMachineState(pendingSpec.state);
			pendingCycle = null;
		} catch {
			// The orchestrator already logged via the event stream; leave the
			// modal open so the user can retry or cancel.
		} finally {
			running = false;
		}
	}

	function onModalKeydown(e: KeyboardEvent): void {
		if (e.key === 'Escape' && pendingCycle != null) {
			e.preventDefault();
			cancelCycle();
		}
	}

	/**
	 * Tooltip explaining why a Run-now button is disabled, or `undefined`
	 * when it is enabled. Match the gating order: connection first (the
	 * write goes nowhere without a paired DE1), then firmware state.
	 */
	const runDisabledReason = $derived(
		!connected
			? 'Connect DE1 to run a maintenance cycle'
			: !machineIdle
				? 'Machine must be in Idle/Ready state.'
				: undefined
	);
	const runDisabled = $derived(!connected || !machineIdle);

	// ── Running cycle ───────────────────────────────────────────────────
	//
	// The core follows a Descale / Clean / AirPurge from request to exit and
	// reports it as `snapshot.maintenance` (null when none). On old DE1
	// firmware (< 1356, or unknown) a cold request is held until its 1 °C
	// profile has loaded and preheat has ended.
	// A descale carries the firmware's fixed 720 s step schedule.

	const maint = $derived(snapshot.maintenance);
	const maintTitle = $derived(maint ? maintenanceTitle(maint.state) : '');
	/** e.g. `42% · Step 4 of 5 · 7 min 0 s left` — Decenza's descale readout. */
	const maintSub = $derived(maint ? maintenanceProgressText(maint) : '');
	let cancellingMaint = $state(false);
	async function cancelMaint(): Promise<void> {
		if (!app || cancellingMaint) return;
		cancellingMaint = true;
		try {
			await app.cancelMaintenance();
		} finally {
			cancellingMaint = false;
		}
	}
</script>

<svelte:window onkeydown={onModalKeydown} />

<StSectionHead
	eyebrow="Health"
	title="Water & maintenance"
	sub="Track filter life, descaling, and water chemistry. Crema reminds you before things start affecting taste."
/>

<!--
	Tank — the low-water warning threshold, dialled in the user's tank unit
	(Display section). This row is the input for the once-per-dip warning;
	the rule lives in the core (`WaterLow`), the toast in app.svelte.ts.
-->
<StGroup title="Tank">
	<StRow
		title="Low-water warning"
		sub="Warns once when the tank drops below this level."
	>
		{#snippet control()}
			<span class="ws-armed-row">
				<StToggle
					on={warnOn}
					onChange={(v) => setWarnMl(v ? WATER_WARN_DEFAULT_ML : 0)}
					label="Low-water warning armed"
				/>
				{#if warnOn}
					{#if prefs.waterLevelUnit === 'percent'}
						<StStepper
							value={Math.round((warnEffectiveMl / TANK_FULL_ML) * 100)}
							unit="%"
							step={1}
							min={1}
							max={50}
							onCommit={(v) => setWarnMl((v / 100) * TANK_FULL_ML)}
						/>
					{:else}
						<StStepper
							value={warnEffectiveMl}
							unit="ml"
							step={25}
							min={25}
							max={550}
							onCommit={(v) => setWarnMl(v)}
						/>
					{/if}
				{/if}
			</span>
		{/snippet}
	</StRow>
	<StRow
		title="Refill at"
		sub="The level where the DE1 itself asks for water — below it the machine blinks and will not pour. Written to the machine; 5 mm matches de1app and Decenza."
	>
		{#snippet control()}
			<StStepper
				value={refillPointMm}
				unit="mm"
				step={1}
				min={REFILL_POINT_MIN_MM}
				max={REFILL_POINT_MAX_MM}
				onCommit={(v) => {
					settings.set('waterRefillPointMm', v);
					void app?.applyRefillPoint(v);
				}}
			/>
		{/snippet}
	</StRow>
</StGroup>

<!--
	Upkeep — one full-width row per item, matching every other group on this
	page and the Compose `MaintenanceRow`. Was a three-across card grid; see
	StMaintenanceRow's doc for why that went.
-->
<StGroup title="Maintenance">
	{#if maint}
		<StRow title={maintTitle} sub={maintSub}>
			{#snippet control()}
				<button
					type="button"
					class="st-btn st-btn-secondary"
					onclick={cancelMaint}
					disabled={cancellingMaint}
				>
					Cancel
				</button>
			{/snippet}
		</StRow>
	{/if}
	<StMaintenanceRow
		icon="wind"
		title="Steam rinse"
		note="Clears any residual milk from the steam wand. Run it after every steam session."
		onRun={() => openCycle('steamrinse')}
		{runDisabled}
		{runDisabledReason}
	/>
	<StMaintenanceRow
		icon="snowflake"
		title="Descale cycle"
		note={`${readout.descaleSinceLitres.toFixed(0)} L since last descale · every ${m.descaleIntervalLitres} L · last descaled ${shortDate(m.descaleAtMs)}`}
		metric={readout.descaleSinceLitres.toFixed(0)}
		unit="L"
		pct={(readout.descaleSinceLitres / m.descaleIntervalLitres) * 100}
		due={!readout.descaleOk}
		onRun={() => openCycle('descale')}
		{runDisabled}
		{runDisabledReason}
		onComplete={() => maintenance.markDescaled()}
	/>
	<StMaintenanceRow
		icon="sparkle"
		title="Clean cycle"
		note={`${readout.cleanSinceHours} hr since last cycle · every ${m.cleanIntervalHours} hr · last done ${shortDate(m.cleanAtMs)}`}
		metric={`${readout.cleanSinceHours}`}
		unit="hr"
		pct={(readout.cleanSinceHours / m.cleanIntervalHours) * 100}
		due={!readout.cleanOk}
		onRun={() => openCycle('clean')}
		{runDisabled}
		{runDisabledReason}
		onComplete={() => maintenance.markCleaned()}
	/>
	<StMaintenanceRow
		icon="funnel"
		title="Water filter"
		note={`${readout.filterUsedLitres.toFixed(1)} L of ${m.filterCapacityLitres} L used · last cleaned ${shortDate(m.filterAtMs)}`}
		metric={`${Math.round(readout.filterPercent)}`}
		unit="%"
		pct={readout.filterPercent}
		due={!readout.filterOk}
		onComplete={() => maintenance.markFilterCleaned()}
	/>
	<StMaintenanceRow
		icon="drop"
		title="Shower screen & gasket"
		note={`${readout.screenSinceShots} shots · ${readout.screenSinceDays} days since last cleaned · every ${readout.screenIntervalShots} shots or ${readout.screenIntervalDays} days · last cleaned ${shortDate(readout.screenAtMs)}`}
		metric={`${readout.screenSinceShots}`}
		unit="shots"
		pct={screenPct}
		due={!readout.screenOk}
		onComplete={() => maintenance.markScreenCleaned()}
	/>
	{#each burrRows as b (b.id)}
		<StMaintenanceRow
			icon="coffee-bean"
			title={`Burrs · ${b.name}`}
			note={`${b.sinceKg.toFixed(1)} kg of ${b.intervalKg} kg ground${b.changedAtMs != null ? ` · counted since ${shortDate(b.changedAtMs)}` : ''}`}
			metric={b.sinceKg.toFixed(1)}
			unit="kg"
			pct={b.usedPercent}
			due={!b.ok}
			onComplete={() => maintenance.markBurrsReplaced(b.id)}
		/>
	{/each}
</StGroup>

<StGroup
	title="Water chemistry"
	sub="Tap or bottled? Crema uses this to estimate scale buildup."
>
	<StRow title="Water source" soon="WATER_SOURCE">
		{#snippet control()}
			<StSegment
				value={waterSource}
				options={[
					{ value: 'tap', label: 'Tap' },
					{ value: 'filtered', label: 'Filtered' },
					{ value: 'bottled', label: 'Bottled' },
					{ value: 'rpavlis', label: 'RPavlis' }
				]}
				onChange={(v) => (waterSource = v)}
			/>
		{/snippet}
	</StRow>
	<StRow
		title="Hardness (ppm CaCO₃)"
		sub="Helps schedule descaling cycles accurately."
		soon="WATER_HARDNESS"
	>
		{#snippet control()}
			<StStepper
				value={hardness}
				unit="ppm"
				step={1}
				min={0}
				max={500}
				onCommit={(v) => (hardness = v)}
			/>
		{/snippet}
	</StRow>
	<StRow
		title="Total dissolved solids"
		sub="Affects extraction; optional but useful for tuning."
		soon="WATER_TDS"
	>
		{#snippet control()}
			<StStepper
				value={tds}
				unit="ppm"
				step={1}
				min={0}
				max={1000}
				onCommit={(v) => (tds = v)}
			/>
		{/snippet}
	</StRow>
</StGroup>

<!--
	Maintenance intervals — the three thresholds the maintenance cards above
	compare their counters against. Persisted via the maintenance store; each
	stepper writes through its setter so a change takes effect immediately.
	The litre values stay in canonical L (the maintenance store's native
	unit); a future unit-aware variant of the `volume` dimension would let
	these display as fl-oz for users on imperial units.
-->
<StGroup
	title="Maintenance intervals"
	sub="When the maintenance cards above flip to 'due'. Adjust to your filter spec, water source, and usage."
>
	<StRow
		title="Filter capacity"
		sub="Clean the inline filter after this many litres pass through it."
	>
		{#snippet control()}
			<span class="ws-armed-row">
				<StToggle
					on={m.filterEnabled ?? true}
					onChange={(v) => maintenance.setFilterEnabled(v)}
					label="Filter reminder armed"
				/>
				<StStepper
					value={m.filterCapacityLitres}
					unit="L"
					step={5}
					min={5}
					max={500}
					onCommit={(v) => maintenance.setFilterCapacity(v)}
				/>
			</span>
		{/snippet}
	</StRow>
	<StRow
		title="Descale interval"
		sub="Run a descale after this many litres dispensed."
	>
		{#snippet control()}
			<span class="ws-armed-row">
				<StToggle
					on={m.descaleEnabled ?? true}
					onChange={(v) => maintenance.setDescaleEnabled(v)}
					label="Descale reminder armed"
				/>
				<StStepper
					value={m.descaleIntervalLitres}
					unit="L"
					step={10}
					min={10}
					max={1000}
					onCommit={(v) => maintenance.setDescaleInterval(v)}
				/>
			</span>
		{/snippet}
	</StRow>
	<StRow
		title="Clean cycle interval"
		sub="Run a clean cycle after this many hours of use."
	>
		{#snippet control()}
			<span class="ws-armed-row">
				<StToggle
					on={m.cleanEnabled ?? true}
					onChange={(v) => maintenance.setCleanEnabled(v)}
					label="Clean reminder armed"
				/>
				<StStepper
					value={m.cleanIntervalHours}
					unit="hr"
					step={1}
					min={1}
					max={500}
					onCommit={(v) => maintenance.setCleanInterval(v)}
				/>
			</span>
		{/snippet}
	</StRow>
	<StRow
		title="Shower screen interval"
		sub="Clean the shower screen and group gasket after this many shots or days, whichever comes first."
	>
		{#snippet control()}
			<span class="ws-armed-row">
				<StToggle
					on={readout.screenEnabled}
					onChange={(v) => maintenance.setScreenEnabled(v)}
					label="Shower screen reminder armed"
				/>
				<StStepper
					value={readout.screenIntervalShots}
					unit="shots"
					step={10}
					min={5}
					max={2000}
					onCommit={(v) => maintenance.setScreenInterval(v, readout.screenIntervalDays)}
				/>
				<StStepper
					value={readout.screenIntervalDays}
					unit="days"
					step={1}
					min={1}
					max={365}
					onCommit={(v) => maintenance.setScreenInterval(readout.screenIntervalShots, v)}
				/>
			</span>
		{/snippet}
	</StRow>
	{#each burrRows as b (b.id)}
		<StRow
			title={`Burr life · ${b.name}`}
			sub="Replace the burrs after this much coffee. Steel burrs often last around 450 kg; check your grinder's guidance."
		>
			{#snippet control()}
				<span class="ws-armed-row">
					<StToggle
						on={b.enabled}
						onChange={(v) => maintenance.setBurrEnabled(b.id, v)}
						label={`Burr reminder armed for ${b.name}`}
					/>
					<StStepper
						value={b.intervalKg}
						unit="kg"
						step={10}
						min={10}
						max={5000}
						onCommit={(v) => maintenance.setBurrInterval(b.id, v)}
					/>
				</span>
			{/snippet}
		</StRow>
	{/each}
</StGroup>

{#if pendingCycle != null && pendingSpec != null}
	<!--
		Cycle-confirmation modal — scrim + centred panel. Click the scrim or
		press Escape to close. A single "Run cycle" button fires the
		`requestMachineState` write; we do NOT auto-reset the tracker (the
		cycle starting is not proof that it completed properly — the user
		marks it complete manually after they've reinstalled the regular
		basket). Type-to-confirm is overkill here: the cycle is user-
		initiated and reversible by power-cycling, so a click + confirm is
		enough.
	-->
	<div
		class="cyc-scrim"
		role="presentation"
		onclick={cancelCycle}
		onkeydown={(e) => {
			if (e.key === 'Enter' || e.key === ' ') cancelCycle();
		}}
	>
		<div
			class="cyc-panel"
			role="dialog"
			aria-modal="true"
			aria-labelledby="cyc-title"
			tabindex="-1"
			onclick={(e) => e.stopPropagation()}
			onkeydown={(e) => e.stopPropagation()}
		>
			<div class="cyc-head">
				<div class="t-eyebrow">Maintenance cycle</div>
				<h2 id="cyc-title">{pendingSpec.title}</h2>
			</div>
			<div class="cyc-banner" role="alert">
				<InfoIcon aria-hidden="true" />
				<span>{pendingSpec.copy}</span>
			</div>
			<div class="cyc-actions">
				<button
					type="button"
					class="st-btn st-btn-secondary"
					onclick={cancelCycle}
					disabled={running}
				>
					Cancel
				</button>
				<button
					type="button"
					class={['st-btn', cycleGate.danger ? 'st-btn-danger' : 'st-btn-primary']}
					onclick={confirmCycle}
					disabled={running || !connected || !machineIdle}
				>
					{running ? 'Starting…' : pendingSpec.runLabel}
				</button>
			</div>
		</div>
	</div>
{/if}

<style>
	/* Arming toggle + interval stepper share the row's control slot. */
	.ws-armed-row {
		display: inline-flex;
		align-items: center;
		gap: 12px;
	}

	.cyc-scrim {
		position: fixed;
		inset: 0;
		background: rgba(0, 0, 0, 0.55);
		backdrop-filter: blur(4px);
		display: flex;
		align-items: center;
		justify-content: center;
		z-index: 1000;
		padding: 24px;
	}
	.cyc-panel {
		background: var(--bg-surface);
		color: var(--fg-1);
		border: 1px solid rgba(var(--tint-rgb), 0.12);
		border-radius: 12px;
		box-shadow:
			0 24px 48px rgba(0, 0, 0, 0.35),
			0 4px 12px rgba(0, 0, 0, 0.2);
		max-width: 440px;
		width: 100%;
		padding: 24px;
		display: flex;
		flex-direction: column;
		gap: 20px;
		outline: none;
	}
	.cyc-head h2 {
		margin: 4px 0 0 0;
		font-size: 18px;
		font-weight: 600;
	}
	.cyc-banner {
		display: flex;
		align-items: flex-start;
		gap: 10px;
		padding: 12px 14px;
		border-radius: 8px;
		font-size: 13px;
		line-height: 1.45;
		background: rgba(var(--copper-rgb), 0.08);
		border: 1px solid rgba(var(--copper-rgb), 0.25);
		color: var(--fg-1);
	}
	.cyc-banner :global(svg) {
		flex-shrink: 0;
		font-size: 18px;
		margin-top: 1px;
		color: var(--fg-accent);
	}
	.cyc-actions {
		display: flex;
		gap: 8px;
		justify-content: flex-end;
	}
</style>
