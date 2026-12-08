<script lang="ts">
	/**
	 * Display & units section — theme, density, keep-screen-on and the four
	 * unit choices.
	 *
	 * ## Real vs. stubbed
	 *
	 * **Real** — every control here is a persisted app preference in
	 * `lib/settings`. The theme control is fully end-to-end: it sets
	 * `data-theme` on `<html>` (the design ships `[data-theme="dark"]`; dark
	 * stays the default) and persists, so a reload paints the chosen theme. The
	 * units feed the rest of the app's value formatting; density is a persisted
	 * app preference. There is no Screensaver row until the web saver ships
	 * (#616); its stored key is kept.
	 */
	import {
		brewCueHapticsOn,
		brewCueSoundOn,
		getSettingsStore,
		type ThemePref
	} from '#lib/settings/index.js';
	import { wakeLockSupported } from '#lib/shell/wake-lock.js';
	import { getCremaAppContext } from '#lib/shell/app-context.js';
	import StSectionHead from '../StSectionHead.svelte';
	import StGroup from '../StGroup.svelte';
	import StRow from '../StRow.svelte';
	import StToggle from '../StToggle.svelte';
	import StSegment from '../StSegment.svelte';
	import StSelect from '../StSelect.svelte';
	import StStepper from '../StStepper.svelte';

	const settings = getSettingsStore();
	const prefs = $derived(settings.current);
	const appCtx = getCremaAppContext();

	/**
	 * Apply the new weight-unit pref end-to-end:
	 *   1. Persist in the settings store (drives every shell formatter).
	 *   2. Cache on the core so the Decent Scale LCD-enable auto-policy
	 *      picks the right wire packet on the next DE1 Idle entry.
	 *   3. Re-emit the LCD-enable in the new unit so a Decent Scale
	 *      that's already showing the LCD switches immediately rather
	 *      than waiting for the next Idle re-entry.
	 *
	 * (3) is a no-op when no Decent Scale is connected.
	 */
	async function setWeightUnit(value: 'g' | 'oz'): Promise<void> {
		settings.set('weightUnit', value);
		const app = appCtx().app;
		if (app) {
			await app.applyWeightUnitPref(value);
			await app.refreshDecentScaleLcd();
		}
	}
</script>

<StSectionHead
	eyebrow="Visual"
	title="Display & units"
	sub="How values render across the app."
/>

