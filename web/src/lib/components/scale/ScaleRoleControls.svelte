<script lang="ts">
	import type { CremaApp } from '#lib/state/index.js';
	import { readLastDevices } from '#lib/ble/launch-reconnect.js';
	import { railStatus } from '#lib/components/rail-status.js';
	import { shortScaleId } from '#lib/scale/dose-scale.js';

	let { app, role, showTitle = true, showName = true, job = null }: {
		app: CremaApp | null;
		role: 'scale' | 'dose-scale';
		showTitle?: boolean;
		showName?: boolean;
		/** The role's one-line job, under the status (the Scales sheet). */
		job?: string | null;
	} = $props();
	const snap = $derived(app?.state.current);
	const title = $derived(role === 'scale' ? 'Brew scale' : 'Dose scale');
	const state = $derived(role === 'scale' ? snap?.scaleState ?? 'idle' : snap?.doseScale.state ?? 'idle');
	const status = $derived(railStatus(state));
	const remembered = $derived.by(() => {
		void app?.scaleAssignmentsVersion;
		void state;
		return readLastDevices()[role];
	});
	const pairing = $derived(app?.scalePairing);
	const name = $derived(status === 'connected'
		? (role === 'scale' ? snap?.scaleName : snap?.doseScale.name) ?? remembered?.name ?? 'Scale'
		: remembered?.name ?? (remembered ? 'Scale' : 'No scale assigned'));
	// The browser ID stays the same when disconnected; a reported serial may disappear.
	const id = $derived(shortScaleId(null, remembered?.id ?? null));
	const statusText = $derived(pairing?.role === role && pairing.stage === 'choosing' ? 'Choose the scale in your browser’s window'
		: pairing?.role === role && pairing.stage === 'forgetting' ? 'Forgetting…'
		: status === 'connected' ? 'Connected' : status === 'connecting' || pairing?.role === role ? 'Connecting…'
		: status === 'reconnecting' ? 'Reconnecting…' : state === 'failed' ? 'Connection failed'
		: 'Not connected');
	const battery = $derived(status !== 'connected' ? null : role === 'scale' ? snap?.scaleBattery : snap?.doseScale.battery);
	const busy = $derived(!app || !!pairing || status === 'connecting' || status === 'reconnecting');
	const assignmentDisabled = $derived(busy || !!app?.scaleAssignmentLocked);
	// Choose another and Forget stay offered while a connect or reconnect is
	// under way: a scale that never comes back must not hide them (owner
	// report 2026-12-11). Each drops the attempt; Forget asks first.
	const reassignDisabled = $derived(!app || !!pairing || !!app?.scaleAssignmentLocked);
	const label = $derived(remembered ? 'Reconnect' : 'Pair');
	function connect(): void {
		void (role === 'scale' ? app?.connectScale() : app?.connectDoseScale());
	}
	function disconnect(): void {
		void (role === 'scale' ? app?.disconnectScale() : app?.disconnectDoseScale());
	}
	function forget(): void {
		void (role === 'scale' ? app?.forgetScale() : app?.forgetDoseScale());
	}
</script>

<div class="role-control" aria-label={title}>
	<div class="role-info">
		<div class="role-text">
			{#if showTitle}<span class="role-title">{title}</span>{/if}
			{#if showName}<span class="role-name">{name}</span>{/if}
			<span class="role-status" role="status"><i class={{ 'is-on': status === 'connected' }}></i>{[id, statusText, battery != null ? `${Math.round(battery)}%` : null].filter((p) => p != null).join(' · ')}</span>
			{#if job}<span class="role-job">{job}</span>{/if}
		</div>
		{#if status === 'connected'}
			<button type="button" disabled={!app || !!pairing} aria-label="Disconnect {title.toLowerCase()}" onclick={disconnect}>Disconnect</button>
		{:else if (status === 'connecting' && !pairing) || (pairing?.role === role && pairing.stage === 'connecting')}
			<button type="button" disabled={!app} aria-label="Cancel {title.toLowerCase()} connection" onclick={disconnect}>Cancel</button>
		{:else if status === 'reconnecting'}
			<button type="button" disabled={!app || !!pairing} aria-label="Retry {title.toLowerCase()} now" onclick={() => app?.retryReconnect(role)}>Retry now</button>
		{:else}
			<button type="button" class="primary" disabled={remembered ? busy : assignmentDisabled} aria-label="{label} {title.toLowerCase()}" onclick={connect}>{label}</button>
		{/if}
	</div>
	{#if remembered || status === 'reconnecting'}
		<div class="role-secondary">
			{#if status === 'reconnecting'}
				<button type="button" disabled={!app || !!pairing} aria-label="Disconnect {title.toLowerCase()}" onclick={disconnect}>Disconnect</button>
			{/if}
			{#if remembered && status !== 'connected'}
				<button type="button" disabled={reassignDisabled} aria-label="Choose another {title.toLowerCase()}" onclick={() => void app?.chooseAnotherScale(role)}>Choose another</button>
			{/if}
			{#if remembered}<button type="button" disabled={reassignDisabled} aria-label="Forget {title.toLowerCase()}" onclick={forget}>Forget</button>{/if}
		</div>
	{/if}
</div>

<style>
	.role-control { min-width: 0; width: 100%; font-family: var(--font-sans); }
	.role-info { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; }
	.role-text { flex: 1 1 120px; min-width: 0; display: flex; flex-direction: column; gap: 2px; }
	.role-title { font-size: 10px; font-weight: 600; color: var(--fg-3); letter-spacing: 0.06em; text-transform: uppercase; }
	.role-name { font-size: 15px; color: var(--fg-1); font-weight: 500; overflow-wrap: anywhere; }
	.role-status { display: flex; align-items: center; gap: 5px; color: var(--fg-3); font-size: 12px; font-family: var(--font-mono); }
	.role-status i { width: 7px; height: 7px; flex: none; background: rgba(var(--tint-rgb), 0.3); border-radius: 50%; }
	.role-status i.is-on { background: var(--success); }
	.role-job { margin-top: 2px; color: var(--fg-3); font-size: 12.5px; line-height: 1.4; }
	button { flex: none; min-height: 36px; padding: 0 12px; border-radius: var(--radius-pill); border: 0; background: rgba(var(--tint-rgb), 0.08); color: var(--fg-2); font: 600 13px var(--font-sans); cursor: pointer; }
	button.primary { background: var(--copper-500); color: var(--fg-on-accent); }
	button:disabled { opacity: 0.45; cursor: not-allowed; }
	button:focus-visible { outline: none; box-shadow: var(--shadow-focus); }
	.role-secondary { display: flex; flex-wrap: wrap; gap: 4px 8px; margin-top: 4px; }
	.role-secondary button { background: transparent; color: var(--fg-accent); padding: 0 5px; min-height: 32px; }
</style>
