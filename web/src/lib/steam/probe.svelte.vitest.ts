/** The milk probe's words and the person's answer (#857). */
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { flushSync } from 'svelte';
import { MilkProbeStatus, MilkStopCause, MilkStopPath, ProbeSource, StartPolicy, type MilkProbeRecord, type MilkProbeView } from '#lib/core/crema-core.js';
import { probeDone, probeName, probeProblemText, probeRun } from './probe.js';
import { MILK_STOP_KEY, MilkProbeStore } from './probe.svelte.js';

const view = (over: Partial<MilkProbeView> = {}): MilkProbeView => ({
	status: MilkProbeStatus.Armed,
	source: ProbeSource.DecentTemp,
	milkC: 42,
	targetC: 60,
	path: MilkStopPath.App,
	firmwarePending: false,
	timerS: 44,
	timerFromMilk: true,
	...over
});

describe('steaming with a probe', () => {
	const run = (over: Partial<MilkProbeView> = {}, at: number | null = 44) => probeRun(view(over), at, 'C');

	it('leads with the temperature and fills towards the target', () => {
		expect(run()).toMatchObject({ leads: true, stopNow: false, reading: '42 °C', to: '60 °C', note: null, sooner: null });
		expect(run()?.pct).toBeCloseTo(67.3, 1);
		expect(probeRun(view(), 44, 'F')).toMatchObject({ reading: '108 °F', to: '140 °F' });
	});

	it('is today’s card when the probe has no part in it', () => {
		expect(probeRun(null, 44, 'C')).toBeNull();
		expect(run({ status: MilkProbeStatus.Off, path: MilkStopPath.Off, targetC: undefined })).toBeNull();
		expect(run({ status: MilkProbeStatus.NoProbe })).toBeNull();
	});

	it.each([
		[MilkProbeStatus.ProbeLost, false, 'Probe lost. The timer stops it at 44 s.', 'Probe lost. The timer stops it.'],
		[MilkProbeStatus.ReadingDropped, false, 'Is the probe out of the milk? Stops at 44 s.', 'Is the probe out of the milk? Stops on the timer.'],
		[MilkProbeStatus.ProbeHot, false, 'Probe already at 42 °C. Stops at 44 s.', 'Probe already at 42 °C. Stops on the timer.'],
		[MilkProbeStatus.Stale, true, 'No new reading · timer backstop at 44 s', 'No new reading · timer backstop'],
		[MilkProbeStatus.NoReading, true, 'No new reading · timer backstop at 44 s', 'No new reading · timer backstop']
	])('%s names what stops it instead', (status, leads, known, unknown) => {
		expect(run({ status })).toMatchObject({ leads, note: known, warn: true });
		expect(run({ status }, null)?.note).toBe(unknown);
	});

	it('says what −5 s changed, when to stop, and when the Bengle takes over', () => {
		expect(run({ targetC: 52, soonerS: 5, soonerThanC: 60 })).toMatchObject({ to: '52 °C', sooner: '5 s sooner than 60 °C, this steam only' });
		expect(run({ status: MilkProbeStatus.StopNow, path: MilkStopPath.ObserveOnly, milkC: 61 })).toMatchObject({ stopNow: true, leads: true, reading: '61 °C' });
		expect(run({ firmwarePending: true })).toMatchObject({ note: 'The Bengle takes over from the next steam.', warn: false });
	});
});

describe('after the steam', () => {
	const rec = (over: Partial<MilkProbeRecord> = {}): MilkProbeRecord =>
		({ source: ProbeSource.DecentTemp, path: MilkStopPath.App, target_c: 60, lead_s: 1, stop: MilkStopCause.Probe, reading_at_stop_c: 60.2, ...over }) as MilkProbeRecord;

	it('says where it stopped, and the peak once it is in', () => {
		expect(probeDone(rec(), 34, 'C')?.title).toBe('Stopped at 60 °C');
		expect(probeDone(rec({ peak_after_stop_c: 63 }), 34, 'C')?.title).toBe('Stopped at 60 °C · peaked 63 °C');
	});
	it('says when the timer got there first', () => {
		expect(probeDone(rec({ stop: MilkStopCause.Timer, reading_at_stop_c: 52 }), 44, 'C')).toEqual({ title: 'The timer stopped it at 44 s', sub: 'The milk was at 52 °C, not 60 °C.' });
		expect(probeDone(rec({ stop: MilkStopCause.Timer, reading_at_stop_c: 59.8 }), 44, 'C')?.title).toBe('Stopped at 60 °C');
	});
	it('says nothing of a steam it wasn’t to stop, or didn’t read', () => {
		expect(probeDone(null, 34, 'C')).toBeNull();
		expect(probeDone(rec({ target_c: undefined, path: MilkStopPath.Off }), 34, 'C')).toBeNull();
		expect(probeDone(rec({ reading_at_stop_c: undefined }), 34, 'C')).toBeNull();
	});
});

