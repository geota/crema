<script lang="ts">
	/**
	 * Settings › Display › Screensaver (SS3, #841): Android's
	 * `SaverSettingsRows` plus "Screensaver after" and "Wake machine with
	 * screensaver". "Screensaver after" and the wake switch are settings
	 * (`#lib/settings`); the appearance is this display's own
	 * (`#lib/saver/prefs`), and of it only the headlines are in a backup.
	 */
	import { getSettingsStore } from '#lib/settings/index.js';
	import { getSaverPrefs, type SaverBackground, type SaverCorner } from '#lib/saver/prefs.svelte.js';
	import StRow from './StRow.svelte';
	import StToggle from './StToggle.svelte';
	import StSegment from './StSegment.svelte';
	import StSelect from './StSelect.svelte';
	import StStepper from './StStepper.svelte';
	import SaverPhotoRows from './SaverPhotoRows.svelte';
	import SaverWeatherRow from './SaverWeatherRow.svelte';
	import SaverHeadlineRows from './SaverHeadlineRows.svelte';
	import { settingCopy } from '#lib/core/setting-copy.js';

	const settings = getSettingsStore();
	const saverPrefs = getSaverPrefs();
	const prefs = $derived(settings.current);
	const p = $derived(saverPrefs.current);
	const saverMin = $derived(prefs.screensaverAfterMin);
	// The words both shells show (#1088).
	const wakeCopy = settingCopy('wakeMachineWithSaver');

	const CORNERS: { value: SaverCorner; label: string }[] = [
		{ value: 'bottomLeft', label: 'Bottom left' },
		{ value: 'bottomRight', label: 'Bottom right' },
		{ value: 'topLeft', label: 'Top left' },
		{ value: 'topRight', label: 'Top right' }
	];

	/** "22:00" for minutes of the day. */
	function hhmm(minute: number): string {
		return `${String(Math.floor(minute / 60)).padStart(2, '0')}:${String(minute % 60).padStart(2, '0')}`;
	}

	/** Minutes of the day from an `<input type="time">`, or null. */
	function minuteOf(value: string): number | null {
		const m = /^(\d{2}):(\d{2})/.exec(value);
		if (!m) return null;
		const minute = Number(m[1]) * 60 + Number(m[2]);
		return minute >= 0 && minute <= 1439 ? minute : null;
	}

	function setNight(which: 'nightStart' | 'nightEnd', value: string): void {
		const minute = minuteOf(value);
		if (minute !== null) saverPrefs.update({ [which]: minute });
	}
</script>

<StRow
	title="Screensaver after"
	sub="Show the screensaver after this long without a touch. Screen only: the machine sleeps on its own timer (Machine › Sleep after)."
