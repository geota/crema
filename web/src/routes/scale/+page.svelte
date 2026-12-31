<script lang="ts">
	/**
	 * Devices — the `/scale` route (#488): tabs Scale | Grinder, the tab in the
	 * URL (`?tab=grinder`; none = Scale, see `devicesHref`). The Grinder tab is
	 * `GrinderTab`; the rest of this file is the Scale tab.
	 *
	 * Scale tab (#988, `scale-page-redesign.md`, direction C "readouts in the
	 * table", owner decision 2026-12-11): one table, one row per assigned
	 * scale, and each row is the instrument (`ScaleInstrumentRow`): role,
	 * model, battery, the cog, the live weight, one status line and Tare. Dose
	 * comes before Brew. With one scale its row is the hero (full width, large
	 * digits); with two the rows stack on the phone and sit side by side on
	 * wide screens.
	 *
	 * - One Connect button opens the Scales sheet (`PhoneDevicesSheet`
	 *   scales-only; a centred dialog on wide screens).
	 * - The cog opens that scale's settings (`ScaleSettings`): a bottom sheet on
	 *   the phone, the right-hand column on wide screens, so nothing covers the
	 *   weights.
	 * - A brew scale with no dose scale shows the dose bar in its row.
	 * - While the brew scale is away, a notice says shots stop by volume and
	 *   time.
	 *
	 * The container on each scale shows in its row, and the Containers card
	 * under the table keeps the library (#670).
	 *
	 * Tare and the scale timer are sent exactly as before: `app.tareScale()`,
	 * `app.tareDoseScale()`, `app.startTimer()` / `stopTimer()` / `resetTimer()`.
	 */
	import PlusIcon from 'phosphor-svelte/lib/PlusIcon';
	import BluetoothIcon from 'phosphor-svelte/lib/BluetoothIcon';
	import WarningIcon from 'phosphor-svelte/lib/WarningIcon';
	import ArrowLeftIcon from 'phosphor-svelte/lib/ArrowLeftIcon';
	import FunnelIcon from 'phosphor-svelte/lib/FunnelIcon';
	import ScalesIcon from 'phosphor-svelte/lib/ScalesIcon';
	import { untrack } from 'svelte';
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { getCremaAppContext } from '#lib/shell/app-context.js';
	import { getProfileStore } from '#lib/profiles/index.js';
	import { getSettingsStore, convertWeight, formatWeight } from '#lib/settings/index.js';
	import { phoneLayout } from '#lib/shell/phone.svelte.js';
	import { usePhoneBar } from '#lib/shell/phone-bar.svelte.js';
	import PhoneTabs from '#lib/shell/PhoneTabs.svelte';
	import PhoneSheet from '#lib/shell/PhoneSheet.svelte';
	import PhoneDevicesSheet from '#lib/shell/PhoneDevicesSheet.svelte';
	import ThermometerIcon from 'phosphor-svelte/lib/ThermometerIcon';
	import MilkProbeCard from '#lib/components/steam/MilkProbeCard.svelte';
	import { getMilkProbeStore } from '#lib/steam/probe.svelte.js';
	import GrinderTab from '#lib/components/grinders/GrinderTab.svelte';
	import { devicesHref, devicesTabOf, type DevicesTab } from '#lib/components/grinders/devices-link.js';
	import { getBeanStore } from '#lib/bean/store.svelte.js';
	import ScaleInstrumentRow from '#lib/components/scale/ScaleInstrumentRow.svelte';
	import ScaleSettings from '#lib/components/scale/ScaleSettings.svelte';
	import { railStatus } from '#lib/components/rail-status.js';
	import { NO_DOSE_SCALE } from '#lib/state/ui-state.svelte.js';
	import { readLastDevices } from '#lib/ble/launch-reconnect.js';
	import { DoseFollowStatus, MachineState, ScaleRole as CoreRole, VesselChipTap } from '#lib/core/crema-core.js';
	import ContainersCard from '#lib/components/containers/ContainersCard.svelte';
	import VesselSheets, { type VesselSheet } from '#lib/components/containers/VesselSheets.svelte';
	import { cupScaleBusy, vesselReadout, type VesselReadout } from '#lib/scale/vessel.js';
	import { shortScaleId } from '#lib/scale/dose-scale.js';
	import {
		ROLE_JOB,
		ROLE_LABEL,
		assignedRoles,
		brewRowStatus,
		doseRowStatus,
		rowGrams,
		timerClock,
		type ScaleRole
	} from '#lib/scale/scale-rows.js';

	const ctx = getCremaAppContext();
	const profiles = getProfileStore();
	const settings = getSettingsStore();
	const beans = getBeanStore();

	// ── Devices tabs (#488) ──────────────────────────────────────────────
	// The tab lives in the URL, so a reload, Back and links from Brew, the bag
	// editor and Settings land on it. A switch replaces the entry, as Beans'.
	const tab = $derived<DevicesTab>(devicesTabOf(page.url.searchParams));
	function selectTab(next: DevicesTab): void {
		if (next === tab) return;
		void goto(devicesHref(next), { replaceState: true, reset: false });
	}

	/** The shared orchestrator, or `null` while the wasm core loads. */
	const app = $derived(ctx().app);
	/** The reactive UI snapshot: the screen renders off this. */
	const snap = $derived(app?.state.current ?? null);
	const unit = $derived(settings.current.weightUnit);

	// Retry lives in the table row now: the phone bar keeps only the gear.
	usePhoneBar(() => ({ actions: ['settings' as const] }));

	// ── The two roles ────────────────────────────────────────────────────
	const brewState = $derived(snap?.scaleState ?? 'idle');
	const brewStatus = $derived(railStatus(brewState));
	const dose = $derived(snap?.doseScale ?? NO_DOSE_SCALE);
	const doseStatus = $derived(railStatus(dose.state));
	/** The remembered devices, re-read whenever a link moves (connect, swap, forget). */
	const remembered = $derived.by(() => {
		void brewState;
		void dose.state;
		void dose.remembered;
		void app?.scaleAssignmentsVersion;
		return readLastDevices();
	});
	const roles = $derived(
		assignedRoles(
			{ remembered: remembered.scale != null, status: brewStatus },
			{ remembered: dose.remembered || remembered['dose-scale'] != null, status: doseStatus }
		)
	);
	const anyConnected = $derived(brewStatus === 'connected' || doseStatus === 'connected');

	/** A weight as the row shows it: signed, in the chosen unit, or dashes. */
	function shown(grams: number | null): { value: string; unit: string } {
		if (grams == null) return { value: unit === 'oz' ? '-.--' : '--.-', unit };
		const m = convertWeight(Math.abs(grams), unit);
		return { value: `${grams < 0 ? '-' : ''}${m.value}`, unit: m.unit };
	}

	// ── Brew scale ───────────────────────────────────────────────────────
	const brewCaps = $derived(brewStatus === 'connected' ? (snap?.scaleCapabilities ?? null) : null);
	/** The timer shows only for a scale that reports one (owner answer 4). */
	const timerSupported = $derived(brewCaps?.reports_timer === true);
	/** Local "we asked it to run" hint: the scale doesn't echo timer state. */
	let timerRunning = $state(false);
	const timerMs = $derived(snap?.scaleTimer ?? null);
	const brewRead = $derived(rowGrams('scale', brewStatus, snap?.scaleWeight ?? null, null));
	const brewLine = $derived(
		brewRowStatus(
			brewStatus,
			brewState === 'failed',
			timerSupported && (timerRunning || (timerMs ?? 0) > 0) ? timerClock(timerMs) : null,
			snap?.scaleFlow ?? null
		)
	);
	function startTimer(): void {
		if (!timerSupported) return;
		void app?.startTimer();
		timerRunning = true;
	}
	function stopTimer(): void {
		if (!timerSupported) return;
		void app?.stopTimer();
		timerRunning = false;
	}
	function resetTimer(): void {
		if (!timerSupported) return;
		void app?.resetTimer();
		timerRunning = false;
	}
	const brewTimer = $derived(
		timerSupported
			? {
					label: timerClock(timerMs) ?? '0:00',
					running: timerRunning,
					onToggle: () => (timerRunning ? stopTimer() : startTimer()),
					onReset: resetTimer
				}
			: null
	);

	// ── Dose scale ───────────────────────────────────────────────────────
	const doseRead = $derived(rowGrams('dose-scale', doseStatus, dose.weight, dose.follow?.doseG ?? null));
	const doseLine = $derived(doseRowStatus(dose.follow, doseStatus, dose.fillBrew, unit));

	// ── The container on each scale (#670) ───────────────────────────────
	const readoutOf = (role: CoreRole, up: boolean): VesselReadout | null =>
		snap && up ? vesselReadout(role, snap, beans.allContainers, unit) : null;
	const brewVessel = $derived(readoutOf(CoreRole.Cup, brewStatus === 'connected'));
	const doseVessel = $derived(readoutOf(CoreRole.Dose, doseStatus === 'connected'));
	let vesselSheet = $state.raw<VesselSheet>(null);
	// Sheets close when a shot or hot water starts (never over Stop), and when
	// their scale drops: what's on it when it's back isn't known.
	const brewBusy = $derived(snap != null && cupScaleBusy(snap));
	const openVesselSheet = $derived.by(() => {
		if (!vesselSheet || brewBusy) return null;
		return (vesselSheet.role === CoreRole.Dose ? doseStatus : brewStatus) === 'connected' ? vesselSheet : null;
	});
	$effect(() => {
		// Closed, not hidden: it doesn't come back by itself.
		if (vesselSheet && !openVesselSheet) vesselSheet = null;
	});
	function openVessel(kind: 'picker' | 'ledger', role: CoreRole): void {
		vesselSheet = { kind, role };
	}
	function tapVesselChip(role: CoreRole, vessel: VesselReadout | null): void {
		const other = snap?.vessels?.[role].others[0];
		if (vessel?.chipTap === VesselChipTap.Switch && other) void app?.pickContainer(role, other);
		else openVessel('picker', role);
	}

	// ── Tare ─────────────────────────────────────────────────────────────
	/** The row whose number flashes copper after a tare (about 0.5 s). */
	let pulse = $state<ScaleRole | null>(null);
	let pulseTimer: ReturnType<typeof setTimeout> | undefined;
	function tare(role: ScaleRole): void {
		if (!app) return;
		void (role === 'scale' ? app.tareScale() : app.tareDoseScale());
		pulse = role;
		clearTimeout(pulseTimer);
		pulseTimer = setTimeout(() => (pulse = null), 520);
	}
	$effect(() => () => clearTimeout(pulseTimer));
	/** A tap on the brew weight while a shot or hot water runs: no tare goes out, and it says why. */
	function tapBrewWeight(): void {
		if (snap && brewBusy) app?.sayTareRefused(snap.machineStateName === MachineState.HotWater);
		else tare('scale');
	}

	function retry(role: ScaleRole): void {
		app?.retryReconnect(role);
	}
	function reconnect(role: ScaleRole): void {
		void (role === 'scale' ? app?.connectScale() : app?.connectDoseScale());
	}

	// ── Dose bar: one brew scale weighs the dose too ─────────────────────
	// The target is the next cup's dose as the core resolves it (#639, #662):
	// this cup's, else the profile's, else the app default, as Brew shows it.
	const activeProfile = $derived(profiles.activeId ? profiles.get(profiles.activeId) : undefined);
	const targetDose = $derived(app?.resolvedCup?.dose.value ?? activeProfile?.dose ?? settings.current.defaultDoseG);
	const targetProfileName = $derived(activeProfile?.name ?? snap?.activeProfileName ?? null);
	const showDoseBar = $derived(brewStatus === 'connected' && !roles.includes('dose-scale'));
	/** What's in the container, when one is on the scale (#670). */
	const doseBarG = $derived(brewVessel?.grams ?? snap?.scaleWeight ?? 0);
	const dosePct = $derived(targetDose > 0 ? Math.min(100, Math.max(0, (doseBarG / targetDose) * 100)) : 0);

	const probeOn = $derived(getMilkProbeStore().view !== null);

	// ── Sheets and the settings column ───────────────────────────────────
	let scalesOpen = $state(false);
	let settingsFor = $state<ScaleRole | null>(null);
	/** A forgotten scale's settings close with its row. */
	const openSettings = $derived(settingsFor != null && roles.includes(settingsFor) ? settingsFor : null);
	function toggleSettings(role: ScaleRole): void {
		settingsFor = openSettings === role && !phoneLayout.current ? null : role;
	}
	// Overlays close when brewing starts (dual-scale rule): never cover Stop.
	$effect(() => {
		if (app?.scaleAssignmentLocked && phoneLayout.current && untrack(() => settingsFor) != null) settingsFor = null;
	});

	/** The brew scale is away: shots fall back to volume and time. */
	const brewAway = $derived(
		roles.includes('scale') && (brewStatus === 'reconnecting' || brewStatus === 'disconnected')
	);
