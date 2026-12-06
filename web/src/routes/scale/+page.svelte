<script lang="ts">
	import ArrowClockwiseIcon from 'phosphor-svelte/lib/ArrowClockwiseIcon';
	import ArrowCounterClockwiseIcon from 'phosphor-svelte/lib/ArrowCounterClockwiseIcon';
	import BatteryHighIcon from 'phosphor-svelte/lib/BatteryHighIcon';
	import CheckCircleIcon from 'phosphor-svelte/lib/CheckCircleIcon';
	import MagnifyingGlassIcon from 'phosphor-svelte/lib/MagnifyingGlassIcon';
	import PlugsIcon from 'phosphor-svelte/lib/PlugsIcon';
	import PowerIcon from 'phosphor-svelte/lib/PowerIcon';
	import SlidersHorizontalIcon from 'phosphor-svelte/lib/SlidersHorizontalIcon';
	import SpeakerHighIcon from 'phosphor-svelte/lib/SpeakerHighIcon';
	import TimerIcon from 'phosphor-svelte/lib/TimerIcon';
	import XIcon from 'phosphor-svelte/lib/XIcon';
	/**
	 * Devices — the `/scale` route (#488): tabs Scale | Grinder, the tab in the
	 * URL (`?tab=grinder`; none = Scale, see `devicesHref`). The Grinder tab is
	 * `GrinderTab`; the rest of this file is the Scale tab, unchanged.
	 *
	 * Scale tab: the calm, focused weighing view, ported from
	 * `ScalePage` in `scale-page.jsx`.
	 *
	 * Header (scale name / status / battery / firmware + Re-pair), the giant
	 * live weight hero (flashes copper on tare), Tare + Reset-peak / Start-timer
	 * buttons, a dose-helper progress track, a Quick-settings block and a
	 * recent-activity log.
	 *
	 * ## Real vs. stubbed
	 *
	 * **Real** — the scale is well-supported by the core, so this page is wired
	 * for real. The weight hero, battery, firmware, serial, name and connection
	 * status all read `lib/state`'s `UiSnapshot`; the hero is formatted in the
	 * Settings weight unit. The hero's sub-line shows the scale's own decoded
	 * built-in timer and native flow rate. Tare calls `app.tareScale()`;
	 * Re-pair calls `app.connectScale()`. The Quick-settings controls that map
	 * onto real scale capabilities — flow-smoothing, auto-sleep (↔ standby),
	 * beeper volume, anti-mistouch, mode, auto-stop — drive `CremaApp`'s two-way
	 * config setters, gated on `scaleCapabilities`. The recent-activity log is
	 * the shared `UiSnapshot.eventLog`.
	 *
	 * Reset-peak and Start-timer call the scale's native commands
	 * (`app.resetScalePeaks()` / `app.startTimer()`); the dose target tracks the
	 * active profile. The auto-tare / stop-on-weight brew-behaviour toggles have
	 * moved to Settings → Brew defaults.
	 */
	import { bleStateLabel } from '#lib/ble/index.js';
	import { getCremaAppContext } from '#lib/shell/app-context.js';
	import { getProfileStore } from '#lib/profiles/index.js';
	import { getSettingsStore, convertWeight, formatWeight } from '#lib/settings/index.js';
	import { phoneLayout } from '#lib/shell/phone.svelte.js';
	import { setPhoneDevicesOpen, usePhoneBar } from '#lib/shell/phone-bar.svelte.js';
	import ArrowsClockwiseIcon from 'phosphor-svelte/lib/ArrowsClockwiseIcon';
	import BluetoothIcon from 'phosphor-svelte/lib/BluetoothIcon';
	import GearSixIcon from 'phosphor-svelte/lib/GearSixIcon';
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import FunnelIcon from 'phosphor-svelte/lib/FunnelIcon';
	import ScalesIcon from 'phosphor-svelte/lib/ScalesIcon';
	import PhoneTabs from '#lib/shell/PhoneTabs.svelte';
	import GrinderTab from '#lib/components/grinders/GrinderTab.svelte';
	import { devicesHref, devicesTabOf, type DevicesTab } from '#lib/components/grinders/devices-link.js';
	import { getBeanStore } from '#lib/bean/store.svelte.js';
	import ScaleButtonsSection from '#lib/components/scale/ScaleButtonsSection.svelte';
	import DoseScaleCard from '#lib/components/scale/DoseScaleCard.svelte';
	import DoseRoleSheet from '#lib/components/scale/DoseRoleSheet.svelte';
	import ArrowsLeftRightIcon from 'phosphor-svelte/lib/ArrowsLeftRightIcon';
	import { NO_DOSE_SCALE } from '#lib/state/ui-state.svelte.js';
	import { readLastDevices, supportsLaunchReconnect } from '#lib/ble/launch-reconnect.js';
	import { scaleLabel } from '#lib/scale/dose-scale.js';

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

	/** The reactive preference bundle — `prefs.weightUnit` drives the display-unit row. */
	const prefs = $derived(settings.current);

	/** The shared orchestrator, or `null` while the wasm core loads. */
	const app = $derived(ctx().app);

	/**
	 * Set the connected scale's on-display weight unit. Bound to the global
	 * `Settings.weightUnit`, so toggling here mirrors the Display section.
	 * `refreshScaleLcd` re-emits the per-scale unit/LCD packet — itself
	 * capability-gated, so it's a no-op on scales without a software-set
	 * unit (the row is only shown when one of those capabilities is present).
	 */
	async function setLcdUnit(unit: 'g' | 'oz'): Promise<void> {
		settings.set('weightUnit', unit);
		if (!app) return;
		await app.applyWeightUnitPref(unit);
		await app.refreshScaleLcd();
	}
	/** The reactive UI snapshot — the screen renders off this. */
	const snap = $derived(app?.state.current ?? null);

	/** The scale's coarse connection state. */
	const scaleState = $derived(snap?.scaleState ?? 'idle');
	/** Whether a scale link is up (subscribed and streaming). */
	const connected = $derived(scaleState === 'ready');
	/** The connected scale's advertised name, or a placeholder. */
	const scaleName = $derived(snap?.scaleName ?? (connected ? 'Scale' : 'No scale'));
	/** The latest scale weight, grams, or `null` before the first reading. */
	const weightG = $derived(snap?.scaleWeight ?? null);
	/** The scale's battery charge, %, or `null`. */
	const battery = $derived(snap?.scaleBattery ?? null);
	/** The scale's firmware version string, or `null`. */
	const firmware = $derived(snap?.scaleFirmware ?? null);
	/** The scale's serial number, or `null`. */
	const serial = $derived(snap?.scaleSerial ?? null);
	/** What the connected scale can do — gates the config controls. */
	const caps = $derived(snap?.scaleCapabilities ?? null);
	/**
	 * The scale's buttons reach Crema (`capabilities.buttons`, never the model
	 * name): the "Scale buttons" section shows. A Decent Scale reports them
	 * after its first press.
	 */
	const buttonLayout = $derived(connected ? (caps?.buttons ?? null) : null);

	// ── The dose scale (#666) ────────────────────────────────────────────
	const dose = $derived(snap?.doseScale ?? NO_DOSE_SCALE);
	/** A dose scale is remembered or coming up: this page shows two roles. */
	const dual = $derived(dose.remembered || dose.state !== 'idle');
	/** The remembered devices, re-read whenever a link moves (connect, swap, forget). */
	const remembered = $derived.by(() => {
		void scaleState;
		void dose.state;
		void dose.remembered;
		return readLastDevices();
	});
	/** The browser can't reconnect a remembered scale by itself: Devices offers Reconnect. */
	const manualReconnect = $derived(
		typeof navigator === 'undefined' || !supportsLaunchReconnect(navigator.bluetooth)
	);
	const cupBusy = $derived(
		scaleState === 'connecting' || scaleState === 'subscribing' || scaleState === 'reconnecting'
	);
	/** "Reconnect cup scale": remembered, down, and the browser won't bring it back. */
	const showCupReconnect = $derived(
		manualReconnect && remembered.scale !== null && !connected && !cupBusy
	);
	/** Swap roles: both scales remembered. */
	const canSwap = $derived(remembered.scale !== null && remembered['dose-scale'] !== null);
	const cupName = $derived(snap?.scaleName ?? remembered.scale?.name ?? 'Cup scale');
	const doseName = $derived(dose.name ?? remembered['dose-scale']?.name ?? 'Dose scale');
	/** The connected scale's model, the button map's key. */
	const scaleModel = $derived(snap?.scaleModel ?? null);
	/** The shared event log — the recent-activity feed. */
	const eventLog = $derived(snap?.eventLog ?? []);

	// ── Decoded-but-unshown scale data (F1) ──────────────────────────────
	/** The scale's own built-in-timer reading, ms, or `null` when not reported. */
	const timerMs = $derived(snap?.scaleTimer ?? null);
	/** The scale's own native mass-flow rate, g/s, or `null` when not reported. */
	const deviceFlow = $derived(snap?.scaleFlow ?? null);
	/** The built-in timer formatted `M:SS`, or a dash before the first reading. */
	const timerLabel = $derived.by(() => {
		if (timerMs == null) return '–';
		const totalS = Math.floor(timerMs / 1000);
		const m = Math.floor(totalS / 60);
		const s = totalS % 60;
		return `${m}:${s.toString().padStart(2, '0')}`;
	});

	// ── Beeper volume (F2) ───────────────────────────────────────────────
	/** The scale's live beeper-volume step — two-way through `CremaApp`. */
	const scaleVolume = $derived(snap?.scaleVolume ?? 0);
	/** Set the scale's beeper volume by step (two-way; stream-confirmed). */
	function setVolume(level: number): void {
		if (caps?.volume) app?.setScaleVolume(level);
	}

	/** A human label for the coarse connection state. */
	const statusLabel = $derived(bleStateLabel(scaleState));

	// Android's Scale bar: reconnect until a scale is paired, then the gear.
	// The Grinder tab has only the gear.
	usePhoneBar(() => ({
		actions: [
			...(connected || tab === 'grinder'
				? []
				: [
						{
							id: 'connect',
							label: 'Connect scale',
							icon: ArrowsClockwiseIcon,
							haspopup: 'dialog' as const,
							onclick: () => setPhoneDevicesOpen(true)
						}
					]),
			'settings' as const
		]
	}));

	// ── Tare-flash ───────────────────────────────────────────────────────
	/** When true, the hero readout flashes copper (a 600 ms pulse after a tare). */
	let tarePulse = $state(false);
	let pulseTimer: ReturnType<typeof setTimeout> | undefined;

	/** Tare the connected scale and flash the hero readout. */
	function tare(): void {
		if (!app) return;
		void app.tareScale();
		tarePulse = true;
		clearTimeout(pulseTimer);
		pulseTimer = setTimeout(() => (tarePulse = false), 600);
	}

	// Cancel a pending tare-flash timeout if the component is torn down before
	// it fires — otherwise the callback runs against a destroyed component.
	$effect(() => () => clearTimeout(pulseTimer));

	/** Connect / re-pair a scale — a Web-Bluetooth gesture handler. */
	function repair(): void {
		void app?.connectScale();
	}

	// ── Dose helper ──────────────────────────────────────────────────────
	// The target is the next cup's dose as the core resolves it (#639, #662):
	// this cup's, else the profile's, else the app default — the same value
	// Brew shows.
	const activeProfile = $derived(
		profiles.activeId ? profiles.get(profiles.activeId) : undefined
	);
	/** The dose target the helper aims at, grams. */
	const targetDose = $derived(
		app?.resolvedCup?.dose.value ?? activeProfile?.dose ?? getSettingsStore().current.defaultDoseG
	);
	/** The active profile's name, for the dose-helper caption. */
	const targetProfileName = $derived(activeProfile?.name ?? snap?.activeProfileName ?? null);

	/** Signed difference between the live weight and the dose target, grams. */
	const delta = $derived((weightG ?? 0) - targetDose);
	/** Whether the live weight is within 0.1 g of the target. */
	const within = $derived(weightG != null && Math.abs(delta) < 0.1);
	/** Whether the live weight is wildly off the target. */
	const tooFar = $derived(weightG != null && (delta > 0.5 || delta < -2));
	/** The dose-track fill width, 0–100 %. */
	const fillPct = $derived(
		targetDose > 0 ? Math.min(100, Math.max(0, ((weightG ?? 0) / targetDose) * 100)) : 0
	);

	// ── Quick settings ───────────────────────────────────────────────────
	/** Flow-smoothing — real scale capability, two-way through `CremaApp`. */
	const flowSmoothing = $derived(snap?.scaleFlowSmoothing ?? false);
	/** Anti-mistouch — real scale capability, two-way. */
	const antiMistouch = $derived(snap?.scaleAntiMistouch ?? false);
	/** The scale's auto-standby timeout, minutes — real capability. */
	const standbyMinutes = $derived(snap?.scaleStandby ?? 0);
	/** Whether auto-standby is "on" — i.e. a non-zero timeout. */
	const autoSleepOn = $derived(standbyMinutes > 0);

	/**
	 * Whether the connected scale exposes any *adjustable* setting — drives the
	 * Quick-settings empty state so an empty card never reads as a bug. Sensor
	 * capabilities (`reports_flow` / `reports_timer`) and the heartbeat cadence
	 * don't count: they produce readouts, not controls. False when no scale is
	 * linked (`caps` is null) or a plain weight-only scale is connected.
	 */
	const hasScaleSettings = $derived(
		!!caps &&
			(caps.flow_smoothing ||
				caps.anti_mistouch ||
				caps.auto_stop ||
				!!caps.standby ||
				!!caps.volume ||
				caps.modes.length > 0 ||
				caps.can_lcd ||
				caps.can_set_unit_grams ||
				caps.can_toggle_unit ||
				caps.can_beep ||
				caps.can_power_off)
	);

	// Brew-behaviour toggles (auto-tare on shot start, stop on weight)
	// moved to Settings → Brew defaults → Shot behaviour, mirrored on
	// the Quick Controls. The Scale page surfaces only scale-capability
	// state.

	/** Toggle flow-smoothing on the scale (optimistic, then stream-confirmed). */
	function toggleFlowSmoothing(): void {
		if (caps?.flow_smoothing) app?.setScaleFlowSmoothing(!flowSmoothing);
	}

	/** Toggle anti-mistouch on the scale. */
	function toggleAntiMistouch(): void {
		if (caps?.anti_mistouch) app?.setScaleAntiMistouch(!antiMistouch);
	}

	/**
	 * Toggle auto-sleep. With no dedicated on/off flag, this maps to the
	 * standby timeout: off → 0 min, on → the capability's default (5 min,
	 * clamped to the scale's range). Two-way through `CremaApp`.
	 */
	function toggleAutoSleep(): void {
		if (!app || !caps?.standby) return;
		const range = caps.standby;
		app.setScaleStandby(autoSleepOn ? range.min : Math.max(range.min, Math.min(5, range.max)));
	}

	/** Set the scale's display/behaviour mode by wire id. */
	function setMode(id: number): void {
		app?.setScaleMode(id);
	}

	/**
	 * Auto-stop — what ends the scale's automatic mode. The conditions come
	 * from the core (`caps.auto_stop_modes`: flow stops, cup removed, and on
	 * an Ultra with firmware 4+ filter removed). One setting (`caps.auto_stop`,
	 * active = the snapshot's `scaleAutoStop`: a Mini's echo, else what Crema
	 * last set), or one per mode (`caps.auto_stop_targets`, active =
	 * `scaleAutoStopFor`).
	 */
	const autoStopModes = $derived(caps?.auto_stop_modes ?? []);

	/** Beep the scale's buzzer — a locate / test-tone ping. Capability-gated. */
	function beep(): void {
		if (caps?.can_beep) void app?.scaleBeep();
	}

	/** Power the scale off (re-power + reconnect to use it again). Capability-gated. */
	function powerOff(): void {
		if (caps?.can_power_off) void app?.powerOffScale();
	}

	// ── Reset-peak ───────────────────────────────────────────────────────
	// Wired through `core.reset_scale_peaks()` — clears the
	// shot-metrics-tracked peak weight + final weight without disturbing
	// the pressure / temperature peaks the DE1 telemetry feeds.
	function resetPeak(): void {
		void app?.resetScalePeaks();
	}
	// ── Manual scale timer (#34/#35/#36) ────────────────────────────────
	// Auto-wiring on shot start/stop is already in the orchestrator; these
	// three buttons surface manual control for milk-only sessions where
	// no shot fires. Capability-gated on `reports_timer` (the Bookoo
	// today); other scales hide the row entirely.
	const timerSupported = $derived(caps?.reports_timer === true);
	/** Whether timer commands can be issued — only over a live scale link. */
	const timerActionable = $derived(timerSupported && connected);
	/** Local "we asked it to run" hint — the scale doesn't echo timer state. */
	let timerRunning = $state(false);
	function startTimer(): void {
		if (!timerActionable) return;
		void app?.startTimer();
		timerRunning = true;
	}
	function stopTimer(): void {
		if (!timerActionable) return;
		void app?.stopTimer();
		timerRunning = false;
	}
	function resetTimer(): void {
		if (!timerActionable) return;
		void app?.resetTimer();
		timerRunning = false;
	}
	function toggleTimer(): void {
		if (timerRunning) stopTimer();
		else startTimer();
	}

	// Format the hero readout in the chosen weight unit (D1) — leading sign
	// for negatives, the magnitude converted, the unit label from the prefs.
	/** The hero readout's sign prefix. */
	const heroSign = $derived(weightG != null && weightG < 0 ? '-' : '');
	/** The hero readout's magnitude, in the chosen weight unit. */
	const heroMeasure = $derived(
		convertWeight(weightG != null ? Math.abs(weightG) : null, settings.current.weightUnit)
	);
	/** The hero readout's numeric string. */
	const heroNum = $derived(heroMeasure.value);
	/** The hero readout's unit label. */
	const heroUnit = $derived(heroMeasure.unit);
	/** The Tare button's "0" caption, in the chosen weight unit. */
	const tareZero = $derived(convertWeight(0, settings.current.weightUnit));

	// ── Activity log ─────────────────────────────────────────────────────
	/** One activity-log row, ready to render. */
	interface ActivityRow {
		/** The log line's stable, monotonic id — the `{#each}` key. */
		id: number;
		/** The `HH:mm:ss` timestamp. */
		time: string;
		/** The event message. */
		detail: string;
		/** A milestone — shot start/complete, connect — drawn brighter. */
		highlight: boolean;
		/** Routine state-transition noise — drawn dimmer. */
		muted: boolean;
	}

	/**
	 * The activity panel is **scale-only** by design — DE1 / shot / machine /
	 * MMR noise belongs on the Brew dashboard's debug overlay, not here.
	 * A log line counts as scale-related when its text mentions "scale" or
	 * "tare", or is one of the scale-specific connection lines the
	 * `ScaleManager` emits via `onStatus` (recognised scale label,
	 * subscribing, ready). Strict, case-insensitive substring match — no
	 * regex, no allocations beyond the filter.
	 */
	function isScaleEvent(text: string): boolean {
		const d = text.toLowerCase();
		return (
			d.includes('scale') ||
			d.includes('tare') ||
			d.startsWith('→ scale') ||
			d.includes('beeper') ||
			d.includes('anti-mistouch') ||
			d.includes('auto-stop mode')
		);
	}

	/**
	 * Search-filter input for the activity log. Empty matches every
	 * (already scale-filtered) line; a non-empty value matches the line
	 * text case-insensitively (no regex — one substring against
	 * `detail.toLowerCase()`). Use this to find a specific event
	 * ("connect", "disconnect", "stale", "config", …).
	 */
	let activitySearch = $state('');

	/** Every scale-related log entry, before the search filter. */
	const scaleEventLog = $derived(eventLog.filter((line) => isScaleEvent(line.text)));

	/**
	 * Map the (already scale-filtered) event log into rows, applying the
	 * search filter. Each row is tagged `highlight` (a milestone) or
	 * `muted` (routine state noise) so the feed reads at a glance.
	 */
	const activityRows = $derived.by<ActivityRow[]>(() => {
		const needle = activitySearch.trim().toLowerCase();
		return scaleEventLog
			.filter((line) => needle === '' || line.text.toLowerCase().includes(needle))
			.map((line) => {
				const d = line.text.toLowerCase();
				const highlight =
					d.includes('connected') ||
					d.includes('ready — receiving') ||
					d.includes('reconnected');
				const muted =
					d.includes('scale stale') || d.startsWith('→ scale');
				return { id: line.id, time: line.time, detail: line.text, highlight, muted };
			});
	});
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
				{ id: 'grinder', label: 'Grinder' }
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
					class={['dv-tab-dot', { 'is-on': connected }]}
					role="img"
					aria-label={connected ? 'connected' : 'not connected'}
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
		</div>
	{/if}
{/snippet}

