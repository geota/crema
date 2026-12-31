<script lang="ts">
	/**
	 * A scale's own settings ("On the scale"), the brew scale's or the dose
	 * scale's by `role`, each shown only when the
	 * scale reports the capability: flow smoothing, anti-mistouch, auto-stop,
	 * auto-sleep, beeper volume, display mode, the shot timer, the modes
	 * offered, power on and display unit, and a line on what newer firmware adds.
	 * Moved from Devices › Scale's Quick settings card (#988); the setters are the
	 * same two-way `CremaApp` calls. Renders nothing for a weight-only scale.
	 * The dose scale's capabilities leave out what is about a shot; a setting it
	 * hasn't said yet shows no value.
	 */
	import CaretDownIcon from 'phosphor-svelte/lib/CaretDownIcon';
	import { ScaleRole as CoreScaleRole } from '#lib/core/crema-core.js';
	import type { ScaleRole } from '#lib/scale/scale-rows.js';
	import type { CremaApp } from '#lib/state/index.js';
	import { getSettingsStore } from '#lib/settings/index.js';

	let { app, role = 'scale' }: { app: CremaApp | null; role?: ScaleRole } = $props();

	const settings = getSettingsStore();
	const prefs = $derived(settings.current);
	const snap = $derived(app?.state.current ?? null);
	const dose = $derived(role === 'dose-scale' ? (snap?.doseScale ?? null) : null);
	const coreRole = $derived(role === 'dose-scale' ? CoreScaleRole.Dose : CoreScaleRole.Cup);
	const caps = $derived(
		dose
			? dose.state === 'ready' ? dose.capabilities : null
			: snap?.scaleState === 'ready' ? (snap?.scaleCapabilities ?? null) : null
	);

	const flowSmoothing = $derived(snap?.scaleFlowSmoothing ?? false);
	const antiMistouch = $derived(dose ? dose.settings.antiMistouch : (snap?.scaleAntiMistouch ?? false));
	const standbyMinutes = $derived(dose ? dose.settings.standby : (snap?.scaleStandby ?? 0));
	const autoSleepOn = $derived((standbyMinutes ?? 0) > 0);
	const scaleVolume = $derived(dose ? dose.settings.volume : (snap?.scaleVolume ?? 0));
	const activeMode = $derived(dose ? dose.settings.activeMode : (snap?.scaleActiveMode ?? null));
	const powerOn = $derived(dose ? dose.settings.powerOn : (snap?.scalePowerOn ?? null));
	const offeredModes = $derived(dose ? dose.settings.offeredModes : (snap?.scaleOfferedModes ?? null));
	/** The dose scale is in a mode that may zero the beans. */
	const modeWarning = $derived(dose && caps?.mode_warning?.mode === activeMode ? caps?.mode_warning?.text : null);
	const autoStopModes = $derived(caps?.auto_stop_modes ?? []);

	function toggleFlowSmoothing(): void {
		if (caps?.flow_smoothing) app?.setScaleFlowSmoothing(!flowSmoothing);
	}
	function toggleAntiMistouch(): void {
		if (caps?.anti_mistouch) app?.setScaleAntiMistouch(!antiMistouch, coreRole);
	}
	/** Off → the range's minimum; on → 5 min, clamped to the scale's range. */
	function toggleAutoSleep(): void {
		if (!app || !caps?.standby) return;
		const range = caps.standby;
		app.setScaleStandby(autoSleepOn ? range.min : Math.max(range.min, Math.min(5, range.max)), coreRole);
	}
	function setVolume(level: number): void {
		if (caps?.volume) app?.setScaleVolume(level, coreRole);
	}
	/** The mode a shot switches this kind of scale to (#1513); the first option
	 *  while none is picked. Crema keeps it, not the scale. */
	const shotTimer = $derived(caps?.shot_timer ?? null);
	const shotTimerMode = $derived.by(() => {
		const picked = prefs.scaleTimerModes.find((m) => m.scale === shotTimer?.scale)?.mode;
		const options = shotTimer?.setting.options ?? [];
		return (options.find((o) => o.id === picked) ?? options[0])?.id;
	});
	function setShotTimer(mode: number): void {
		if (!shotTimer) return;
		const { scale } = shotTimer;
		settings.set('scaleTimerModes', [...prefs.scaleTimerModes.filter((m) => m.scale !== scale), { scale, mode }]);
		app?.applyScaleTimerModes(settings.current.scaleTimerModes);
	}
	function setMode(id: number): void {
		app?.setScaleMode(id, coreRole);
	}
	/** The on-scale unit follows the global weight unit, both ways. */
	async function setLcdUnit(unit: 'g' | 'oz'): Promise<void> {
		settings.set('weightUnit', unit);
		if (!app) return;
		await app.applyWeightUnitPref(unit);
		await app.refreshScaleLcd();
	}
