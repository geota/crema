<script lang="ts">
	/**
	 * One scale's settings, behind its cog on Devices › Scale (#988): a bottom
	 * sheet on the phone, the right-hand column on wide screens. In order: the
	 * dose scale's Fill Brew's dose, Tare a dosing cup and Avoid Auto when
	 * dosing; "On the scale" (the scale's capability rows); Buttons; Connection; then Beep, Reset peak (brew),
	 * Power off and Disconnect or Reconnect; Choose another and Forget last,
	 * offered only while nothing is brewing. A weight-only scale shows
	 * Connection and the actions: never an empty "No settings yet".
	 *
	 * Every action calls the same `CremaApp` method as before the redesign.
	 */
	import ArrowCounterClockwiseIcon from 'phosphor-svelte/lib/ArrowCounterClockwiseIcon';
	import PowerIcon from 'phosphor-svelte/lib/PowerIcon';
	import SpeakerHighIcon from 'phosphor-svelte/lib/SpeakerHighIcon';
	import type { CremaApp } from '#lib/state/index.js';
	import { NO_DOSE_SCALE } from '#lib/state/ui-state.svelte.js';
	import { readLastDevices } from '#lib/ble/launch-reconnect.js';
	import { railStatus } from '#lib/components/rail-status.js';
	import { shortScaleId } from '#lib/scale/dose-scale.js';
	import { ScaleRole as CoreScaleRole } from '#lib/core/crema-core.js';
	import { settingCopy } from '#lib/core/setting-copy.js';
	import { getSettingsStore } from '#lib/settings/index.js';
	import { hasCapabilityRows, type ScaleRole } from '#lib/scale/scale-rows.js';
	import ScaleButtonsSection from './ScaleButtonsSection.svelte';
	import ScaleCapabilityRows from './ScaleCapabilityRows.svelte';

	let { app, role, phone = false }: { app: CremaApp | null; role: ScaleRole; phone?: boolean } = $props();

	const brew = $derived(role === 'scale');
	const coreRole = $derived(brew ? CoreScaleRole.Cup : CoreScaleRole.Dose);
	const snap = $derived(app?.state.current ?? null);
	const dose = $derived(snap?.doseScale ?? NO_DOSE_SCALE);
	const linkState = $derived(brew ? (snap?.scaleState ?? 'idle') : dose.state);
	const status = $derived(railStatus(linkState));
	const live = $derived(status === 'connected');
	const remembered = $derived.by(() => {
		void app?.scaleAssignmentsVersion;
		void linkState;
		return readLastDevices()[role];
	});
	const name = $derived((live ? (brew ? snap?.scaleName : dose.name) : null) ?? remembered?.name ?? 'Scale');
	const id = $derived(shortScaleId(null, remembered?.id ?? (brew ? null : dose.deviceId)));
	const caps = $derived(live ? (brew ? (snap?.scaleCapabilities ?? null) : dose.capabilities) : null);
	const linkWord = $derived(
		status === 'connected' ? 'Connected' : status === 'connecting' ? 'Connecting…' : status === 'reconnecting' ? 'Reconnecting…' : 'Not connected'
	);
	const firmware = $derived(brew ? snap?.scaleFirmware : dose.settings.firmware);
	const battery = $derived(brew ? snap?.scaleBattery : dose.battery);
	const settings = getSettingsStore();
	const offCopy = settingCopy('scaleOffOnSleep');
	const offKey = $derived(brew ? 'scaleOffOnSleep' : 'doseScaleOffOnSleep');
	const offOnSleep = $derived(settings.current[offKey]);
	function toggleOffOnSleep(): void {
		const on = !offOnSleep;
		settings.set(offKey, on);
		void app?.applyScaleOffOnSleep(coreRole, on);
	}
	const connection = $derived(
		[
			linkWord,
			live && battery != null ? `${Math.round(battery)}%` : null,
			live && firmware ? `FW ${firmware}` : null,
			brew && live && snap?.scaleSerial ? `SN ${snap.scaleSerial}` : null
		]
			.filter((p) => p != null)
			.join(' · ')
	);
	const buttons = $derived(caps?.buttons ?? null);
	const model = $derived(brew ? (snap?.scaleModel ?? null) : dose.model);
	const pairing = $derived(app?.scalePairing ?? null);
	// Choose another and Forget only while idle; a connect under way can still
	// be dropped (ScaleRoleControls' rule).
	const reassignDisabled = $derived(!app || !!pairing || !!app?.scaleAssignmentLocked);

	function disconnect(): void {
		void (brew ? app?.disconnectScale() : app?.disconnectDoseScale());
	}
	function reconnect(): void {
		if (status === 'reconnecting') app?.retryReconnect(role);
		else void (brew ? app?.connectScale() : app?.connectDoseScale());
	}
	function forget(): void {
		void (brew ? app?.forgetScale() : app?.forgetDoseScale());
	}
