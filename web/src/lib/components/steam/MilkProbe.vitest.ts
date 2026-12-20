/** The milk probe on the Steam cards and Devices (#857): each state's words and buttons. */
import '#lib/testing/dom-stubs.js';
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, unmount, type Component } from 'svelte';
import { initTestWasm } from '#lib/testing/test-init.js';
import { MilkProbeStatus, MilkStopCause, MilkStopPath, ProbeSource, StartPolicy, SteamMilkStatus, SteamTopUp, SteamTimeSource, type MilkProbeView } from '#lib/core/crema-core.js';
import { BrewParamState } from '#lib/components/brew/brew-params.svelte.js';
import SteamStepRows from '#lib/components/recipes/SteamStepRows.svelte';
import SteamStepper from '#lib/components/brew/SteamStepper.svelte';
import { getMilkProbeStore } from '#lib/steam/probe.svelte.js';
import { getSteamMilkStore } from '#lib/steam/store.svelte.js';
import { getSettingsStore } from '#lib/settings/index.js';
import MilkProbeCard from './MilkProbeCard.svelte';
import ProbeFirstSheet from './ProbeFirstSheet.svelte';
import SteamRestCard from './SteamRestCard.svelte';
import SteamRunCard from './SteamRunCard.svelte';
import SteamStepCard from './SteamStepCard.svelte';

Element.prototype.animate = vi.fn(() => ({ cancel: vi.fn(), finish: vi.fn() }) as unknown as Animation);

const probe = getMilkProbeStore();
const setTarget = vi.fn();
let component: ReturnType<typeof mount> | null = null;

const base: MilkProbeView = { status: MilkProbeStatus.Ready, source: ProbeSource.DecentTemp, milkC: 5, targetC: 60, path: MilkStopPath.App, firmwarePending: false, timerS: 44, timerFromMilk: true };
const set = (milkProbe: MilkProbeView | null, startPolicy = StartPolicy.AppStart) => probe.bind({ ui: () => ({ milkProbe, de1State: 'ready', startPolicy }), setTarget });

beforeAll(initTestWasm);
beforeEach(() => {
	getSettingsStore().reset();
	getSteamMilkStore().view = { status: SteamMilkStatus.Set, milkG: 142, appliedMilkG: 142, appliedS: 34, flowMlS: 1.2 } as never;
	set(base);
	probe.allow(true);
	probe.setStopAt(60);
});
afterEach(() => {
	if (component) unmount(component);
	component = null;
	document.body.innerHTML = '';
});

function render<P extends Record<string, unknown>>(what: Component<P>, props: P) {
	if (component) unmount(component);
	document.body.innerHTML = '';
	component = mount(what, { target: document.body, props });
	flushSync();
	const button = (name: string) => [...document.querySelectorAll('button')].find((b) => b.textContent?.trim() === name || b.getAttribute('aria-label') === name);
	return {
		text: () => (flushSync(), document.body.textContent?.replace(/\s+/g, ' ').trim() ?? ''),
		button,
		tap: (name: string) => (button(name)!.click(), flushSync())
	};
}

describe('the Steam card', () => {
	const card = () => render(SteamStepper as never, { params: new BrewParamState(() => ({ dose: 18, yield: 36, brewTemp: 93, preinf: 8 })) });

	it('shows Stop at and the backstop; Change shows the time behind it', () => {
		const c = card();
		expect(c.text()).toContain('stop at');
		expect(c.text()).toContain('Milk 5 °CDecent TempAlpha Backstop: the timer, at 44 s for 142 g milk. Change');
		c.tap('65 °C');
		expect(setTarget).toHaveBeenLastCalledWith(65);
		c.tap('Change');
		expect(c.text()).not.toContain('stop at');
		expect(c.button('30 s')).toBeDefined();
		c.tap('Done');
		expect(c.text()).toContain('stop at');
	});
	it('the dot takes the yes back, and Time returns', () => {
		const c = card();
		c.tap('Toggle Steam');
		expect(setTarget).toHaveBeenLastCalledWith(null);
		expect(c.text()).not.toContain('stop at');
		expect(c.text()).toContain('The probe only shows the temperature. The timer stops steam.');
	});
	it('warns when the backstop is the person’s own time, or the probe is hot', () => {
		set({ ...base, timerS: 12, timerFromMilk: false });
		expect(card().text()).toContain('Backstop: the timer, at 12 s. That’s your own time, so it may stop first. Change');
		set({ ...base, status: MilkProbeStatus.ProbeHot, milkC: 58, timerS: 34 });
		expect(card().text()).toContain('Put the probe in cold milk first. Until then steam stops on the timer, at 34 s.');
	});
	it('keeps Time on a group-head DE1, and says when', () => {
		set({ ...base, path: MilkStopPath.ObserveOnly, timerS: 34 }, StartPolicy.GroupHeadOnly);
		const c = card();
		expect(c.text()).not.toContain('stop at');
		expect(c.text()).toContain('Timer set for 142 g milk. Crema says “Stop now” at 60 °C. Change');
		c.tap('Change');
		expect(c.text()).toContain('stop at');
	});
	it('is as before with no probe', () => {
		set(null);
		const c = card();
		expect(c.text()).not.toMatch(/stop at|Milk|Alpha|Backstop/);
		expect(c.text()).toContain('Set for 142 g milk');
		expect(c.button('Toggle Steam')).toBeUndefined();
	});
});