{#snippet doseHelper()}
	<div class="sc-dose">
		<div class="sc-dose-head">
			<div>
				<div class="t-eyebrow" style="color:var(--fg-3)">Dose helper</div>
				<div class="sc-dose-title">
					{#if targetProfileName}
						Weighing for <strong>{targetProfileName}</strong> · target {formatWeight(targetDose, settings.current.weightUnit)}
					{:else}
						Target {formatWeight(targetDose, settings.current.weightUnit)}
					{/if}
				</div>
			</div>
		</div>
		<div class="sc-dose-track">
			<div class="sc-dose-fill" style="width:{fillPct}%"></div>
			<div class="sc-dose-target"></div>
			<div class="sc-dose-target-label">target</div>
		</div>
		<div class="sc-dose-status">
			{#if weightG == null}
				<span class="sc-dose-warn">Connect a scale to weigh your dose</span>
			{:else if within}
				<span class="sc-dose-ok">
					<CheckCircleIcon weight="fill" aria-hidden="true" />
					On target — {formatWeight(weightG, settings.current.weightUnit)}
				</span>
			{:else if tooFar}
				{@const dm = convertWeight(Math.abs(delta), settings.current.weightUnit)}
				<span class="sc-dose-bad">
					Way off · {delta > 0 ? '+' : '−'}{dm.value} {dm.unit}
				</span>
			{:else if delta < 0}
				<span class="sc-dose-warn">Add {formatWeight(Math.abs(delta), settings.current.weightUnit)}</span>
			{:else}
				<span class="sc-dose-warn">Remove {formatWeight(delta, settings.current.weightUnit)}</span>
			{/if}
		</div>
	</div>
{/snippet}

{#snippet settingsEmpty()}
				<div class="sc-settings-empty">
					{#if connected && caps}
						<SlidersHorizontalIcon aria-hidden="true" />
						<span>This scale reports no adjustable settings — it works as a plain weight readout.</span>
					{:else}
						<PlugsIcon aria-hidden="true" />
						<span>Connect a scale to adjust its settings — they'll appear here automatically.</span>
					{/if}
				</div>
{/snippet}

{#snippet settingsRows()}
			<!-- Filter strength → flow-smoothing (real capability) -->
			{#if caps?.flow_smoothing}
				<div class="sc-set-row">
					<div>
						<div class="sc-set-title">Flow smoothing</div>
						<div class="sc-set-sub">
							Smooths the scale's live mass-flow readout. Calmer, slower to settle.
						</div>
					</div>
					<button
						class="qmini-tog"
						class:on={flowSmoothing}
						onclick={toggleFlowSmoothing}
						aria-label="Flow smoothing"
					></button>
				</div>
			{/if}

			<!-- Anti-mistouch (real capability) -->
			{#if caps?.anti_mistouch}
				<div class="sc-set-row">
					<div>
						<div class="sc-set-title">Anti-mistouch</div>
						<div class="sc-set-sub">Ignore accidental taps on the scale's buttons.</div>
					</div>
					<button
						class="qmini-tog"
						class:on={antiMistouch}
						onclick={toggleAntiMistouch}
						aria-label="Anti-mistouch"
					></button>
				</div>
			{/if}

			<!-- Auto-stop per mode (a scale that sets it separately for each,
			     e.g. a Bookoo Ultra on firmware 4+: timing and ratio). -->
			{#if caps && (caps.auto_stop_targets ?? []).length > 0}
				{#each caps.auto_stop_targets as t (t.id)}
					<div class="sc-set-row">
						<div>
							<div class="sc-set-title" id="sc-autostop-{t.id}">Auto-stop · {t.name} mode</div>
							<div class="sc-set-sub">
								What ends the scale's automatic {t.name.toLowerCase()} mode. The scale doesn't
								report it back, so this shows what Crema last set.
							</div>
						</div>
						<div class="st-segment" role="group" aria-labelledby="sc-autostop-{t.id}">
							{#each autoStopModes as o (o.id)}
								<button
									type="button"
									class:is-active={snap?.scaleAutoStopFor[t.id] === o.id}
									aria-pressed={snap?.scaleAutoStopFor[t.id] === o.id}
									onclick={() => app?.setScaleAutoStopFor(t.id, o.id)}>{o.name}</button
								>
							{/each}
						</div>
					</div>
				{/each}
			{:else if caps?.auto_stop}
				<div class="sc-set-row">
					<div>
						<div class="sc-set-title" id="sc-autostop">Auto-stop</div>
						<div class="sc-set-sub">
							What ends the scale's automatic mode and stops its timer.
						</div>
					</div>
					<div class="st-segment" role="group" aria-labelledby="sc-autostop">
						{#each autoStopModes as o (o.id)}
							<button
								type="button"
								class:is-active={snap?.scaleAutoStop === o.id}
								aria-pressed={snap?.scaleAutoStop === o.id}
								onclick={() => app?.setScaleAutoStop(o.id)}>{o.name}</button
							>
						{/each}
					</div>
				</div>
			{/if}

			<!-- Auto-sleep ↔ standby timeout (real capability) -->
			{#if caps?.standby}
				<div class="sc-set-row">
					<div>
						<div class="sc-set-title">Auto-sleep</div>
						<div class="sc-set-sub">
							{#if autoSleepOn}
								Sleeps after {standbyMinutes} min of no activity.
							{:else}
								Put the scale to sleep after a few minutes of no activity.
							{/if}
						</div>
					</div>
					<button
						class="qmini-tog"
						class:on={autoSleepOn}
						onclick={toggleAutoSleep}
						aria-label="Auto-sleep"
					></button>
				</div>
			{/if}

			<!-- Beeper volume ↔ volume RangeCapability (F2 — real capability).
			     The polished page dropped this control; the volume range and
			     the live `scaleVolume` are already wired in state. -->
			{#if caps?.volume}
				<div class="sc-set-row">
					<div>
						<div class="sc-set-title" id="sc-volume-title">Beeper volume</div>
						<div class="sc-set-sub">How loud the scale's button / target tones are.</div>
					</div>
					<!-- Selected state + group name (final review 07 N3). -->
					<div class="st-segment" role="group" aria-labelledby="sc-volume-title">
						{#each Array.from( { length: caps.volume.max - caps.volume.min + 1 }, (_, i) => caps.volume!.min + i ) as step (step)}
							<button
								type="button"
								class:is-active={scaleVolume === step}
								aria-pressed={scaleVolume === step}
								onclick={() => setVolume(step)}>{step}</button
							>
						{/each}
					</div>
				</div>
			{/if}

			<!-- Display mode (real capability — when the scale exposes modes) -->
			{#if caps && caps.modes.length > 0}
				<div class="sc-set-row">
					<div>
						<div class="sc-set-title" id="sc-mode-title">Display mode</div>
						<div class="sc-set-sub">Switches the scale's on-device display / behaviour.</div>
					</div>
					<div class="st-segment" role="group" aria-labelledby="sc-mode-title">
						{#each caps.modes as m (m.id)}
							<button
								type="button"
								class:is-active={snap?.scaleActiveMode === m.id}
								aria-pressed={snap?.scaleActiveMode === m.id}
								onclick={() => setMode(m.id)}>{m.name}</button
							>
						{/each}
					</div>
				</div>
			{/if}

			<!-- On-scale display unit — the scale's own LCD/readout shows the
			     user's preferred weight unit. Bound to the global
			     `Settings.weightUnit` so toggling here mirrors the Display
			     section (and vice versa). Capability-gated to scales whose
			     displayed unit is software-controlled (Decent LCD, Skale,
			     Eureka, Difluid, Hiroia …); the handler re-emits via
			     `refreshScaleLcd`, itself a no-op on scales without the
			     underlying command. -->
			{#if caps?.can_lcd || caps?.can_set_unit_grams || caps?.can_toggle_unit}
				<div class="sc-set-row">
					<div>
						<div class="sc-set-title" id="sc-unit-title">Display unit</div>
						<div class="sc-set-sub">
							What the on-scale display reads in. Mirrors the global Display
							setting.
						</div>
					</div>
					<div class="st-segment" role="group" aria-labelledby="sc-unit-title">
						<button
							type="button"
							class:is-active={prefs.weightUnit === 'g'}
							aria-pressed={prefs.weightUnit === 'g'}
							onclick={() => setLcdUnit('g')}>g</button
						>
						<button
							type="button"
							class:is-active={prefs.weightUnit === 'oz'}
							aria-pressed={prefs.weightUnit === 'oz'}
							onclick={() => setLcdUnit('oz')}>oz</button
						>
					</div>
				</div>
			{/if}

			<!-- Beep — a capability action: pulse the scale's buzzer to locate
			     it or test the tone. -->
			{#if caps?.can_beep}
				<div class="sc-set-row">
					<div>
						<div class="sc-set-title">Beep</div>
						<div class="sc-set-sub">Pulse the scale's buzzer — handy to locate it or test the tone.</div>
					</div>
					<button type="button" class="sc-secondary" onclick={beep} disabled={!connected}>
						<SpeakerHighIcon aria-hidden="true" />Beep
					</button>
				</div>
			{/if}

			<!-- Power off — a capability action; last in the list since it ends
			     the session (re-power the scale + reconnect to use it again). -->
			{#if caps?.can_power_off}
				<div class="sc-set-row">
					<div>
						<div class="sc-set-title">Power off</div>
						<div class="sc-set-sub">Turn the scale off. You'll need to power it back on to reconnect.</div>
					</div>
					<button
						type="button"
						class="sc-secondary sc-set-danger"
						onclick={powerOff}
						disabled={!connected}
					>
						<PowerIcon aria-hidden="true" />Power off
					</button>
				</div>
			{/if}
{/snippet}

{#snippet activityLog()}
		<div class="sc-activity">
			<div class="sc-activity-head">
				<span>Recent activity</span>
				<span class="sc-activity-count">{activityRows.length} / {scaleEventLog.length}</span>
			</div>
			<div class="sc-activity-search">
				<MagnifyingGlassIcon class="sc-activity-search-icon" aria-hidden="true" />
				<input
					type="search"
					placeholder="Filter the log…"
					aria-label="Filter activity log"
					bind:value={activitySearch}
				/>
				{#if activitySearch.length > 0}
					<button
						type="button"
						class="sc-activity-search-clear"
						aria-label="Clear filter"
						onclick={() => (activitySearch = '')}
					>
						<XIcon aria-hidden="true" />
					</button>
				{/if}
			</div>
			<div class="sc-activity-list">
				{#if activityRows.length === 0}
					<div class="sc-activity-empty">
						{scaleEventLog.length === 0
							? 'No scale activity yet — connect a scale to begin.'
							: `No scale entries match "${activitySearch}".`}
					</div>
				{:else}
					{#each activityRows as row (row.id)}
						<div class="sc-arow" class:is-hl={row.highlight} class:is-muted={row.muted}>
							<div class="sc-arow-t">{row.time}</div>
							<div class="sc-arow-detail">{row.detail}</div>
						</div>
					{/each}
				{/if}
			</div>
		</div>
{/snippet}

{#snippet roleActions(phone: boolean)}
	{#if (showCupReconnect && !phone) || canSwap}
		<div class="sc-roles">
			<!-- The phone's "Connect scale" already covers a cup scale that's down. -->
			{#if showCupReconnect && !phone}
				<button type="button" class="sc-secondary" onclick={() => void app?.connectScale()}>
					<BluetoothIcon aria-hidden="true" /> Reconnect cup scale
				</button>
			{/if}
			{#if canSwap}
				<button type="button" class="sc-secondary" onclick={() => void app?.swapScaleRoles()}>
					<ArrowsLeftRightIcon aria-hidden="true" /> Swap roles
				</button>
			{/if}
		</div>
	{/if}
{/snippet}

{#snippet doseCard(phone: boolean)}
	<DoseScaleCard
		{dose}
		rememberedName={remembered['dose-scale']?.name ?? null}
		rememberedId={remembered['dose-scale']?.id ?? null}
		weightUnit={prefs.weightUnit}
		{manualReconnect}
		{phone}
		onAdd={() => void app?.connectDoseScale()}
		onReconnect={() => void app?.connectDoseScale()}
		onTare={() => void app?.tareDoseScale()}
		onFill={(on) => void app?.setDoseFillBrew(on)}
		onDisconnect={() => void app?.forgetDoseScale()}
	/>
{/snippet}

{#snippet phoneScale()}
	<!-- Android's `PhoneScaleScreen`: the status, the hero, then Connect scale,
	     or the tools and settings once one is paired. Guided brews run from
	     Brew's Manual mode (brew modes §3). -->
		<div class="sc-pbody">
			<div class="sc-pstatus">
				<div class="sc-pstatus-name">{connected ? scaleName : 'No scale connected'}</div>
				<div class="sc-pstatus-sub">
					{#if connected}
						{[
							statusLabel,
							battery != null ? `${Math.round(battery)}%` : null,
							firmware ? `Firmware ${firmware}` : null,
							serial ? `SN ${serial}` : null
						]
							.filter(Boolean)
							.join(' · ')}
					{:else}
						Pair a scale to weigh your dose and stop shots by weight.
					{/if}
				</div>
			</div>

			<div class="sc-phero">
				<div class={['sc-phero-num', { 'is-on': connected, 'is-tare': tarePulse }]}>
					{connected ? `${heroSign}${heroNum}` : tareZero.value}
				</div>
				<div class="sc-phero-unit">{heroUnit === 'g' ? 'grams' : heroUnit}</div>
				<div class="sc-ppill">
					<i class={{ 'is-on': connected }}></i>
					{#if connected}
						Live · timer {timerLabel}{#if deviceFlow != null} · {deviceFlow.toFixed(1)} g/s{/if}
					{:else}
						No scale connected
					{/if}
				</div>
			</div>

			{#if connected}
				<div class="sc-pactions">
					<button type="button" class="sc-pbtn is-primary" onclick={tare}>Tare</button>
					<button type="button" class="sc-pbtn" aria-label="Reset peak" onclick={resetPeak}>
						<ArrowCounterClockwiseIcon aria-hidden="true" /> Peak
					</button>
					{#if timerSupported}
						<button
							type="button"
							class="sc-pbtn"
							aria-label={timerRunning ? 'Stop timer' : 'Start timer'}
							disabled={!timerActionable}
							onclick={toggleTimer}
						>
							<TimerIcon aria-hidden="true" /> {timerRunning ? 'Stop' : 'Timer'}
						</button>
						<button
							type="button"
							class="sc-pbtn is-icon"
							aria-label="Reset scale timer"
							disabled={!timerActionable}
							onclick={resetTimer}
						>
							<ArrowClockwiseIcon aria-hidden="true" />
						</button>
					{/if}
				</div>
				{@render doseHelper()}
				<h2 class="t-eyebrow sc-peye">Scale settings</h2>
				<div class="sc-settings">
					{#if !hasScaleSettings}{@render settingsEmpty()}{/if}
					{@render settingsRows()}
				</div>
				{#if buttonLayout && scaleModel}
					<ScaleButtonsSection layout={buttonLayout} model={scaleModel} phone />
				{/if}
			{:else}
				<div class="sc-pconnect">
					<button type="button" class="sc-pcta" onclick={() => setPhoneDevicesOpen(true)}>
						<BluetoothIcon aria-hidden="true" /> Connect scale
					</button>
					<p>Acaia, Bookoo, Decent, Felicita and more pair automatically.</p>
				</div>
				<h2 class="t-eyebrow sc-peye">Scale settings</h2>
				<div class="sc-pnone">
					<span class="sc-pnone-glyph"><GearSixIcon aria-hidden="true" /></span>
					<strong>No settings yet</strong>
					<p>
						Connect a scale to adjust its settings — they'll appear here automatically, based on what
						the scale supports.
					</p>
				</div>
			{/if}
			{#if canSwap}
				<div class="sc-proles">{@render roleActions(true)}</div>
			{/if}
			{@render doseCard(true)}
			{#if connected || scaleEventLog.length > 0}
				<h2 class="t-eyebrow sc-peye">Recent activity</h2>
				{@render activityLog()}
			{/if}
		</div>
{/snippet}

<div class="qcontain sc-page">
	{#if phoneLayout.current}
		<h1 class="phone-bar-title">Devices</h1>
		{@render deviceTabs()}
		{#if tab === 'grinder'}
			<GrinderTab />
		{:else}
			{@render phoneScale()}
		{/if}
	{:else if tab === 'grinder'}
		<GrinderTab tabs={deviceTabs} />
	{:else}
	<!-- Header strip -->
	<div class="sc-head">
		<div>
			<div class="t-eyebrow" style="color:var(--fg-3)">{dual ? 'Cup scale' : 'Connected scale'}</div>
			<!-- The h1 names the screen; the device name follows (final review
			     07 N12e: it read "No scale" as the page heading). -->
			<h1 class="t-page-title sc-head-name"><span class="sr-only">Devices, scale:</span> {scaleName}</h1>
			<div class="sc-head-meta">
				<span
					class="sc-dot"
					style="background:{connected ? 'var(--success)' : 'rgba(var(--tint-rgb), 0.25)'}"
				></span>
				<span>{statusLabel}</span>
				{#if battery != null}
					<span class="sc-sep">·</span>
					<BatteryHighIcon aria-hidden="true" />
					<span>{Math.round(battery)}%</span>
				{/if}
				{#if firmware}
					<span class="sc-sep">·</span>
					<span>Firmware {firmware}</span>
				{/if}
				{#if serial}
					<span class="sc-sep">·</span>
					<span>SN {serial}</span>
				{/if}
			</div>
		</div>
		<!-- Pair/Re-pair lives in Settings → Machine → Peripherals → Scale
		     now, alongside the Grinder peripheral row. The Scale page hero
		     stays focused on the live readout; pairing is a setup-once
		     action that belongs in settings. With two scales, Swap roles and
		     (where the browser can't reconnect by itself) Reconnect sit here. -->
		{@render roleActions(false)}
	</div>

	{@render deviceTabs()}

	<!-- Live readout hero -->
	<div class="sc-hero">
		<div class="sc-readout">
			<div class="sc-readout-num" class:is-tare={tarePulse}>
				<span class="sc-sign">{heroSign}</span>
				<span>{heroNum}</span>
				<span class="sc-unit">{heroUnit}</span>
			</div>
			<div class="sc-readout-sub">
				{#if connected}
					<!-- F1: the scale's own decoded timer + native flow rate. The
					     core surfaces both on every ScaleReading; the polished page
					     never showed them. -->
					<span>live</span>
					<span class="sc-sub-sep">·</span>
					<span>timer {timerLabel}</span>
					{#if deviceFlow != null}
						<span class="sc-sub-sep">·</span>
						<span>{deviceFlow.toFixed(1)} g/s</span>
					{/if}
				{:else}
					no scale connected
				{/if}
			</div>
		</div>

		<div class="sc-actions">
			<button class="sc-tare" onclick={tare} disabled={!connected}>
				<span class="sc-tare-label">Tare</span>
				<span class="sc-tare-num">{tareZero.value}<em>{tareZero.unit}</em></span>
			</button>
			<button class="sc-secondary" onclick={resetPeak}>
				<ArrowClockwiseIcon aria-hidden="true" />
				<span>Reset peak</span>
			</button>
			{#if timerSupported}
				<!-- Manual scale-timer controls — surface for milk-only
				     sessions where the shot-state auto-wiring doesn't fire.
				     The toggle is the primary affordance; Reset zeroes
				     the count without changing the run state. Both are
				     disabled when the link is down. -->
				<div class="sc-timer-row">
					<button
						class="sc-secondary sc-timer-toggle"
						onclick={toggleTimer}
						disabled={!timerActionable}
					>
						<TimerIcon aria-hidden="true" />
						<span>{timerRunning ? 'Stop timer' : 'Start timer'}</span>
					</button>
					<button
						class="sc-secondary sc-timer-reset"
						onclick={resetTimer}
						disabled={!timerActionable}
						aria-label="Reset scale timer"
					>
						<ArrowCounterClockwiseIcon aria-hidden="true" />
						<span>Reset</span>
					</button>
				</div>
			{/if}
		</div>
	</div>

	<!-- Dose helper -->
	{@render doseHelper()}

	<!-- The dose scale (#666): its own card beside the cup scale's readout. -->
	{@render doseCard(false)}

	<!-- The scale's own buttons (scale-buttons.md), when they reach Crema. -->
	{#if buttonLayout && scaleModel}
		<ScaleButtonsSection layout={buttonLayout} model={scaleModel} />
	{/if}

	<!-- Settings + Recent activity -->
	<div class="sc-bottom">
		<div class="sc-settings">
			<div class="sc-settings-head">Quick settings</div>

			<!-- Empty state — settings are capability-gated, so a scale with no
			     adjustable features (or no scale at all) would otherwise leave
			     this card blank and looking broken. Spell out why. -->
			{#if !hasScaleSettings}{@render settingsEmpty()}{/if}

			{@render settingsRows()}

			<!-- Auto-tare + stop-on-weight live in Settings → Brew defaults
			     → Shot behaviour, mirrored on the Quick Controls. -->
		</div>

		{@render activityLog()}
	</div>
	{/if}
</div>

{#if dose.askRole && app}
	<DoseRoleSheet
		cupLabel={scaleLabel(cupName, snap?.scaleSerial ?? null, remembered.scale?.id ?? null)}
		{cupName}
		cupWeight={weightG}
		doseLabel={scaleLabel(doseName, null, dose.deviceId ?? remembered['dose-scale']?.id ?? null)}
		{doseName}
		doseWeight={dose.weight}
		weightUnit={prefs.weightUnit}
		onConfirm={(doseIsNew) => void app?.confirmDoseRole(doseIsNew)}
		onNotNow={() => void app?.dismissDoseRole()}
	/>
{/if}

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
	/* Header */
	.sc-head {
		display: flex;
		align-items: flex-start;
		justify-content: space-between;
		gap: 20px;
	}
	/* Page title uses the shared .t-page-title role; only the layout nudge
	   is screen-specific. */
	.sc-head-name {
		margin-top: 2px;
	}
	.sc-head-meta {
		display: flex;
		align-items: center;
		gap: 10px;
		font-family: var(--font-sans);
		font-size: 12px;
		color: var(--fg-3);
		margin-top: 6px;
	}
	.sc-head-meta :global(svg) {
		font-size: 14px;
	}
	.sc-sep {
		color: var(--fg-muted);
	}
	.sc-dot {
		width: 8px;
		height: 8px;
		border-radius: 50%;
		display: inline-block;
		box-shadow: 0 0 0 2.5px rgba(107, 140, 95, 0.2);
	}

	/* st-segment ported from the design's settings kit. The .st-btn family
	   is shared globally — see settings-page.css. */
	.st-segment {
		display: inline-flex;
		background: rgba(var(--tint-rgb), 0.04);
		border-radius: var(--radius-pill);
		padding: 3px;
	}
	.st-segment > button {
		background: transparent;
		border: 0;
		font-family: var(--font-sans);
		font-size: 11px;
		font-weight: 500;
		color: var(--fg-3);
		padding: 5px 12px;
		border-radius: 999px;
		cursor: pointer;
		transition: all var(--dur-1) var(--ease);
	}
	.st-segment > button.is-active {
		background: var(--copper-500);
		color: var(--fg-on-accent);
	}

	/* Live readout hero */
	.sc-hero {
		display: grid;
		grid-template-columns: 1fr 320px;
		gap: 28px;
		align-items: stretch;
	}
	.sc-readout {
		display: flex;
		flex-direction: column;
		justify-content: center;
		align-items: flex-start;
		background: var(--bg-surface);
		border: 1px solid rgba(var(--tint-rgb), 0.06);
		border-radius: var(--radius-lg, 14px);
		padding: 36px 44px;
		position: relative;
		overflow: hidden;
	}
	.sc-readout-num {
		display: flex;
		align-items: baseline;
		gap: 8px;
		font-family: var(--font-mono);
		font-variant-numeric: tabular-nums;
		font-size: 132px;
		font-weight: 300;
		color: var(--fg-1);
		letter-spacing: -0.04em;
		line-height: 1;
		transition: color 240ms var(--ease);
	}
	.sc-readout-num.is-tare {
		color: var(--fg-accent);
	}
	.sc-sign {
		font-size: 80px;
		opacity: 0.6;
		margin-right: -8px;
	}
	.sc-readout-num .sc-unit {
		font-size: 32px;
		font-weight: 400;
		color: var(--fg-muted);
		letter-spacing: 0;
	}
	.sc-readout-sub {
		font-family: var(--font-sans);
		font-size: 11px;
		font-weight: 500;
		letter-spacing: var(--track-allcaps);
		text-transform: uppercase;
		color: var(--fg-muted);
		margin-top: 18px;
	}
	.sc-sub-sep {
		color: var(--fg-muted);
		margin: 0 2px;
	}

	.sc-roles {
		display: flex;
		flex-wrap: wrap;
		gap: 10px;
		align-items: center;
	}
	.sc-proles {
		margin: 4px 0 12px;
	}
	.sc-actions {
		display: flex;
		flex-direction: column;
		gap: 12px;
	}
	.sc-tare {
		display: flex;
		flex-direction: column;
		align-items: flex-start;
		gap: 6px;
		flex: 1 1 auto;
		background: var(--copper-500);
		border: 0;
		border-radius: var(--radius-md);
		color: var(--fg-on-accent);
		cursor: pointer;
		padding: 24px 28px;
		transition:
			background var(--dur-1) var(--ease),
			transform 80ms var(--ease);
		text-align: left;
	}
	.sc-tare:hover:not(:disabled) {
		background: var(--copper-600);
	}
	.sc-tare:active:not(:disabled) {
		transform: scale(0.99);
	}
	.sc-tare:disabled {
		opacity: 0.4;
		cursor: not-allowed;
	}
	.sc-tare-label {
		font-family: var(--font-sans);
		font-size: 12px;
		font-weight: 700;
		letter-spacing: var(--track-allcaps);
		text-transform: uppercase;
	}
	.sc-tare-num {
		font-family: var(--font-mono);
		font-variant-numeric: tabular-nums;
		font-size: 44px;
		font-weight: 400;
		line-height: 1;
		margin-top: 4px;
	}
	.sc-tare-num em {
		font-style: normal;
		font-size: 18px;
		opacity: 0.6;
		margin-left: 3px;
	}
	.sc-secondary {
		display: inline-flex;
		align-items: center;
		justify-content: flex-start;
		gap: 8px;
		background: rgba(var(--tint-rgb), 0.04);
		border: 1px solid rgba(var(--tint-rgb), 0.08);
		border-radius: var(--radius-sm);
		color: var(--fg-1);
		cursor: pointer;
		padding: 12px 16px;
		font-family: var(--font-sans);
		font-size: 13px;
	}
	.sc-secondary:hover {
		background: rgba(var(--tint-rgb), 0.08);
	}
	.sc-secondary :global(svg) {
		font-size: 14px;
	}
	.sc-secondary:disabled {
		opacity: 0.45;
		cursor: not-allowed;
	}
	/* Power-off: a destructive action — stays neutral until hovered, then reds. */
	.sc-set-danger:hover:not(:disabled) {
		background: rgba(var(--danger-rgb), 0.12);
		border-color: rgba(var(--danger-rgb), 0.4);
		color: var(--danger);
	}
	.sc-timer-row {
		display: flex;
		gap: 8px;
	}
	.sc-timer-row > .sc-timer-toggle {
		flex: 1 1 auto;
	}
	.sc-timer-row > .sc-timer-reset {
		flex: 0 0 auto;
	}

	/* Dose helper */
	.sc-dose {
		background: var(--bg-surface);
		border: 1px solid rgba(var(--tint-rgb), 0.06);
		border-radius: var(--radius-lg, 14px);
		padding: 22px 24px 24px;
	}
	.sc-dose-head {
		display: flex;
		align-items: flex-end;
		justify-content: space-between;
		gap: 16px;
		margin-bottom: 16px;
	}
	.sc-dose-title {
		font-family: var(--font-sans);
		font-size: 14px;
		color: var(--fg-1);
		margin-top: 2px;
	}
	.sc-dose-title strong {
		font-weight: 600;
	}
	.sc-dose-track {
		position: relative;
		height: 10px;
		background: rgba(var(--tint-rgb), 0.05);
		border-radius: 999px;
		overflow: visible;
	}
	.sc-dose-fill {
		position: absolute;
		left: 0;
		top: 0;
		bottom: 0;
		background: var(--copper-500);
		border-radius: 999px;
		transition: width 240ms var(--ease);
	}
	.sc-dose-target {
		position: absolute;
		left: 100%;
		top: -2px;
		bottom: -2px;
		width: 2px;
		background: var(--ink-50);
		transform: translateX(-1px);
	}
	.sc-dose-target-label {
		position: absolute;
		right: 0;
		top: 16px;
		font-family: var(--font-sans);
		font-size: 10px;
		letter-spacing: var(--track-allcaps);
		text-transform: uppercase;
		color: var(--fg-muted);
		font-weight: 600;
	}
	.sc-dose-status {
		margin-top: 24px;
		font-family: var(--font-sans);
		font-size: 14px;
	}
	.sc-dose-ok {
		color: var(--success);
		display: inline-flex;
		align-items: center;
		gap: 6px;
	}
	.sc-dose-ok :global(svg) {
		font-size: 16px;
	}
	.sc-dose-warn {
		color: var(--fg-accent);
	}
	.sc-dose-bad {
		color: var(--warning);
	}

	/* Bottom split */
	.sc-bottom {
		display: grid;
		grid-template-columns: 1.2fr 1fr;
		gap: 18px;
	}
	.sc-settings,
	.sc-activity {
		background: var(--bg-surface);
		border: 1px solid rgba(var(--tint-rgb), 0.06);
		border-radius: var(--radius-lg, 14px);
		padding: 20px 24px;
	}
	.sc-settings-head,
	.sc-activity-head {
		font-family: var(--font-serif);
		font-size: 18px;
		letter-spacing: -0.01em;
		color: var(--fg-1);
		margin-bottom: 12px;
		padding-bottom: 12px;
		border-bottom: 1px solid rgba(var(--tint-rgb), 0.05);
	}
	.sc-activity-head {
		display: flex;
		align-items: baseline;
		justify-content: space-between;
		gap: 12px;
	}
	.sc-activity-count {
		font-family: var(--font-mono);
		font-variant-numeric: tabular-nums;
		font-size: 11px;
		color: var(--fg-muted);
		letter-spacing: 0;
	}
	.sc-activity-search {
		position: relative;
		display: flex;
		align-items: center;
		margin-bottom: 8px;
	}
	.sc-activity-search input {
		flex: 1;
		width: 100%;
		font-family: var(--font-sans);
		font-size: 12px;
		color: var(--fg-1);
		background: rgba(var(--tint-rgb), 0.04);
		border: 1px solid rgba(var(--tint-rgb), 0.08);
		border-radius: 8px;
		padding: 7px 30px 7px 30px;
		outline: none;
		transition: border-color var(--dur-1) var(--ease), background var(--dur-1) var(--ease);
	}
	.sc-activity-search input:focus {
		border-color: rgba(var(--copper-400-rgb, 200, 130, 80), 0.6);
		background: rgba(var(--tint-rgb), 0.06);
	}
	.sc-activity-search input::placeholder {
		color: var(--fg-muted);
	}
	:global(.sc-activity-search-icon) {
		position: absolute;
		left: 9px;
		font-size: 13px;
		color: var(--fg-muted);
		pointer-events: none;
	}
	.sc-activity-search-clear {
		position: absolute;
		right: 6px;
		display: flex;
		align-items: center;
		justify-content: center;
		width: 22px;
		height: 22px;
		border: 0;
		border-radius: 6px;
		background: transparent;
		color: var(--fg-muted);
		cursor: pointer;
		font-size: 13px;
		transition: background var(--dur-1) var(--ease), color var(--dur-1) var(--ease);
	}
	.sc-activity-search-clear:hover {
		background: rgba(var(--tint-rgb), 0.08);
		color: var(--fg-1);
	}
	.sc-activity-list {
		max-height: 360px;
		overflow-y: auto;
		/* Pull the scrollbar inward a touch so the rows still feel anchored
		   to the card's right edge. */
		margin-right: -8px;
		padding-right: 8px;
	}
	.sc-set-row {
		display: grid;
		grid-template-columns: 1fr auto;
		gap: 18px;
		align-items: center;
		padding: 12px 0;
		border-bottom: 1px solid rgba(var(--tint-rgb), 0.04);
	}
	.sc-set-row:last-child {
		border-bottom: 0;
	}
	.sc-set-title {
		font-family: var(--font-sans);
		font-size: 13px;
		color: var(--fg-1);
		font-weight: 500;
	}
	.sc-set-sub {
		font-family: var(--font-sans);
		font-size: 11px;
		line-height: 1.5;
		color: var(--fg-muted);
		margin-top: 2px;
	}
	.qmini-tog:disabled {
		opacity: 0.35;
		cursor: not-allowed;
	}

	.sc-arow {
		display: grid;
		grid-template-columns: 64px 1fr;
		gap: 12px;
		align-items: baseline;
		padding: 8px 0 8px 10px;
		border-bottom: 1px solid rgba(var(--tint-rgb), 0.04);
		/* A 2px rail on the row's leading edge — neutral by default; a
		   milestone row lights it copper, routine noise leaves it transparent. */
		border-left: 2px solid transparent;
		transition: border-color var(--dur-1) var(--ease);
	}
	.sc-arow:last-child {
		border-bottom: 0;
	}
	.sc-arow-t {
		font-family: var(--font-mono);
		font-variant-numeric: tabular-nums;
		font-size: 11px;
		color: var(--fg-muted);
	}
	.sc-arow-detail {
		font-family: var(--font-sans);
		font-size: 12px;
		color: var(--fg-1);
		word-break: break-word;
	}
	/* Milestone rows — shot start/complete, auto-stop, steam — read brighter
	   with a copper rail so the eye lands on them first. */
	.sc-arow.is-hl {
		border-left-color: var(--copper-500);
	}
	.sc-arow.is-hl .sc-arow-detail {
		color: var(--fg-accent);
		font-weight: 500;
	}
	/* Routine state-transition noise recedes — dim text, no rail. */
	.sc-arow.is-muted .sc-arow-detail {
		color: var(--fg-muted);
	}
	.sc-arow.is-muted .sc-arow-t {
		color: var(--fg-muted);
	}
	.sc-activity-empty {
		padding: 20px 0;
		font-family: var(--font-sans);
		font-size: 12px;
		color: var(--fg-muted);
	}
	/* Quick-settings empty state — centred icon + line, reads as deliberate
	   (not a failed load) when the scale exposes no adjustable settings. */
	.sc-settings-empty {
		display: flex;
		flex-direction: column;
		align-items: center;
		text-align: center;
		gap: 10px;
		padding: 28px 16px 12px;
		font-family: var(--font-sans);
		font-size: 12.5px;
		line-height: 1.5;
		color: var(--fg-muted);
	}
	.sc-settings-empty :global(svg) {
		font-size: 24px;
		color: var(--fg-muted);
	}
	.sc-settings-empty span {
		max-width: 32ch;
	}

	@media (max-width: 900px) {
		.sc-hero,
		.sc-bottom {
			grid-template-columns: minmax(0, 1fr);
		}
		.sc-readout-num {
			font-size: 96px;
		}
	}
	/* Phone width: Android's Scale screen. */
	@media (max-width: 600px) {
		.sc-page {
			padding: 0 0 24px;
			gap: 0;
			overflow-y: auto;
		}
		.sc-pbody {
			display: flex;
			flex-direction: column;
			gap: 16px;
			padding: 16px var(--page-pad-x) 0;
		}
		.sc-pstatus-name {
			font-family: var(--font-sans);
			font-size: 16px;
			font-weight: 500;
			color: var(--fg-1);
		}
		.sc-pstatus-sub {
			font-family: var(--font-sans);
			font-size: 12px;
			color: var(--fg-3);
		}
		.sc-phero {
			display: flex;
			flex-direction: column;
			align-items: center;
			padding-top: 4px;
		}
		.sc-phero-num {
			font-family: var(--font-mono);
			font-size: 96px;
			font-weight: 500;
			font-variant-numeric: tabular-nums;
			line-height: 1;
			letter-spacing: -0.02em;
			color: rgba(var(--tint-rgb), 0.16);
		}
		.sc-phero-num.is-on {
			color: var(--fg-1);
		}
		.sc-phero-num.is-tare {
			color: var(--fg-accent);
		}
		.sc-phero-unit {
			margin-top: 8px;
			font-family: var(--font-sans);
			font-size: 14px;
			color: var(--fg-3);
		}
		.sc-ppill {
			display: inline-flex;
			align-items: center;
			gap: 6px;
			margin-top: 6px;
			font-family: var(--font-sans);
			font-size: 12px;
			font-weight: 500;
			color: var(--fg-3);
		}
		.sc-ppill i {
			width: 8px;
			height: 8px;
			border-radius: 50%;
			background: var(--ph-outline);
		}
		.sc-ppill i.is-on {
			background: var(--success);
		}
		.sc-pactions {
			display: flex;
			flex-wrap: wrap;
			gap: 10px;
		}
		.sc-pbtn {
			flex: none;
			display: inline-flex;
			align-items: center;
			justify-content: center;
			gap: 6px;
			height: 52px;
			padding: 0 16px;
			border: 0;
			border-radius: 999px;
			background: var(--ph-tonal);
			color: var(--ph-on-tonal);
			font-family: var(--font-sans);
			font-size: 14px;
			font-weight: 500;
			cursor: pointer;
		}
		.sc-pbtn.is-primary {
			flex: 1 1 88px;
			background: var(--copper-500);
			color: var(--fg-on-accent);
		}
		.sc-pbtn.is-icon {
			width: 52px;
			padding: 0;
		}
		.sc-pbtn:disabled {
			opacity: 0.4;
			cursor: default;
		}
		.sc-pbtn :global(svg),
		.sc-pcta :global(svg) {
			flex: none;
			font-size: 18px;
		}
		.sc-pconnect {
			display: flex;
			flex-direction: column;
			gap: 8px;
			padding: 8px 0;
		}
		.sc-pconnect p {
			margin: 0;
			text-align: center;
			font-family: var(--font-sans);
			font-size: 12px;
			color: var(--fg-3);
		}
		.sc-pcta {
			display: inline-flex;
			align-items: center;
			justify-content: center;
			gap: 8px;
			width: 100%;
			height: 52px;
			border: 0;
			border-radius: 999px;
			background: var(--copper-500);
			color: var(--fg-on-accent);
			font-family: var(--font-sans);
			font-size: 14px;
			font-weight: 500;
			cursor: pointer;
		}
		.sc-pbtn:focus-visible,
		.sc-pcta:focus-visible {
			outline: none;
			box-shadow: var(--shadow-focus);
		}
		.sc-peye {
			margin: 0 0 -8px;
			letter-spacing: 0.02em;
			color: var(--fg-3);
		}
		.sc-pnone {
			display: flex;
			flex-direction: column;
			align-items: center;
			gap: 6px;
			padding: 28px;
			border-radius: 12px;
			background: var(--bg-surface);
			text-align: center;
			font-family: var(--font-sans);
		}
		.sc-pnone-glyph {
			display: inline-flex;
			align-items: center;
			justify-content: center;
			width: 56px;
			height: 56px;
			margin-bottom: 4px;
			border-radius: 50%;
			background: var(--ph-highest);
			color: var(--fg-3);
			font-size: 26px;
		}
		.sc-pnone strong {
			font-size: 14px;
			font-weight: 500;
			color: var(--fg-1);
		}
		.sc-pnone p {
			margin: 0;
			font-size: 14px;
			line-height: 1.4;
			color: var(--fg-3);
		}
		.sc-settings .sc-set-title {
			font-size: 16px;
			font-weight: 400;
		}
		.sc-settings .sc-set-sub {
			font-size: 12px;
			color: var(--fg-3);
		}
		.sc-settings :global(.qmini-tog) {
			position: relative;
			flex: none;
		}
		/* `::after` is the knob. */
		.sc-settings :global(.qmini-tog)::before {
			content: '';
			position: absolute;
			inset: -13px -7px;
		}
		.sc-settings :global(.st-segment > button) {
			min-width: 44px;
			min-height: 44px;
		}
		.sc-settings :global(.sc-secondary) {
			min-height: 44px;
		}
		.sc-activity-search input {
			min-height: 44px;
		}
		.sc-dose,
		.sc-settings,
		.sc-activity {
			width: auto;
			margin: 0;
			border: 0;
			border-radius: 12px;
			background: var(--bg-surface);
		}
	}
</style>