</script>

<div class={['sset', { 'is-phone': phone }]}>
	{#if !brew}
		<div class="sset-row">
			<div>
				<div class="sset-title" id="sset-fill">Fill Brew's dose</div>
				<div class="sset-sub">A steady weight becomes the next shot's dose. Off: it only shows a weight.</div>
			</div>
			<button
				type="button"
				class={['qmini-tog', { on: dose.fillBrew }]}
				role="switch"
				aria-checked={dose.fillBrew}
				aria-labelledby="sset-fill"
				onclick={() => void app?.setDoseFillBrew(!dose.fillBrew)}
			></button>
		</div>
		<div class="sset-row">
			<div>
				<div class="sset-title" id="sset-cup-tare">Tare a dosing cup</div>
				<div class="sset-sub">When Crema recognizes an empty dosing cup on the dose scale, it zeroes the scale. Wait for 0 before adding beans.</div>
			</div>
			<button
				type="button"
				class={['qmini-tog', { on: dose.tareCup }]}
				role="switch"
				aria-checked={dose.tareCup}
				aria-labelledby="sset-cup-tare"
				onclick={() => void app?.setDoseCupTare(!dose.tareCup)}
			></button>
		</div>
		{#if caps?.avoid_auto}
			<div class="sset-row">
				<div>
					<div class="sset-title" id="sset-avoid-auto">Avoid Auto when dosing</div>
					<div class="sset-sub">{caps.avoid_auto}</div>
				</div>
				<button
					type="button"
					class={['qmini-tog', { on: dose.avoidAuto }]}
					role="switch"
					aria-checked={dose.avoidAuto}
					aria-labelledby="sset-avoid-auto"
					onclick={() => void app?.setDoseAvoidAuto(!dose.avoidAuto)}
				></button>
			</div>
		{/if}
	{/if}

	{#if hasCapabilityRows(caps)}
		<h3 class="sset-group">On the scale</h3>
		<ScaleCapabilityRows {app} {role} />
	{/if}

	{#if buttons && model}
		<ScaleButtonsSection layout={buttons} {model} role={coreRole} {phone} />
	{/if}

	<h3 class="sset-group">Connection</h3>
	<div class="sset-row">
		<div>
			<div class="sset-title">{id ? `${name} · ${id}` : name}</div>
			<div class="sset-sub sset-mono">{connection}</div>
		</div>
	</div>
	{#if caps?.can_power_off}
		<div class="sset-row">
			<div>
				<div class="sset-title" id="sset-off-on-sleep">{offCopy.title}</div>
				<div class="sset-sub">{offCopy.sub}</div>
			</div>
			<button
				type="button"
				class={['qmini-tog', { on: offOnSleep }]}
				role="switch"
				aria-checked={offOnSleep}
				aria-labelledby="sset-off-on-sleep"
				onclick={toggleOffOnSleep}
			></button>
		</div>
	{/if}

	<div class="sset-actions">
		{#if caps?.can_beep}
			<button type="button" class="sset-btn is-tonal" onclick={() => void app?.scaleBeep(coreRole)}>
				<SpeakerHighIcon aria-hidden="true" />Beep
			</button>
		{/if}
		{#if brew}
			<button type="button" class="sset-btn" disabled={!live} onclick={() => void app?.resetScalePeaks()}>
				<ArrowCounterClockwiseIcon aria-hidden="true" />Reset peak
			</button>
		{/if}
		{#if live}
			<button type="button" class="sset-btn" disabled={!app || !!pairing} onclick={disconnect}>Disconnect</button>
		{:else if status !== 'connecting'}
			<button type="button" class="sset-btn" disabled={!app || !!pairing} onclick={reconnect}>
				{status === 'reconnecting' ? 'Retry now' : 'Reconnect'}
			</button>
		{/if}
		{#if caps?.can_power_off}
			<button type="button" class="sset-btn is-danger" onclick={() => void app?.powerOffScale(coreRole)}>
				<PowerIcon aria-hidden="true" />Power off
			</button>
		{/if}
	</div>
	{#if remembered}
		<div class="sset-actions is-quiet">
			<button type="button" class="sset-text" disabled={reassignDisabled} onclick={() => void app?.chooseAnotherScale(role)}>Choose another</button>
			<button type="button" class="sset-text is-danger" disabled={reassignDisabled} onclick={forget}>Forget</button>
		</div>
	{/if}
</div>

<style>
	.sset {
		display: flex;
		flex-direction: column;
		font-family: var(--font-sans);
	}
	.sset-group {
		margin: 0;
		padding: 18px 0 4px;
		font-size: 13px;
		font-weight: 600;
		color: var(--fg-3);
	}
	.sset-row {
		display: grid;
		grid-template-columns: 1fr auto;
		gap: 18px;
		align-items: center;
		min-height: 56px;
		padding: 10px 0;
		border-bottom: 1px solid rgba(var(--tint-rgb), 0.06);
	}
	.sset-title {
		font-size: 15px;
		font-weight: 500;
		color: var(--fg-1);
		overflow-wrap: anywhere;
	}
	.sset-sub {
		margin-top: 2px;
		font-size: 12.5px;
		line-height: 1.4;
		color: var(--fg-3);
	}
	.sset-mono {
		font-family: var(--font-mono);
	}
	.sset :global(.qmini-tog) {
		position: relative;
	}
	.sset :global(.qmini-tog)::before {
		content: '';
		position: absolute;
		inset: -13px -7px;
	}
	.sset-actions {
		display: flex;
		flex-wrap: wrap;
		gap: 8px;
		padding-top: 16px;
	}
	.sset-actions.is-quiet {
		gap: 4px;
		padding-top: 8px;
	}
	.sset-btn {
		display: inline-flex;
		align-items: center;
		gap: 8px;
		min-height: 40px;
		padding: 0 14px;
		border: 0;
		border-radius: var(--radius-pill);
		background: transparent;
		box-shadow: inset 0 0 0 1px rgba(var(--tint-rgb), 0.16);
		color: var(--fg-2);
		font: 600 13.5px var(--font-sans);
		cursor: pointer;
	}
	.sset-btn.is-tonal {
		background: rgba(var(--copper-rgb), 0.18);
		box-shadow: none;
		color: var(--fg-1);
	}
	.sset-btn.is-danger {
		color: var(--danger);
	}
	.sset-btn :global(svg) {
		font-size: 17px;
	}
	.sset-text {
		min-height: 40px;
		padding: 0 10px;
		border: 0;
		border-radius: var(--radius-pill);
		background: transparent;
		color: var(--fg-accent);
		font: 600 13.5px var(--font-sans);
		cursor: pointer;
	}
	.sset-text.is-danger {
		color: var(--danger);
	}
	.sset-btn:disabled,
	.sset-text:disabled {
		opacity: 0.4;
		cursor: not-allowed;
	}
	.sset button:focus-visible {
		outline: none;
		box-shadow: var(--shadow-focus);
	}
</style>