<StGroup title="Appearance">
	<StRow
		title="Theme"
		sub="Crema is designed for low-light cafés. A light theme is available for bright rooms; System follows the device's light or dark setting."
	>
		{#snippet control()}
			<StSegment
				value={prefs.theme}
				options={[
					{ value: 'dark', label: 'Dark' },
					{ value: 'light', label: 'Light' },
					{ value: 'system', label: 'System' }
				]}
				onChange={(v) => settings.set('theme', v as ThemePref)}
			/>
		{/snippet}
	</StRow>
	<StRow title="Density" sub="Card padding and stepper sizes." soon="DENSITY">
		{#snippet control()}
			<StSegment
				value={prefs.density}
				options={[
					{ value: 'compact', label: 'Compact' },
					{ value: 'comfortable', label: 'Comfortable' },
					{ value: 'spacious', label: 'Spacious' }
				]}
				onChange={(v) =>
					settings.set('density', v as 'compact' | 'comfortable' | 'spacious')}
			/>
		{/snippet}
	</StRow>
	<!-- No Screensaver row until the web saver ships (#616, D3): the old
	     placeholder promised a 10-minute animation that nothing drew. The
	     stored `screensaver` key stays, so backups and restores keep it. -->
	<!-- "Keep screen on" (#615): the core's `holds_screen` reads it, the
	     layout's effect holds the wake lock (`#lib/shell/wake-lock.js`). Same
	     label as Android. Disabled with a note on browsers without the API
	     (pre-16.4 Safari, insecure contexts). -->
	<StRow
		title="Keep screen on during brewing"
		sub={wakeLockSupported
			? 'Holds the display awake while a shot, steam, hot water or a flush runs.'
			: 'Not supported by this browser \u2014 needs the Screen Wake Lock API.'}
	>
		{#snippet control()}
			<StToggle
				on={prefs.keepScreenOnBrew}
				onChange={(v) => settings.set('keepScreenOnBrew', v)}
				disabled={!wakeLockSupported}
				label="Keep screen on during brewing"
			/>
		{/snippet}
	</StRow>
	<StRow
		title="Screen off after"
		sub={wakeLockSupported
			? 'System default follows the device timeout. Never holds while Crema is visible. After releases the hold once that many idle minutes have passed; the device turns the screen off. Brewing and required recipe or firmware holds still apply.'
			: 'Not supported by this browser — needs the Screen Wake Lock API.'}
	>
		{#snippet control()}
			<div class="idle-off-control">
				<StSelect
					value={prefs.screenOffAfterMin === null ? 'system' : prefs.screenOffAfterMin === 0 ? 'never' : 'after'}
					options={[
						{ value: 'system', label: 'System default' },
						{ value: 'never', label: 'Never' },
						{ value: 'after', label: 'After' }
					]}
					disabled={!wakeLockSupported}
					onChange={(v) => settings.set('screenOffAfterMin', v === 'system' ? null : v === 'never' ? 0 : prefs.screenOffAfterMin || 30)}
				/>
				{#if wakeLockSupported && prefs.screenOffAfterMin !== null && prefs.screenOffAfterMin > 0}
					<StStepper value={prefs.screenOffAfterMin} label="Idle minutes" unit=" min" min={1} max={2147483647} onCommit={(v) => settings.set('screenOffAfterMin', Math.round(v))} />
				{/if}
			</div>
		{/snippet}
	</StRow>
	<!-- Guided-brew cues (issue #10) — Brew's Manual mode signals step
	     boundaries with these (the step card's visual flash is always on).
	     Sound defaults off, vibration on; the bell under the recipe's steps
	     toggles the same sound setting. -->
	<StRow
		title="Guided brew sounds"
		sub="Short chimes at pour targets and step changes during a guided brew."
	>
		{#snippet control()}
			<StToggle
				on={brewCueSoundOn(prefs)}
				onChange={(v) => settings.set('brewCueSound', v)}
				label="Guided brew sounds"
			/>
		{/snippet}
	</StRow>
	<StRow
		title="Guided brew vibration"
		sub="Vibration cues on devices that support it (phones and some tablets)."
	>
		{#snippet control()}
			<StToggle
				on={brewCueHapticsOn(prefs)}
				onChange={(v) => settings.set('brewCueHaptics', v)}
				label="Guided brew vibration"
			/>
		{/snippet}
	</StRow>
</StGroup>

<StGroup title="Units">
	<StRow title="Weight">
		{#snippet control()}
			<StSegment
				equalWidth
				value={prefs.weightUnit}
				options={[
					{ value: 'g', label: 'g' },
					{ value: 'oz', label: 'oz' }
				]}
				onChange={(v) => void setWeightUnit(v as 'g' | 'oz')}
			/>
		{/snippet}
	</StRow>
	<StRow title="Temperature">
		{#snippet control()}
			<StSegment
				equalWidth
				value={prefs.tempUnit}
				options={[
					{ value: 'C', label: '°C' },
					{ value: 'F', label: '°F' }
				]}
				onChange={(v) => settings.set('tempUnit', v as 'C' | 'F')}
			/>
		{/snippet}
	</StRow>
	<StRow title="Volume">
		{#snippet control()}
			<StSegment
				equalWidth
				value={prefs.volumeUnit}
				options={[
					{ value: 'ml', label: 'ml' },
					{ value: 'floz', label: 'fl oz' }
				]}
				onChange={(v) => settings.set('volumeUnit', v as 'ml' | 'floz')}
			/>
		{/snippet}
	</StRow>
	<StRow title="Water tank" sub="How the Brew screen's tank readout reads.">
		{#snippet control()}
			<StSegment
				equalWidth
				value={prefs.waterLevelUnit}
				options={[
					{ value: 'ml', label: 'ml' },
					{ value: 'percent', label: '%' }
				]}
				onChange={(v) => settings.set('waterLevelUnit', v as 'ml' | 'percent')}
			/>
		{/snippet}
	</StRow>
	<StRow title="Pressure">
		{#snippet control()}
			<StSegment
				equalWidth
				value={prefs.pressureUnit}
				options={[
					{ value: 'bar', label: 'bar' },
					{ value: 'psi', label: 'psi' }
				]}
				onChange={(v) => settings.set('pressureUnit', v as 'bar' | 'psi')}
			/>
		{/snippet}
	</StRow>
</StGroup>

<style>
	.idle-off-control {
		display: flex;
		flex-direction: column;
		align-items: flex-end;
		gap: 8px;
	}
</style>