>
	{#snippet control()}
		<div class="saver-control">
			<StSegment
				value={saverMin === 0 ? 'never' : 'after'}
				options={[
					{ value: 'never', label: 'Never' },
					{ value: 'after', label: 'After' }
				]}
				onChange={(v) => settings.set('screensaverAfterMin', v === 'never' ? 0 : saverMin > 0 ? saverMin : 30)}
			/>
			{#if saverMin > 0}
				<StStepper
					value={saverMin}
					label="Minutes"
					unit=" min"
					min={1}
					max={2147483647}
					onCommit={(v) => settings.set('screensaverAfterMin', Math.max(1, Math.round(v)))}
				/>
			{/if}
		</div>
	{/snippet}
</StRow>
<StRow title={wakeCopy.title} sub={wakeCopy.sub}>
	{#snippet control()}
		<StToggle
			on={prefs.wakeMachineWithSaver}
			onChange={(v) => settings.set('wakeMachineWithSaver', v)}
			label={wakeCopy.title}
		/>
	{/snippet}
</StRow>
<StRow title="Background" sub="Photos stay on this device and are not included in backups.">
	{#snippet control()}
		<StSegment
			value={p.background}
			options={[
				{ value: 'clock', label: 'Clock' },
				{ value: 'photos', label: 'Photos' },
				{ value: 'black', label: 'Black' }
			]}
			onChange={(v) => saverPrefs.update({ background: v as SaverBackground })}
		/>
	{/snippet}
</StRow>
{#if p.background === 'photos'}
	<SaverPhotoRows />
	<StRow title="Every">
		{#snippet control()}
			<StSegment
				equalWidth
				value={String(p.everySeconds)}
				options={[
					{ value: '10', label: '10 s' },
					{ value: '30', label: '30 s' },
					{ value: '60', label: '1 min' },
					{ value: '300', label: '5 min' }
				]}
				onChange={(v) => saverPrefs.update({ everySeconds: Number(v) })}
			/>
		{/snippet}
	</StRow>
	<StRow title="Fit" sub="Fill crops to the screen; Fit shows the whole photo on black.">
		{#snippet control()}
			<StSegment
				equalWidth
				value={p.fit ? 'fit' : 'fill'}
				options={[
					{ value: 'fill', label: 'Fill' },
					{ value: 'fit', label: 'Fit' }
				]}
				onChange={(v) => saverPrefs.update({ fit: v === 'fit' })}
			/>
		{/snippet}
	</StRow>
	<StRow title="Photo brightness">
		{#snippet control()}
			<StStepper
				value={p.brightness}
				label="Brightness"
				unit="%"
				step={5}
				min={1}
				max={100}
				onCommit={(v) => saverPrefs.update({ brightness: Math.round(v) })}
			/>
		{/snippet}
	</StRow>
{/if}
<StRow
	title="Night hours"
	sub="Dim clock during the selected hours. After 2 h without a touch, the screensaver always falls back to the dim clock."
>
	{#snippet control()}
		<StToggle on={p.nightOn} onChange={(v) => saverPrefs.update({ nightOn: v })} label="Night hours" />
	{/snippet}
</StRow>
{#if p.nightOn}
	<StRow title="Dim clock between">
		{#snippet control()}
			<div class="night">
				<input
					type="time"
					class="st-time"
					aria-label="Night starts"
					value={hhmm(p.nightStart)}
					onchange={(e) => setNight('nightStart', e.currentTarget.value)}
				/>
				<span>and</span>
				<input
					type="time"
					class="st-time"
					aria-label="Night ends"
					value={hhmm(p.nightEnd)}
					onchange={(e) => setNight('nightEnd', e.currentTarget.value)}
				/>
			</div>
		{/snippet}
	</StRow>
{/if}
<StRow title="Clock">
	{#snippet control()}
		<StToggle on={p.clockOn} onChange={(v) => saverPrefs.update({ clockOn: v })} label="Clock" />
	{/snippet}
</StRow>
<StRow title="Machine" sub="Its state, when it will be ready, and water or maintenance due.">
	{#snippet control()}
		<StToggle on={p.machineOn} onChange={(v) => saverPrefs.update({ machineOn: v })} label="Machine" />
	{/snippet}
</StRow>
<SaverWeatherRow />
<StRow title="Beans" sub="The active bag: days off roast, its freshness and shots left.">
	{#snippet control()}
		<StToggle on={p.beansOn} onChange={(v) => saverPrefs.update({ beansOn: v })} label="Beans" />
	{/snippet}
</StRow>
<StRow title="Last shot">
	{#snippet control()}
		<StToggle on={p.lastShotOn} onChange={(v) => saverPrefs.update({ lastShotOn: v })} label="Last shot" />
	{/snippet}
</StRow>
<SaverHeadlineRows />
{#if p.background !== 'clock'}
	<StRow title="Overlay corner" sub="Moves to the opposite corner every 30 min.">
		{#snippet control()}
			<StSelect
				value={p.corner}
				options={CORNERS}
				onChange={(v) => saverPrefs.update({ corner: v as SaverCorner })}
			/>
		{/snippet}
	</StRow>
{/if}

<style>
	.saver-control {
		display: flex;
		flex-direction: column;
		align-items: flex-end;
		gap: 8px;
	}
	.night {
		display: flex;
		align-items: center;
		gap: 8px;
		color: var(--fg-2);
	}
	.st-time {
		font-family: var(--font-mono);
		background: var(--bg-sunken);
		color: var(--fg-1);
		border: 1px solid var(--hairline-strong);
		border-radius: 8px;
		padding: 4px 8px;
		color-scheme: dark light;
	}
</style>
