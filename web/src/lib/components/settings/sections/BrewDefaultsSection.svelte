<script lang="ts">
	/**
	 * Brew defaults section — the starting point for new profiles and the
	 * shot-behaviour toggles.
	 *
	 * ## Real vs. stubbed
	 *
	 * **Real persistence** — every value here is an app preference persisted in
	 * `lib/settings`. They are app-side defaults the Brew screen can read later;
	 * persisting them now is the whole job. The Steam group additionally pushes
	 * to the DE1 while connected (the connect path re-seeds it otherwise).
	 */
	import { getCremaAppContext } from '#lib/shell/app-context.js';
	import { brewDefaultsBounds, quickControlBounds } from '#lib/core/bounds.js';
	import { settingCopy } from '#lib/core/setting-copy.js';
	import { getSettingsStore } from '#lib/settings/index.js';
	import { getFlowCalStore } from '#lib/flow-cal/store.svelte.js';
	import { steamEcoSub } from '#lib/settings/steam-eco.js';
	import { getSteamMilkStore } from '#lib/steam/store.svelte.js';
	import SteamFromMilkRows from '#lib/components/steam/SteamFromMilkRows.svelte';
	import StSectionHead from '../StSectionHead.svelte';
	import StGroup from '../StGroup.svelte';
	import StRow from '../StRow.svelte';
	import StToggle from '../StToggle.svelte';
	import StStepper from '../StStepper.svelte';

	const settings = getSettingsStore();
	const appCtx = getCremaAppContext();
	const prefs = $derived(settings.current);
	/** The weight estimate's model row (#675): the core's words and button. */
	const flowCal = getFlowCalStore();
	const retention = $derived(flowCal.retention);

	/** The connected DE1's steam calibration and stops (#848). */
	const steam = getSteamMilkStore();

	/** The CremaApp accessor — `null` until the orchestrator boots. */
	const app = $derived(appCtx().app);

	/**
	 * Set + push to core. The setting is the single source of truth; the
	 * core call is the imperative side-effect at the action site (no
	 * `$effect` indirection — the value is pushed at the exact moment
	 * the user toggles).
	 */
	function setAutoTare(on: boolean): void {
		settings.set('autoTareOnShotStart', on);
		void app?.applyAutoTare(on);
	}
	function setStopOnWeight(on: boolean): void {
		settings.set('stopOnWeight', on);
		void app?.applyStopOnWeight(on);
	}
	function setVolumeStopWithScale(on: boolean): void {
		settings.set('volumeStopWithScale', on);
		void app?.applyVolumeStopWithScale(on);
	}
	function setFlowEstimateStop(on: boolean): void {
		settings.set('flowEstimateStop', on);
		void app?.applyFlowEstimateStop(on);
	}
	/** "Hot water after the shot" (#864): the core says whether this DE1 has a row, and its words. */
	const waterFollow = $derived(app?.waterFollowSetting ?? null);
	function setWaterAfterShot(on: boolean): void {
		settings.set('waterAfterShot', on);
		void app?.applyWaterFollow(on);
	}
	function setMaxShotDuration(s: number): void {
		settings.set('maxShotDurationS', s);
		void app?.applyMaxShotDuration(s);
	}
	function setSteamEcoMode(on: boolean): void {
		settings.set('steamEcoMode', on);
		// The push to the DE1 only takes effect while connected; if the
		// user toggles offline the persisted pref still updates and the
		// next toggle while connected will sync. (No deferred-replay yet;
		// pragmatic for a setting users rarely change mid-session.)
		void app?.applySteamEcoMode(on);
	}
	function setSteamTwoTapStop(on: boolean): void {
		settings.set('steamTwoTapStop', on);
		// Written now while connected; the connect path re-seeds it, so an
		// offline toggle still lands on the next connect.
		void app?.applySteamTwoTapStop(on);
	}
	/**
	 * Steam temp/time — the same persisted Quick-Controls overrides the Brew
	 * Quick Sheet edits, so both surfaces stay in sync. Written now while
	 * connected; the connect path re-seeds them, so offline edits land on the
	 * next connect. The two share the one cuuid_0B packet with the hot-water
	 * temperature and dose — persist first, then the app's one push sends the
	 * persisted dose too (never just a volume).
	 */
	function pushSteamHotwater(): void {
		void app?.pushSteamHotwater();
	}
	function setSteamTemp(v: number): void {
		settings.set('qcSteamTempC', v);
		pushSteamHotwater();
	}
	function setSteamTime(v: number): void {
		settings.set('qcSteamTimeS', v);
		// The user's own time, which wins over one set from milk (#1095).
		void app?.setSteamTime(v);
	}
	// Steam flow is a standalone MMR write (same re-seed-on-connect semantics).
	function setSteamFlow(v: number): void {
		settings.set('qcSteamFlowMlS', v);
		void app?.setSteamFlow(v);
	}
	/** The steppers' ranges, from the core's table (F8). */
	const bd = brewDefaultsBounds();
	const flowEstimateCopy = settingCopy('flowEstimateStop');
	const qc = quickControlBounds();