describe('the steaming card', () => {
	const run = { stopsAtS: 44, milkG: 142, appStop: true, canStopSooner: true, puffing: false };
	const card = (over: Partial<MilkProbeView>, r = {}, props = {}) => {
		set({ ...base, status: MilkProbeStatus.Armed, milkC: 42, ...over });
		return render(SteamRunCard as never, { run: { ...run, ...r }, elapsedSec: 23.4, unit: 'g', onSooner: vi.fn(), onStop: vi.fn(), ...props });
	};

	it('leads with the temperature; the seconds and the backstop go under it', () => {
		const c = card({});
		expect(c.text()).toBe('ModeAlpha Steam 42 °C → 60 °C 142 g milk · 23 s so far · timer backstop at 44 s −5 s Stop');
		expect(card({}, {}, { phone: true }).text()).toContain('Steaming 42 °C → 60 °C −5 s Stop 23 s so far · timer backstop at 44 s Alpha');
	});
	it('goes back to the timer when the probe is lost, with its buttons', () => {
		const c = card({ status: MilkProbeStatus.ProbeLost, milkC: undefined });
		expect(c.text()).toContain('23.4 / 44s Probe lost. The timer stops it at 44 s.');
		expect(c.button('Stop')).toBeDefined();
	});
	it('says when on a group-head DE1, and offers no buttons', () => {
		const ghc = { path: MilkStopPath.ObserveOnly };
		expect(card(ghc, { appStop: false, stopsAtS: 34 }).text()).toContain('the timer stops it at 34 s Crema says when. You stop it at the group head.');
		const now = card({ ...ghc, status: MilkProbeStatus.StopNow, milkC: 61 }, { appStop: false, stopsAtS: 34 });
		expect(now.text()).toBe('ModeAlpha Stop now 61 °C Stop at the group head. If you don’t, the timer stops it at 34 s.');
		expect(document.querySelectorAll('button')).toHaveLength(0);
	});
});

describe('Brew at rest, and a recipe’s step', () => {
	const rest = (v: object, phone = false) =>
		render(SteamRestCard as never, { view: { flowMlS: 1.2, ...v }, lastStop: { steamingS: 34, milkG: 142 }, unit: 'g', phone, onTopUp: vi.fn(), onCalibrate: vi.fn() });
	const note = { note: { milkG: 142, containerId: '', seconds: 34 } };

	it('says what stops the next steam', () => {
		expect(rest(note).text()).toBe('SteamAlpha Steam stops at 60 °C Milk 5 °C · 142 g milk Timer backstop at 44 s');
		expect(rest(note, true).text()).toBe('Steam stops at 60 °C milk 5 °C 142 g milk · timer backstop at 44 s Alpha');
		set({ ...base, status: MilkProbeStatus.ProbeHot });
		expect(rest(note).text()).toContain('Steam set · 34 s');
	});
	it('says what it read at the stop', () => {
		const done = { source: ProbeSource.DecentTemp, path: MilkStopPath.App, target_c: 60, lead_s: 1, stop: MilkStopCause.Probe, reading_at_stop_c: 60, peak_after_stop_c: 63 };
		set({ ...base, done });
		expect(rest({ topUp: SteamTopUp.Offered }).text()).toContain('Stopped at 60 °C · peaked 63 °C 34 s of steam · 142 g milk Wipe the wand.');
		set({ ...base, done: { ...done, stop: MilkStopCause.Timer, reading_at_stop_c: 52 } });
		expect(rest({ topUp: SteamTopUp.Offered }).text()).toContain('The timer stopped it at 34 s The milk was at 52 °C, not 60 °C.');
	});
	it('a step by milk names the temperature; a step for a time keeps its time', () => {
		const step = (kind: string, title: string) => render(SteamStepCard as never, { card: { kind, title, sub: '', calibrate: false, ready: true }, poured: 1, groupHead: false, onCalibrate: vi.fn() }).text();
		expect(step('set', 'Steam set · 28 s')).toContain('Steam stops at 60 °C Milk 5 °C · timer backstop at 44 s Alpha');
		expect(step('notSet', 'Steam time not set')).toContain('Steam time not set Milk 5 °C · the probe stops it at 60 °C Alpha');
		set({ ...base, path: MilkStopPath.Off, targetC: undefined });
		expect(step('time', 'Steam for 20 s')).toBe('Steam for 20 s Wand in the milk, then start steam.');
	});
});

