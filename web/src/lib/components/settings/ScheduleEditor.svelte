<script lang="ts">
	/**
	 * Scheduled wake and sleep (`de1_domain::wake_schedule`): per-weekday wake
	 * times, sleep times and "sleep after the last shot". Every edit stores the
	 * whole schedule and pushes it to the core, which rebases it so a time
	 * already past never fires.
	 */
	import type { MachineSchedule, SleepTime, WakeTime } from '#lib/core/crema-core.js';
	import StSelect from './StSelect.svelte';
	import StToggle from './StToggle.svelte';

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
	const keepAwakeOptions = [
		{ value: '', label: 'Awake 4 h' },
		{ value: '30', label: 'Awake 30 min' },
		{ value: '60', label: 'Awake 1 h' },
		{ value: '120', label: 'Awake 2 h' }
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
	/** Every day reads as an empty list (the core's "every day"). */
	function toggleDay(days: readonly number[], iso: number): number[] {
		const all = days.length === 0 ? [1, 2, 3, 4, 5, 6, 7] : [...days];
		const next = all.includes(iso) ? all.filter((d) => d !== iso) : [...all, iso].sort();
		return next.length === 7 ? [] : next;
	}
	function dayOn(days: readonly number[], iso: number): boolean {
		return days.length === 0 || days.includes(iso);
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
			This Bengle also keeps the wake times itself, so it wakes with Crema closed.{/if} A wake never changes the
		selected profile.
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
						onclick={() => setWake(i, { days: toggleDay(w.days, d.iso) })}>{d.label}</button
					>
				{/each}
			</div>
			<StSelect
				value={w.keepAwakeMin != null ? String(w.keepAwakeMin) : ''}
				options={keepAwakeOptions}
				onChange={(v) => setWake(i, { keepAwakeMin: v ? Number(v) : undefined })}
			/>
			<StToggle on={w.enabled} onChange={(v) => setWake(i, { enabled: v })} label="Wake time on" />
			<button type="button" class="st-btn st-btn-secondary" onclick={() => set({ wakes: current.wakes.filter((_, j) => j !== i) })}>
				Remove
			</button>
		</div>
	{/each}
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
