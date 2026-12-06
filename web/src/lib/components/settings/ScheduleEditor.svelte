<script lang="ts">
	/**
	 * Scheduled wake and sleep (`de1_domain::wake_schedule`): per-weekday wake
	 * times, sleep times and "sleep after the last shot". Every edit stores the
	 * whole schedule and pushes it to the core, which rebases it so a time
	 * already past never fires.
	 */
	import type { MachineSchedule, SleepTime, WakeTime } from '#lib/core/crema-core.js';
	import { canToggleDay, dayOn, toggleDay } from '#lib/settings/schedule-days.js';
	import StSelect from './StSelect.svelte';
	import StToggle from './StToggle.svelte';
	import { firmwareWakeWindowPlanJson } from '#lib/wasm/de1_wasm.js';
	import type { FirmwareWakeWindowPlan } from '#lib/core/crema-core.js';

	let {
		schedule,
		isBengle,
		onChange
	}: {
		schedule: MachineSchedule | null;
		isBengle: boolean;
		onChange: (next: MachineSchedule) => void;
	} = $props();

	type Wake = WakeTime & { days: number[] };
	type Sleep = SleepTime & { days: number[] };
	type Full = MachineSchedule & { wakes: Wake[]; sleeps: Sleep[] };
	/** The schedule with its optional lists filled in. */
	const current = $derived.by<Full>(() => {
		const s = schedule ?? { enabled: false };
		return {
			...s,
			wakes: (s.wakes ?? []).map((w) => ({ ...w, days: w.days ?? [] })),
			sleeps: (s.sleeps ?? []).map((x) => ({ ...x, days: x.days ?? [] }))
		};
	});

	/**
	 * Firmware entries past the Bengle's limit (#678), from the core's
	 * `firmware_wake_window_plan`. Only on a Bengle: a classic DE1 has no limit.
	 */
	const wakePlan = $derived.by<FirmwareWakeWindowPlan | null>(() => {
		if (!isBengle || !current.enabled) return null;
		try {
			return JSON.parse(firmwareWakeWindowPlanJson(JSON.stringify(current))) as FirmwareWakeWindowPlan;
		} catch {
			return null;
		}
	});
	const droppedWakes = $derived(wakePlan?.dropped ?? 0);

	/** ISO weekdays, Monday first. */
	const DAYS: readonly { iso: number; label: string }[] = [
		{ iso: 1, label: 'M' },
		{ iso: 2, label: 'T' },
		{ iso: 3, label: 'W' },
		{ iso: 4, label: 'T' },
		{ iso: 5, label: 'F' },
		{ iso: 6, label: 'S' },
		{ iso: 7, label: 'S' }
	];
	const DAY_NAMES = ['Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat', 'Sun'];
	/** A wake on a classic DE1 always ends in sleep (decision B1-sleep):
	 *  after its last use, 30 min by default, and by its cap, 2 h by default.
	 *  Unset = the default. */
	const afterUseOptions = [
		{ value: '15', label: 'Sleep 15 min after use' },
		{ value: '', label: 'Sleep 30 min after use' },
		{ value: '60', label: 'Sleep 1 h after use' },
		{ value: '90', label: 'Sleep 90 min after use' }
	];
	const capOptions = [
		{ value: '60', label: 'at most 1 h' },
		{ value: '', label: 'at most 2 h' },
		{ value: '180', label: 'at most 3 h' },
		{ value: '240', label: 'at most 4 h' }
	];
	/** A Bengle's own firmware window, ending sooner at the next sleep. */
	const keepAwakeOptions = [
		{ value: '', label: 'Bengle awake 4 h' },
		{ value: '30', label: 'Bengle awake 30 min' },
		{ value: '60', label: 'Bengle awake 1 h' },
		{ value: '120', label: 'Bengle awake 2 h' }
	];
	const afterShotOptions = [
		{ value: '', label: 'Off' },
		{ value: '10', label: '10 min' },
		{ value: '20', label: '20 min' },
		{ value: '30', label: '30 min' },
		{ value: '60', label: '1 h' }
	];

	function hhmm(t: { hour: number; minute: number }): string {
		return `${String(t.hour).padStart(2, '0')}:${String(t.minute).padStart(2, '0')}`;
	}
	function parseTime(v: string): { hour: number; minute: number } | null {
		const m = /^(\d{1,2}):(\d{2})$/.exec(v);
		if (!m) return null;
		const hour = Number(m[1]);
		const minute = Number(m[2]);
		return hour < 24 && minute < 60 ? { hour, minute } : null;
	}
	function set(patch: Partial<MachineSchedule>): void {
		onChange({ ...current, ...patch });
	}
	function setWake(i: number, patch: Partial<Wake>): void {
		set({ wakes: current.wakes.map((w, j) => (j === i ? { ...w, ...patch } : w)) });
	}
	function setSleep(i: number, patch: Partial<Sleep>): void {
		set({ sleeps: current.sleeps.map((s, j) => (j === i ? { ...s, ...patch } : s)) });
	}
</script>