</script>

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
			{#if antiMistouch === null}
				<span class="sc-set-sub">—</span>
			{:else}
				<button
					class="qmini-tog"
					class:on={antiMistouch}
					onclick={toggleAntiMistouch}
					aria-label="Anti-mistouch"
				></button>
			{/if}
		</div>
	{/if}

	<!-- Auto-stop per mode (a scale that sets it separately for each,
	     e.g. a Bookoo Ultra on firmware 4+: flow rate and ratio). -->
	{#if caps && (caps.auto_stop_targets ?? []).length > 0}
		{#each caps.auto_stop_targets as t (t.id)}
			<div class="sc-set-row">
				<div>
					<div class="sc-set-title" id="sc-autostop-{t.id}">Auto-stop · {t.name} mode</div>
					<div class="sc-set-sub">
						What ends the scale's automatic {t.name.toLowerCase()} mode.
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
			{#if standbyMinutes === null}
				<span class="sc-set-sub">—</span>
			{:else}
				<button
					class="qmini-tog"
					class:on={autoSleepOn}
					onclick={toggleAutoSleep}
					aria-label="Auto-sleep"
				></button>
			{/if}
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

	<!-- Display mode (real capability — when the scale exposes modes). More
	     than three (a Bookoo Mini from 1.5.1) don't fit beside the title on a
	     phone, so they go under it. -->
	{#if caps && caps.modes.length > 0}
		<div class={['sc-set-row', { 'is-stacked': caps.modes.length > 3 }]}>
			<div>
				<div class="sc-set-title" id="sc-mode-title">Display mode</div>
				<div class="sc-set-sub">Switches the scale's on-device display / behaviour.</div>
			</div>
			<div class="st-segment" role="group" aria-labelledby="sc-mode-title">
				{#each caps.modes as m (m.id)}
					<button
						type="button"
						class:is-active={activeMode === m.id}
						aria-pressed={activeMode === m.id}
						onclick={() => setMode(m.id)}>{m.name}</button
					>
				{/each}
			</div>
		</div>
	{/if}

	<!-- In the core's words. -->
	{#if modeWarning}
		<p class="sc-set-sub sc-set-hint">{modeWarning}</p>
	{/if}

	<!-- The mode a shot switches the scale to, so it shows the shot time (a
	     Bookoo Mini, and an Ultra from 4.0.5). -->
	{#if shotTimer}
		<div class="sc-set-row">
			<div>
				<div class="sc-set-title" id="sc-shot-timer-title">{shotTimer.setting.title}</div>
				<div class="sc-set-sub">{shotTimer.setting.sub}</div>
			</div>
			<div class="st-select-wrap">
				<select
					class="st-select"
					aria-labelledby="sc-shot-timer-title"
					value={shotTimerMode}
					onchange={(e) => setShotTimer(Number(e.currentTarget.value))}
				>
					{#each shotTimer.setting.options as o (o.id)}
						<option value={o.id}>{o.name}</option>
					{/each}
				</select>
				<CaretDownIcon aria-hidden="true" />
			</div>
		</div>
	{/if}

	<!-- The modes the scale offers, each on or off (a Bookoo Ultra from 4.0.5).
	     Nothing to flip until the scale has said which are on. -->
	{#if caps?.offered_modes}
		{@const on = offeredModes}
		<div role="group" aria-labelledby="sc-offered-title">
			<div class="sc-set-row is-head">
				<div>
					<div class="sc-set-title" id="sc-offered-title">{caps.offered_modes.title}</div>
					<div class="sc-set-sub">{caps.offered_modes.sub}</div>
				</div>
			</div>
			{#each caps.offered_modes.options as m, i (m.id)}
				{@const isOn = on?.includes(m.id) ?? false}
				<div class={['sc-set-row is-option', { 'is-head': i < caps.offered_modes.options.length - 1 }]}>
					<div class="sc-set-option" id="sc-offered-{m.id}">{m.name}</div>
					<!-- The last one stays on. -->
					<button
						type="button"
						class={['qmini-tog', { on: isOn }]}
						role="switch"
						aria-checked={isOn}
						aria-labelledby="sc-offered-{m.id}"
						disabled={on === null || (isOn && on.length === 1)}
						onclick={() => app?.setScaleModeOffered(m.id, !isOn, coreRole)}
					></button>
				</div>
			{/each}
		</div>
	{/if}

	<!-- Which press turns the scale on (a Bookoo Mini from 1.5.1). -->
	{#if caps?.power_on}
		<div class="sc-set-row">
			<div>
				<div class="sc-set-title" id="sc-power-on-title">{caps.power_on.title}</div>
				<div class="sc-set-sub">{caps.power_on.sub}</div>
			</div>
			<div class="st-segment" role="group" aria-labelledby="sc-power-on-title">
				{#each caps.power_on.options as o (o.id)}
					<button
						type="button"
						class:is-active={powerOn === o.id}
						aria-pressed={powerOn === o.id}
						onclick={() => app?.setScalePowerOn(o.id, coreRole)}>{o.name}</button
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

	<!-- What a newer firmware adds, in the core's words. -->
	{#if caps?.update_hint}
		<p class="sc-set-sub sc-set-hint">{caps.update_hint}</p>
	{/if}

<style>
	.sc-set-row {
		display: grid;
		grid-template-columns: 1fr auto;
		gap: 18px;
		align-items: center;
		min-height: 56px;
		padding: 10px 0;
		border-bottom: 1px solid rgba(var(--tint-rgb), 0.06);
	}
	.sc-set-row.is-stacked {
		grid-template-columns: 1fr;
		gap: 10px;
		justify-items: start;
	}
	/* Its controls are the rows under it. */
	.sc-set-row.is-head {
		border-bottom: none;
	}
	.sc-set-row.is-option {
		min-height: 44px;
		padding: 0;
	}
	.sc-set-option {
		font-family: var(--font-sans);
		font-size: 14px;
		color: var(--fg-1);
	}
	.sc-set-hint {
		padding: 10px 0;
	}
	.sc-set-title {
		font-family: var(--font-sans);
		font-size: 15px;
		font-weight: 500;
		color: var(--fg-1);
	}
	.sc-set-sub {
		margin-top: 2px;
		font-family: var(--font-sans);
		font-size: 12.5px;
		line-height: 1.4;
		color: var(--fg-3);
	}
	.sc-set-row :global(.qmini-tog) {
		position: relative;
		flex: none;
	}
	.sc-set-row :global(.qmini-tog:disabled) {
		opacity: 0.4;
		cursor: default;
	}
	/* A 44 px target around the switch. */
	.sc-set-row :global(.qmini-tog)::before {
		content: '';
		position: absolute;
		inset: -13px -7px;
	}
	.sc-set-row :global(.st-segment > button) {
		min-width: 40px;
		min-height: 40px;
	}
</style>