describe('a recipe’s Steam step in the editor', () => {
	const rows = (time: object, d: object = { milkG: 130, milkFinishC: 60 }) =>
		render(SteamStepRows as never, { d, time: { seconds: 31, source: SteamTimeSource.Planned, ...time }, jugs: [], readOnly: false, onField: vi.fn(), onChooseJug: vi.fn() }).text();

	it('by milk, the finish is measured and the time is the backstop', () => {
		const text = rows({ backstopS: 41 });
		expect(text).toContain('Measured by Decent Temp Alpha');
		expect(text).toContain('Backstop 41 s The timer, if the probe doesn’t stop it first');
		expect(text).not.toContain('Estimated');
	});
	it('keeps the steam time for a step for a time, with no probe, and after a no', () => {
		expect(rows({ source: SteamTimeSource.Step }, { steamS: 20 })).not.toMatch(/Measured|Backstop/);
		probe.allow(false);
		expect(rows({ backstopS: 41 })).toMatch(/Estimated, not measured.*Steam time ≈ 31 s/);
		probe.allow(true);
		set(null);
		expect(rows({})).toMatch(/Estimated, not measured.*Steam time ≈ 31 s/);
	});
});

describe('the first connect', () => {
	const app = (locked = false) => ({ scaleAssignmentLocked: locked, state: { current: {} } });
	const ask = (locked = false, policy = StartPolicy.AppStart, over = {}) => {
		localStorage.clear();
		// A page that was never asked.
		vi.spyOn(probe, 'asks', 'get').mockReturnValue(true);
		set({ ...base, path: MilkStopPath.Off, ...over }, policy);
		return render(ProbeFirstSheet as never, { app: app(locked) });
	};
	afterEach(() => vi.restoreAllMocks());

	it('asks, and a yes or a no is the answer', () => {
		const c = ask();
		expect(c.text()).toContain('Decent Temp is connected');
		expect(c.text()).toContain('Crema can stop steam when the probe reads your temperature, 60 °C to start with. The steam timer stays on as a backstop.');
		c.tap('Only show the temperature');
		expect(setTarget).toHaveBeenLastCalledWith(null);
		c.tap('Stop steam with the probe');
		expect(setTarget).toHaveBeenLastCalledWith(60);
	});
	it('closing it is a no', () => {
		const c = ask();
		c.tap('Close');
		expect(setTarget).toHaveBeenLastCalledWith(null);
		expect(probe.allowed).toBe(false);
	});
	it('never covers Stop, and promises a group-head DE1 no stop', () => {
		expect(ask(true).text()).toBe('');
		expect(ask(false, StartPolicy.GroupHeadOnly).text()).toContain('Crema can say “Stop now” when the probe reads your temperature');
	});
});

describe('Devices, Milk probe', () => {
	const card = (thermometer: object) => {
		const app = { state: { current: { thermometer } }, connectThermometer: vi.fn(), disconnectThermometer: vi.fn(), retryReconnect: vi.fn() };
		return { app, ...render(MilkProbeCard as never, { app }) };
	};
	it('connects, reads and disconnects', () => {
		set(null);
		const off = card({ state: 'idle', model: null, problem: null });
		expect(off.text()).toContain('Not connected');
		off.tap('Connect');
		expect(off.app.connectThermometer).toHaveBeenCalledOnce();
		set({ ...base, source: ProbeSource.Meater, batteryPct: 80 });
		const on = card({ state: 'ready', model: 'meater', problem: null });
		expect(on.text()).toContain('Connected MEATER Milk5 °C SteamStops at 60 °C Battery80%');
		on.tap('Disconnect');
		expect(on.app.disconnectThermometer).toHaveBeenCalledOnce();
		probe.allow(false);
		expect(on.text()).toContain('Not stopped');
	});
	it('a Bengle’s own probe is plugged in, with nothing to tap', () => {
		set({ ...base, source: ProbeSource.BengleWired, path: MilkStopPath.Firmware });
		const c = card({ state: 'idle', model: null, problem: null });
		expect(c.text()).toContain('Plugged in Bengle’s own probe');
		expect(c.text()).toContain('The Bengle reads it and stops steam itself.');
		expect(document.querySelectorAll('button')).toHaveLength(0);
	});
	it('says why a link ended', () => {
		set(null);
		const c = card({ state: 'failed', model: 'meater', problem: { kind: 'no-data' } });
		expect(c.text()).toContain('The probe stopped sending.');
		expect(c.button('Try again')).toBeDefined();
	});
});