it('names the probe, and why its link ended', () => {
	expect(probeName(ProbeSource.Meater)).toBe('MEATER');
	expect(probeName(null, 'decent-temp')).toBe('Decent Temp');
	expect(probeName(null, 'a newer one')).toBe('Milk probe');
	expect(probeProblemText(null)).toBeNull();
	expect(probeProblemText({ kind: 'failed', step: 'connect', message: 'no' })).toBe('Couldn’t connect (connect): no');
});

describe('whether it may stop steam', () => {
	let ui: { milkProbe: MilkProbeView | null; de1State: 'ready' | 'idle'; startPolicy: StartPolicy };
	const setTarget = vi.fn();
	const open = () => {
		const store = new MilkProbeStore();
		store.bind({ ui: () => ui, setTarget });
		flushSync();
		return store;
	};
	beforeEach(() => {
		localStorage.clear();
		setTarget.mockReset();
		ui = { milkProbe: view({ status: MilkProbeStatus.Ready, path: MilkStopPath.Off, targetC: undefined }), de1State: 'ready', startPolicy: StartPolicy.AppStart };
	});

	it('asks once a probe reads, and gives the core no target before a yes', () => {
		const store = open();
		expect([store.asks, store.on, store.allowed]).toEqual([true, false, false]);
		store.setStopAt(65);
		expect(setTarget.mock.calls).toEqual([[null], [null]]);
		ui.milkProbe = view({ status: MilkProbeStatus.NoProbe });
		expect(open().asks).toBe(false);
	});
	it('keeps the answer and the temperature, and takes the target away on a no', () => {
		const store = open();
		store.allow(true);
		store.setStopAt(55);
		expect(setTarget.mock.calls).toEqual([[null], [60], [55]]);
		setTarget.mockReset();
		const again = open();
		expect(setTarget.mock.calls).toEqual([[55]]);
		expect([again.asks, again.on]).toEqual([false, true]);
		again.allow(false);
		expect(setTarget).toHaveBeenLastCalledWith(null);
		expect(open().asks).toBe(false);
	});
	it.each(['nonsense', '{"stop":"yes","atC":60}', '{"stop":1}', 'null'])('reads %s as not asked', (stored) => {
		localStorage.setItem(MILK_STOP_KEY, stored);
		expect([open().asks, setTarget.mock.calls]).toEqual([true, [[null]]]);
	});
	it('falls back to 60 °C for a temperature out of range', () => {
		localStorage.setItem(MILK_STOP_KEY, '{"stop":true,"atC":90}');
		open();
		expect(setTarget).toHaveBeenCalledWith(60);
	});
	it('a yes that can’t be taken back on disk doesn’t come back', () => {
		const store = open();
		store.allow(true);
		const full = vi.spyOn(localStorage, 'setItem').mockImplementation(() => {
			throw new Error('full');
		});
		store.allow(false);
		expect(full).toHaveBeenCalledOnce();
		full.mockRestore();
		expect(open().allowed).toBe(false);
	});
	it('only says when on a DE1 that steams from its group head; a Bengle’s own probe stops it', () => {
		ui.startPolicy = StartPolicy.GroupHeadOnly;
		ui.milkProbe = view({ status: MilkProbeStatus.Ready, path: MilkStopPath.ObserveOnly });
		const store = open();
		store.allow(true);
		expect([store.cueOnly, store.on, store.stopsNext]).toEqual([true, false, false]);
		ui.milkProbe = view({ status: MilkProbeStatus.Ready, source: ProbeSource.BengleWired, path: MilkStopPath.Firmware });
		const bengle = open();
		expect([bengle.cueOnly, bengle.on, bengle.stopsNext]).toEqual([false, true, true]);
	});
	it('doesn’t promise a stop for a hot probe, or a step for a time', () => {
		ui.milkProbe = view({ status: MilkProbeStatus.ProbeHot });
		const hot = open();
		hot.allow(true);
		expect([hot.on, hot.stopsNext]).toEqual([true, false]);
		ui.milkProbe = view({ status: MilkProbeStatus.Ready, path: MilkStopPath.Off });
		expect(open().stopsNext).toBe(false);
	});
});