<div class="sched">
	<div class="sched-row">
		<span class="sched-label">Wake and sleep on a schedule</span>
		<StToggle on={current.enabled} onChange={(v) => set({ enabled: v })} label="Wake and sleep on a schedule" />
	</div>
	<p class="sched-note">
		Works while Crema is open in this tab.{#if isBengle}
			This Bengle also keeps the wake times itself, so it wakes with Crema closed, and stays awake for its window.{:else}
			Each wake sleeps the machine again after use.{/if} A wake never changes the selected profile.
	</p>

	{#each current.wakes as w, i (i)}
		<div class="sched-entry" aria-label={`Wake at ${hhmm(w)}`}>
			<span class="sched-kind">Wake</span>
			<input
				type="time"
				value={hhmm(w)}
				aria-label="Wake time"
				onchange={(e) => {
					const t = parseTime(e.currentTarget.value);
					if (t) setWake(i, t);
				}}
			/>
			<div class="sched-days">
				{#each DAYS as d, k (d.iso)}
					<button
						type="button"
						class="sched-day"
						class:is-on={dayOn(w.days, d.iso)}
						aria-pressed={dayOn(w.days, d.iso)}
						aria-label={DAY_NAMES[k]}
						disabled={!canToggleDay(w.days, d.iso)}
						title={canToggleDay(w.days, d.iso) ? undefined : 'The last day stays: turn the time off instead'}
						onclick={() => setWake(i, { days: toggleDay(w.days, d.iso) })}>{d.label}</button
					>
				{/each}
			</div>
			{#if isBengle}
				<!-- A Bengle's firmware window is its keep-awake: the core runs no
				     after-use sleep on one. -->
				<StSelect
					value={w.keepAwakeMin != null ? String(w.keepAwakeMin) : ''}
					options={keepAwakeOptions}
					onChange={(v) => setWake(i, { keepAwakeMin: v ? Number(v) : undefined })}
				/>
			{:else}
				<StSelect
					value={w.sleepAfterUseMin != null && w.sleepAfterUseMin !== 30 ? String(w.sleepAfterUseMin) : ''}
					options={afterUseOptions}
					onChange={(v) => setWake(i, { sleepAfterUseMin: v ? Number(v) : undefined })}
				/>
				<StSelect
					value={w.sleepCapMin != null && w.sleepCapMin !== 120 ? String(w.sleepCapMin) : ''}
					options={capOptions}
					onChange={(v) => setWake(i, { sleepCapMin: v ? Number(v) : undefined })}
				/>
			{/if}
			<StToggle on={w.enabled} onChange={(v) => setWake(i, { enabled: v })} label="Wake time on" />
			<button type="button" class="st-btn st-btn-secondary" onclick={() => set({ wakes: current.wakes.filter((_, j) => j !== i) })}>
				Remove
			</button>
		</div>
	{/each}
	{#if droppedWakes > 0}
		<!-- #678: the core counts the firmware entries past the Bengle's 32;
		     the push still sends the first 32, and saving is never blocked. -->
		<p class="sched-note sched-dropped" role="status">
			Your Bengle can hold {wakePlan?.cap} wake times. The last {droppedWakes} won't wake it.
		</p>
	{/if}
	{#each current.sleeps as s, i (i)}
		<div class="sched-entry" aria-label={`Sleep at ${hhmm(s)}`}>
			<span class="sched-kind">Sleep</span>
			<input
				type="time"
				value={hhmm(s)}
				aria-label="Sleep time"
				onchange={(e) => {
					const t = parseTime(e.currentTarget.value);
					if (t) setSleep(i, t);
				}}
			/>
			<div class="sched-days">
				{#each DAYS as d, k (d.iso)}
					<button
						type="button"
						class="sched-day"
						class:is-on={dayOn(s.days, d.iso)}
						aria-pressed={dayOn(s.days, d.iso)}
						aria-label={DAY_NAMES[k]}
						disabled={!canToggleDay(s.days, d.iso)}
						title={canToggleDay(s.days, d.iso) ? undefined : 'The last day stays: turn the time off instead'}
						onclick={() => setSleep(i, { days: toggleDay(s.days, d.iso) })}>{d.label}</button
					>
				{/each}
			</div>
			<StToggle on={s.enabled} onChange={(v) => setSleep(i, { enabled: v })} label="Sleep time on" />
			<button type="button" class="st-btn st-btn-secondary" onclick={() => set({ sleeps: current.sleeps.filter((_, j) => j !== i) })}>
				Remove
			</button>
		</div>
	{/each}
	<div class="sched-row">
		<button
			type="button"
			class="st-btn st-btn-secondary"
			onclick={() => set({ wakes: [...current.wakes, { hour: 7, minute: 0, days: [], enabled: true }] })}
		>
			Add wake time
		</button>
		<button
			type="button"
			class="st-btn st-btn-secondary"
			onclick={() => set({ sleeps: [...current.sleeps, { hour: 22, minute: 0, days: [], enabled: true }] })}
		>
			Add sleep time
		</button>
	</div>
	<div class="sched-row">
		<span class="sched-label">Sleep after the last shot</span>
		<StSelect
			value={current.sleepAfterShotMin != null ? String(current.sleepAfterShotMin) : ''}
			options={afterShotOptions}
			onChange={(v) => set({ sleepAfterShotMin: v ? Number(v) : undefined })}
		/>
	</div>
</div>

<style>
	.sched {
		display: flex;
		flex-direction: column;
		gap: 10px;
		padding: 12px 16px;
	}
	.sched-row,
	.sched-entry {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 8px;
	}
	.sched-label {
		flex: 1;
	}
	.sched-kind {
		min-width: 3.5em;
		color: var(--fg-3);
	}
	.sched-note {
		margin: 0;
		color: var(--fg-3);
		font-size: 0.9em;
	}
	.sched-days {
		display: flex;
		gap: 2px;
	}
	.sched-day {
		width: 28px;
		height: 28px;
		border-radius: 50%;
		border: 0;
		background: rgba(var(--tint-rgb), 0.06);
		font-family: var(--font-sans);
		color: var(--fg-3);
		cursor: pointer;
	}
	.sched-day.is-on {
		background: var(--copper-500);
		color: var(--fg-on-accent);
	}
</style>