</script>

<svelte:head>
	<title>Crema — Devices</title>
</svelte:head>

{#snippet deviceTabs()}
	{#if phoneLayout.current}
		<PhoneTabs
			label="Devices"
			options={[
				{ id: 'scale', label: 'Scale' },
				{ id: 'grinder', label: 'Grinder' },
				{ id: 'probe', label: 'Milk probe' }
			]}
			value={tab}
			onchange={(id) => selectTab(id as DevicesTab)}
		/>
	{:else}
		<div class="dv-tabs" role="group" aria-label="Devices">
			<button
				type="button"
				class={['dv-tab', { 'is-active': tab === 'scale' }]}
				aria-pressed={tab === 'scale'}
				onclick={() => selectTab('scale')}
			>
				<ScalesIcon weight="duotone" aria-hidden="true" />
				<span>Scale</span>
				<span
					class={['dv-tab-dot', { 'is-on': anyConnected }]}
					role="img"
					aria-label={anyConnected ? 'connected' : 'not connected'}
				></span>
			</button>
			<button
				type="button"
				class={['dv-tab', { 'is-active': tab === 'grinder' }]}
				aria-pressed={tab === 'grinder'}
				onclick={() => selectTab('grinder')}
			>
				<FunnelIcon weight="duotone" aria-hidden="true" />
				<span>Grinder</span>
				<span class="dv-tab-count">{beans.grinders.length}</span>
			</button>
			<button
				type="button"
				class={['dv-tab', { 'is-active': tab === 'probe' }]}
				aria-pressed={tab === 'probe'}
				onclick={() => selectTab('probe')}
			>
				<ThermometerIcon weight="duotone" aria-hidden="true" />
				<span>Milk probe</span>
				<span class={['dv-tab-dot', { 'is-on': probeOn }]} role="img" aria-label={probeOn ? 'connected' : 'not connected'}></span>
			</button>
		</div>
	{/if}
{/snippet}

{#snippet doseBar()}
	{@const live = convertWeight(doseBarG, unit)}
	<div class="sc-dosebar">
		<div class="sc-dosebar-row">
			<span>{targetProfileName ? `Dose for ${targetProfileName}` : 'Dose'}</span>
			<span class="sc-dosebar-num">{live.value} / {formatWeight(targetDose, unit)}</span>
		</div>
		<div class="sc-dosebar-track"><div style:width="{dosePct}%"></div></div>
	</div>
{/snippet}

{#snippet row(role: ScaleRole, hero: boolean)}
	{#if role === 'scale'}
		{@const w = shown(brewRead.grams)}
		<ScaleInstrumentRow
			{role}
			{hero}
			status={brewStatus}
			name={(brewStatus === 'connected' ? snap?.scaleName : null) ?? remembered.scale?.name ?? 'Scale'}
			shortId={shortScaleId(null, remembered.scale?.id ?? null)}
			battery={snap?.scaleBattery ?? null}
			value={w.value}
			unit={w.unit}
			stale={brewRead.stale}
			pulse={pulse === 'scale'}
			line={brewLine}
			selected={openSettings === 'scale' && !phoneLayout.current}
			timer={brewTimer}
			below={showDoseBar ? doseBar : undefined}
			vessel={brewVessel}
			onChip={() => tapVesselChip(CoreRole.Cup, brewVessel)}
			onLedger={() => openVessel('ledger', CoreRole.Cup)}
			onPick={() => openVessel('picker', CoreRole.Cup)}
			onTapWeight={tapBrewWeight}
			onTare={() => tare('scale')}
			onRetry={() => retry('scale')}
			onReconnect={() => reconnect('scale')}
			onSettings={() => toggleSettings('scale')}
		/>
	{:else}
		{@const w = shown(doseRead.grams)}
		<ScaleInstrumentRow
			{role}
			{hero}
			status={doseStatus}
			name={dose.name ?? remembered['dose-scale']?.name ?? 'Scale'}
			shortId={shortScaleId(null, remembered['dose-scale']?.id ?? dose.deviceId)}
			battery={dose.battery}
			value={w.value}
			unit={w.unit}
			stale={doseRead.stale}
			weighing={dose.follow?.status === DoseFollowStatus.Weighing}
			pulse={pulse === 'dose-scale'}
			line={doseLine}
			vessel={doseVessel}
			onChip={() => tapVesselChip(CoreRole.Dose, doseVessel)}
			onLedger={() => openVessel('ledger', CoreRole.Dose)}
			onPick={() => openVessel('picker', CoreRole.Dose)}
			selected={openSettings === 'dose-scale' && !phoneLayout.current}
			onTapWeight={() => tare('dose-scale')}
			onTare={() => tare('dose-scale')}
			onRetry={() => retry('dose-scale')}
			onReconnect={() => reconnect('dose-scale')}
			onSettings={() => toggleSettings('dose-scale')}
		/>
	{/if}
{/snippet}

{#snippet scalesTable()}
	{#if roles.length === 0}
		<section class="sc-card sc-empty" aria-labelledby="sc-empty-title">
			<h2 id="sc-empty-title">No scales connected</h2>
			<p>Crema works with one scale or two. Connect whichever you use.</p>
			<dl>
				<dt>Brew scale</dt>
				<dd>{ROLE_JOB.scale}</dd>
				<dt>Dose scale</dt>
				<dd>{ROLE_JOB['dose-scale']} Never touches the shot.</dd>
			</dl>
			<div>
				<button type="button" class="sc-connect is-filled" aria-haspopup="dialog" onclick={() => (scalesOpen = true)}>
					<BluetoothIcon aria-hidden="true" />Connect
				</button>
			</div>
		</section>
	{:else}
		{#if brewAway}
			<div class="sc-notice" role="status">
				<WarningIcon aria-hidden="true" />
				<span>
					{brewStatus === 'reconnecting' ? 'Brew scale is reconnecting.' : 'Brew scale is disconnected.'}
					Shots stop by volume and time until it's back.
				</span>
			</div>
		{/if}
		<section class="sc-card sc-table" aria-labelledby="sc-table-title">
			<header class="sc-table-head">
				<h2 id="sc-table-title">Scales</h2>
				<button type="button" class="sc-connect" aria-haspopup="dialog" onclick={() => (scalesOpen = true)}>
					<PlusIcon aria-hidden="true" />Connect
				</button>
			</header>
			<div class={['sc-rows', { 'is-wide': !phoneLayout.current, 'is-two': roles.length === 2 }]}>
				{#each roles as role (role)}
					{@render row(role, roles.length === 1)}
				{/each}
			</div>
		</section>
	{/if}
{/snippet}

<div class="qcontain sc-page">
	{#if phoneLayout.current}
		<h1 class="phone-bar-title">Devices</h1>
		{@render deviceTabs()}
		{#if tab === 'grinder'}
			<GrinderTab />
		{:else if tab === 'probe'}
			<div class="sc-pbody"><MilkProbeCard {app} /></div>
		{:else}
			<div class="sc-pbody">
				{@render scalesTable()}
				<ContainersCard {app} />
			</div>
			<PhoneSheet
				open={openSettings != null}
				onClose={() => (settingsFor = null)}
				title={openSettings ? ROLE_LABEL[openSettings] : ''}
				subtitle={openSettings ? ROLE_JOB[openSettings] : undefined}
			>
				{#if openSettings}<ScaleSettings {app} role={openSettings} phone />{/if}
			</PhoneSheet>
		{/if}
	{:else if tab === 'grinder'}
		<GrinderTab tabs={deviceTabs} />
	{:else if tab === 'probe'}
		<div class="sc-head">
			<h1 class="t-page-title">Devices</h1>
			{@render deviceTabs()}
		</div>
		<div class="sc-main"><MilkProbeCard {app} /></div>
	{:else}
		<div class="sc-head">
			<h1 class="t-page-title">Devices</h1>
			{@render deviceTabs()}
		</div>
		<div class="sc-main">
			<div class={['sc-grid', { 'has-panel': openSettings != null, 'is-empty': roles.length === 0 }]}>
				<div class="sc-col">
					{@render scalesTable()}
					<ContainersCard {app} />
				</div>
				{#if openSettings}
					<section class="sc-card sc-panel" aria-label="{ROLE_LABEL[openSettings]} settings">
						<div class="sc-panel-head">
							<button type="button" class="sc-back" aria-label="Back to scales" onclick={() => (settingsFor = null)}>
								<ArrowLeftIcon aria-hidden="true" />
							</button>
							<div>
								<h2>{ROLE_LABEL[openSettings]}</h2>
								<p>{ROLE_JOB[openSettings]}</p>
							</div>
						</div>
						<ScaleSettings {app} role={openSettings} />
					</section>
				{/if}
			</div>
		</div>
	{/if}
	{#if tab === 'scale'}
		<VesselSheets
			{app}
			sheet={openVesselSheet}
			readout={openVesselSheet?.role === CoreRole.Dose ? doseVessel : brewVessel}
			canTare
			onTare={(role) => tare(role === CoreRole.Dose ? 'dose-scale' : 'scale')}
			onClose={() => (vesselSheet = null)}
		/>
		<PhoneDevicesSheet {app} open={scalesOpen} onClose={() => (scalesOpen = false)} scalesOnly dialog={!phoneLayout.current} />
	{/if}
</div>

<style>
	.sc-page {
		background: var(--bg-page);
		color: var(--fg-1);
		display: flex;
		flex-direction: column;
		min-height: 100vh;
		overflow-y: auto;
		/* Shared page-header rhythm — see --page-pad-* in app.css. */
		padding: var(--page-pad-top) var(--page-pad-x) 40px;
		gap: 24px;
	}
	/* Devices tabs (#488): Beans' Bags | Roasters pills. */
	.dv-tabs {
		display: flex;
		align-items: center;
		gap: 6px;
		padding-bottom: 12px;
		border-bottom: 1px solid rgba(var(--tint-rgb), 0.06);
	}
	.dv-tab {
		display: inline-flex;
		align-items: center;
		gap: 8px;
		min-height: 44px;
		padding: 8px 14px;
		background: transparent;
		border: 0;
		color: var(--fg-3);
		font-family: var(--font-sans);
		font-size: 13px;
		font-weight: 500;
		cursor: pointer;
		border-radius: var(--radius-pill);
		transition: all var(--dur-1) var(--ease);
	}
	.dv-tab :global(svg) {
		font-size: 16px;
	}
	.dv-tab:hover {
		color: var(--fg-1);
	}
	.dv-tab:focus-visible {
		outline: none;
		box-shadow: var(--shadow-focus);
	}
	.dv-tab.is-active {
		color: var(--fg-1);
		background: rgba(var(--tint-rgb), 0.06);
	}
	.dv-tab-count {
		font-family: var(--font-mono);
		font-size: 10px;
		color: var(--fg-muted);
		padding: 1px 6px;
		background: rgba(var(--tint-rgb), 0.06);
		border-radius: 999px;
	}
	.dv-tab.is-active .dv-tab-count {
		background: var(--copper-500);
		color: var(--fg-on-accent);
	}
	.dv-tab-dot {
		width: 7px;
		height: 7px;
		border-radius: 50%;
		background: rgba(var(--tint-rgb), 0.25);
	}
	.dv-tab-dot.is-on {
		background: var(--success);
	}
	/* The page heading and its tabs. */
	.sc-head {
		display: flex;
		flex-direction: column;
		gap: 14px;
	}
	.sc-main {
		container-type: inline-size;
	}
	.sc-grid {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: 20px;
		align-items: start;
	}
	.sc-grid.is-empty {
		max-width: 620px;
	}
	/* Settings take the right-hand column; under ~900 px they follow the table. */
	@container (min-width: 900px) {
		.sc-grid.has-panel {
			grid-template-columns: minmax(0, 1fr) 380px;
		}
	}
	.sc-col {
		display: flex;
		flex-direction: column;
		gap: 16px;
		min-width: 0;
	}
	.sc-card {
		background: var(--bg-surface);
		border: 1px solid rgba(var(--tint-rgb), 0.06);
		border-radius: 16px;
	}
	.sc-table {
		overflow: hidden;
	}
	.sc-table-head {
		display: flex;
		align-items: center;
		gap: 12px;
		padding: 12px 12px 8px 18px;
	}
	.sc-table-head h2 {
		flex: 1;
		margin: 0;
		font: 600 16px var(--font-sans);
		color: var(--fg-1);
	}
	.sc-connect {
		display: inline-flex;
		align-items: center;
		gap: 8px;
		min-height: 40px;
		padding: 0 16px;
		border: 0;
		border-radius: var(--radius-pill);
		background: rgba(var(--copper-rgb), 0.18);
		color: var(--fg-1);
		font: 600 14px var(--font-sans);
		cursor: pointer;
	}
	.sc-connect.is-filled {
		min-height: 48px;
		padding: 0 22px;
		background: var(--copper-500);
		color: var(--fg-on-accent);
	}
	.sc-connect :global(svg) {
		font-size: 18px;
	}
	.sc-connect:focus-visible,
	.sc-back:focus-visible {
		outline: none;
		box-shadow: var(--shadow-focus);
	}
	.sc-rows {
		display: flex;
		flex-direction: column;
		container-type: inline-size;
	}
	.sc-rows > :global(.sir) {
		border-top: 1px solid rgba(var(--tint-rgb), 0.06);
	}
	/* Two scales on a wide screen: two equal columns, Dose then Brew. */
	@container (min-width: 600px) {
		.sc-rows.is-wide.is-two {
			flex-direction: row;
		}
		.sc-rows.is-wide.is-two > :global(.sir) {
			flex: 1 1 0;
			min-height: 240px;
		}
		.sc-rows.is-wide.is-two > :global(.sir + .sir) {
			border-left: 1px solid rgba(var(--tint-rgb), 0.06);
		}
	}
	.sc-rows.is-wide > :global(.sir.is-hero) {
		min-height: 360px;
	}

	/* Empty: one card, one Connect. */
	.sc-empty {
		display: flex;
		flex-direction: column;
		gap: 10px;
		padding: 28px 22px 24px;
	}
	.sc-empty h2 {
		margin: 0;
		font: 400 26px/1.15 var(--font-serif);
		color: var(--fg-1);
	}
	.sc-empty p {
		max-width: 46ch;
		margin: 0;
		font: 14.5px/1.5 var(--font-sans);
		color: var(--fg-3);
	}
	.sc-empty dl {
		display: grid;
		grid-template-columns: auto 1fr;
		gap: 8px 12px;
		margin: 6px 0 8px;
		font: 14px/1.4 var(--font-sans);
	}
	.sc-empty dt {
		font-weight: 600;
		color: var(--fg-1);
	}
	.sc-empty dd {
		margin: 0;
		color: var(--fg-3);
	}

	.sc-notice {
		display: flex;
		gap: 10px;
		align-items: flex-start;
		padding: 12px 14px;
		border-radius: 14px;
		background: rgba(var(--warning-rgb), 0.1);
		color: var(--fg-2);
		font: 13.5px/1.4 var(--font-sans);
	}
	.sc-notice :global(svg) {
		flex: none;
		margin-top: 1px;
		font-size: 18px;
		color: var(--warning);
	}

	/* The brew scale weighs the dose too when there's no dose scale. */
	.sc-dosebar {
		display: flex;
		flex-direction: column;
		gap: 8px;
		margin: 4px 10px 0 0;
		padding: 12px 14px;
		border-radius: 12px;
		background: rgba(var(--tint-rgb), 0.04);
		font-family: var(--font-sans);
	}
	.sc-dosebar-row {
		display: flex;
		justify-content: space-between;
		gap: 12px;
		font-size: 14px;
		color: var(--fg-2);
	}
	.sc-dosebar-num {
		font-family: var(--font-mono);
		font-size: 13px;
		color: var(--fg-3);
		white-space: nowrap;
	}
	.sc-dosebar-track {
		height: 6px;
		overflow: hidden;
		border-radius: 6px;
		background: rgba(var(--tint-rgb), 0.08);
	}
	.sc-dosebar-track div {
		height: 100%;
		border-radius: 6px;
		background: var(--copper-500);
		transition: width 0.4s var(--ease);
	}

	/* A scale's settings beside the table. */
	.sc-panel {
		padding: 6px 20px 18px;
	}
	.sc-panel-head {
		display: flex;
		align-items: center;
		gap: 6px;
		margin: 4px -8px 0;
	}
	.sc-panel-head h2 {
		margin: 0;
		font: 600 16px var(--font-sans);
		color: var(--fg-1);
	}
	.sc-panel-head p {
		margin: 2px 0 0;
		font: 12.5px/1.4 var(--font-sans);
		color: var(--fg-3);
	}
	.sc-back {
		flex: none;
		display: inline-flex;
		align-items: center;
		justify-content: center;
		width: 44px;
		height: 44px;
		border: 0;
		border-radius: 50%;
		background: transparent;
		color: var(--fg-2);
		font-size: 20px;
		cursor: pointer;
	}
	.sc-back:hover {
		background: rgba(var(--tint-rgb), 0.06);
	}

	@media (max-width: 600px) {
		.sc-page {
			padding: 0 0 24px;
			gap: 0;
		}
		.sc-pbody {
			display: flex;
			flex-direction: column;
			gap: 16px;
			padding: 16px var(--page-pad-x) 0;
		}
		.sc-card {
			border: 0;
			border-radius: 20px;
		}
	}
	@media (prefers-reduced-motion: reduce) {
		.sc-dosebar-track div {
			transition: none;
		}
	}
</style>