</script>

<StSectionHead
	eyebrow="Behaviour"
	title="Brew defaults"
	sub="The starting point for new profiles, and what the Quick Controls strip resets to."
/>

<StGroup title="Targets">
	<StRow title="Default dose" sub="Dose of ground coffee per shot.">
		{#snippet control()}
			<StStepper
				value={prefs.defaultDoseG}
				dimension="weight"
				step={bd.doseG.step}
				min={bd.doseG.min}
				max={bd.doseG.max}
				onCommit={(v) => settings.set('defaultDoseG', v)}
			/>
		{/snippet}
	</StRow>
	<StRow title="Default ratio" sub="Yield-to-dose target for new profiles.">
		{#snippet control()}
			<StStepper
				value={prefs.defaultRatio}
				unit=":1"
				decimals={1}
				step={bd.ratio.step}
				min={bd.ratio.min}
				max={bd.ratio.max}
				onCommit={(v) => settings.set('defaultRatio', v)}
			/>
		{/snippet}
	</StRow>
	<StRow title="Default brew temp" sub="Group temperature when no profile is loaded.">
		{#snippet control()}
			<StStepper
				value={prefs.defaultBrewTempC}
				dimension="temp"
				step={bd.brewTempC.step}
				min={bd.brewTempC.min}
				max={bd.brewTempC.max}
				onCommit={(v) => settings.set('defaultBrewTempC', v)}
			/>
		{/snippet}
	</StRow>
	<StRow
		title="Default pre-infusion"
		sub="Pre-infusion time when no profile is loaded. Click the dot to disable."
	>
		{#snippet control()}
			<StStepper
				value={prefs.defaultPreinfusionS}
				unit="s"
				step={bd.preinfuseS.step}
				min={bd.preinfuseS.min}
				max={bd.preinfuseS.max}
				onCommit={(v) => settings.set('defaultPreinfusionS', v)}
				dot
				dotOn={prefs.defaultPreinfusionS > 0}
				onDot={() =>
					settings.set('defaultPreinfusionS', prefs.defaultPreinfusionS > 0 ? 0 : 8)}
			/>
		{/snippet}
	</StRow>
	<StRow
		title="Barista"
		sub="Who makes the shots. Saved on each new shot and brew; change it per shot in History."
	>
		{#snippet control()}
			<input
				type="text"
				class="bd-barista"
				placeholder="Your name"
				autocomplete="off"
				value={prefs.baristaName}
				oninput={(e) => settings.set('baristaName', (e.currentTarget as HTMLInputElement).value)}
			/>
		{/snippet}
	</StRow>
</StGroup>

<StGroup title="Shot behaviour">
	<StRow
		title="Auto-tare on shot start"
		sub="Zero the connected scale when an espresso shot starts. Fires on shots started from Crema and from the DE1's group-head touch."
	>
		{#snippet control()}
			<StToggle
				on={prefs.autoTareOnShotStart}
				onChange={setAutoTare}
				label="Auto-tare on shot start"
			/>
		{/snippet}
	</StRow>
	<StRow
		title="Stop on weight"
		sub="End the shot when the cup reaches the active profile's target yield (or the Quick Controls override). Requires a connected scale and a yield > 0."
	>
		{#snippet control()}
			<StToggle
				on={prefs.stopOnWeight}
				onChange={setStopOnWeight}
				label="Stop on weight"
			/>
		{/snippet}
	</StRow>
	<StRow
		title="Volume stop with scale"
		sub="Also stop at the profile's max volume while a scale is connected. Off = the volume limit only applies without a scale, so it can't pre-empt stop on weight."
	>
		{#snippet control()}
			<StToggle
				on={prefs.volumeStopWithScale}
				onChange={setVolumeStopWithScale}
				label="Volume stop with scale"
			/>
		{/snippet}
	</StRow>
	<StRow title={flowEstimateCopy.title} sub={flowEstimateCopy.sub}>
		{#snippet control()}
			<StToggle
				on={prefs.flowEstimateStop}
				onChange={setFlowEstimateStop}
				label={flowEstimateCopy.title}
			/>
		{/snippet}
	</StRow>
	{#if retention}
		<StRow title="Weight estimate model" sub={retention.row}>
			{#snippet control()}
				<button
					type="button"
					class="st-btn st-btn-secondary"
					disabled={!retention.buttonEnabled}
					data-testid="retention-button"
					onclick={() =>
						retention.useDefaults ? flowCal.learnRetentionAgain() : flowCal.useRetentionDefaults()}
					>{retention.button}</button
				>
			{/snippet}
		</StRow>
	{/if}
	<StRow
		title="Require scale to start"
		sub="Refuse to start a shot that has a weight target while no scale is connected — instead of the default warn-and-continue. For anyone on autopilot who'd rather be stopped than surprised."
	>
		{#snippet control()}
			<StToggle
				on={prefs.requireScale}
				onChange={(v) => settings.set('requireScale', v)}
				label="Require scale to start"
			/>
		{/snippet}
	</StRow>
	<StRow
		title="Max shot duration"
		sub="Safety guardrail — abort the shot if it runs longer than this. Click the dot to disable."
	>
		{#snippet control()}
			<StStepper
				value={prefs.maxShotDurationS}
				unit="s"
				step={bd.maxShotDurationS.step}
				min={bd.maxShotDurationS.min}
				max={bd.maxShotDurationS.max}
				onCommit={setMaxShotDuration}
				dot
				dotOn={prefs.maxShotDurationS > 0}
				onDot={() => setMaxShotDuration(prefs.maxShotDurationS > 0 ? 0 : 60)}
			/>
		{/snippet}
	</StRow>
	<StRow
		title="Group flush after steam"
		sub="Rinse the group head with a short flush after steaming — keeps the brew path fresh if you steam before pulling the shot. Runs only on machines that take Crema's start. The steam wand's own quick purge is the machine's — see two-tap steam stop below."
	>
		{#snippet control()}
			<StToggle
				on={prefs.autoPurgeAfterSteam}
				onChange={(v) => settings.set('autoPurgeAfterSteam', v)}
				label="Group flush after steam"
			/>
		{/snippet}
	</StRow>
	<StRow
		title="Group flush before each shot"
		sub="Adds 4–6s to each shot but stabilizes temp. Runs only on machines that take Crema's start."
	>
		{#snippet control()}
			<StToggle
				on={prefs.groupFlushBeforeShot}
				onChange={(v) => settings.set('groupFlushBeforeShot', v)}
				label="Group flush before each shot"
			/>
		{/snippet}
	</StRow>
	{#if waterFollow?.shown}
		<StRow title="Hot water after the shot" sub={waterFollow.note} needsConnection={waterFollow.needsDe1}>
			{#snippet control()}
				<StToggle
					on={prefs.waterAfterShot}
					onChange={setWaterAfterShot}
					disabled={!waterFollow.enabled}
					label="Hot water after the shot"
				/>
			{/snippet}
		</StRow>
	{/if}
</StGroup>

<StGroup title="Steam">
	<StRow
		title="Steam temperature"
		sub="Steam boiler target. Off disables the steam heater entirely."
	>
		{#snippet control()}
			<StStepper
				value={prefs.qcSteamTempC}
				dimension="temp"
				step={qc.steamTempC.step}
				min={qc.steamTempC.min}
				max={qc.steamTempC.max}
				onCommit={setSteamTemp}
			/>
		{/snippet}
	</StRow>
	<StRow title="Steam time" sub="How long the wand runs before stopping on its own.">
		{#snippet control()}
			<StStepper
				value={prefs.qcSteamTimeS}
				unit="s"
				step={qc.steamTimeS.step}
				min={qc.steamTimeS.min}
				max={qc.steamTimeS.max}
				onCommit={setSteamTime}
			/>
		{/snippet}
	</StRow>
	<StRow title="Steam flow" sub="Wand flow rate — lower for slower, gentler texturing.">
		{#snippet control()}
			<StStepper
				value={prefs.qcSteamFlowMlS}
				unit="ml/s"
				decimals={1}
				step={qc.steamFlowMlS.step}
				min={qc.steamFlowMlS.min}
				max={qc.steamFlowMlS.max}
				onCommit={setSteamFlow}
			/>
		{/snippet}
	</StRow>
	<StRow title="Steam eco mode" sub={steamEcoSub(prefs.tempUnit)}>
		{#snippet control()}
			<StToggle
				on={prefs.steamEcoMode}
				onChange={setSteamEcoMode}
				label="Steam eco mode"
			/>
		{/snippet}
	</StRow>
	<StRow
		title="Two-tap steam stop"
		sub="First stop tap ends steaming without the wand's auto-purge; tap again to purge once the pitcher is out of the way. Written to the machine."
	>
		{#snippet control()}
			<StToggle
				on={prefs.steamTwoTapStop}
				onChange={setSteamTwoTapStop}
				label="Two-tap steam stop"
			/>
		{/snippet}
	</StRow>
</StGroup>

<SteamFromMilkRows
	on={prefs.steamFromMilk}
	onToggle={(on) => settings.set('steamFromMilk', on)}
	flows={steam.summary.flows}
	exampleG={steam.exampleMilkG}
	unit={prefs.weightUnit}
	learn={prefs.steamLearnFromStops}
	onLearn={(on) => settings.set('steamLearnFromStops', on)}
	stops={steam.summary.stops}
	onCalibrate={steam.openSheet}
	onDeletePoint={(atMs) => void steam.removePoint(atMs)}
/>

<style>
	/* Same metrics as the grinder-model field in Settings → Machine. */
	.bd-barista {
		width: 220px;
		max-width: 100%;
		padding: 6px 10px;
		font-family: var(--font-sans);
		font-size: 12px;
		color: var(--fg-1);
		background: rgba(var(--tint-rgb), 0.06);
		border: 1px solid rgba(var(--tint-rgb), 0.12);
		border-radius: 6px;
		outline: none;
	}
	.bd-barista:focus {
		border-color: rgba(var(--tint-rgb), 0.4);
	}
</style>
