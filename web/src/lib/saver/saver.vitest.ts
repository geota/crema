/**
 * The web saver's raise, dismiss and wake rules (SS3, #841), through the
 * real core (`SaverPresence`, `saver_busy`). A tap wakes the DE1 only from a
 * sleep Crema's own idle timer sent, with "Wake machine with screensaver" on
 * and the link up (#1077); leaving the tab or the app never wakes it.
 */
import { describe, expect, it, vi } from 'vitest';
import { MachineState, SaverChange } from '#lib/core/crema-core.js';
import { ScreensaverState, saverBusyInput, tapSaver, type SaverMachine } from './saver.svelte.js';
import { saverBusy } from './rules.js';

function rig() {
	let now = 1_000_000;
	const saver = new ScreensaverState(() => now);
	return {
		saver,
		advance(ms: number) {
			now += ms;
		}
	};
}

const asleep: SaverMachine = {
	de1State: 'ready',
	machineStateName: MachineState.Sleep,
	shotInProgress: false,
	profileUploadProgress: null
};

describe('the saver and the machine', () => {
	it('a sleep nobody in the app asked for raises it; waking by hand hides it', () => {
		const { saver } = rig();
		expect(saver.machineState(MachineState.Idle, MachineState.Sleep, false, false)).toBe(SaverChange.Raise);
		expect(saver.visible).toBe(true);
		expect(saver.machineState(MachineState.Sleep, MachineState.Idle, false, false)).toBe(SaverChange.Dismiss);
		expect(saver.visible).toBe(false);
	});

	it("the power button's sleep, a connect to a sleeping DE1 and a flash don't raise it", () => {
		const { saver } = rig();
		saver.appSleepRequested();
		expect(saver.machineState(MachineState.Idle, MachineState.GoingToSleep, false, false)).toBe(SaverChange.Keep);
		expect(saver.visible).toBe(false);
		expect(saver.machineState(null, MachineState.Sleep, false, false)).toBe(SaverChange.Keep);
		expect(saver.machineState(MachineState.Idle, MachineState.Sleep, true, false)).toBe(SaverChange.Keep);
		expect(saver.visible).toBe(false);
	});

	it("no sleep raises it during a recipe run", () => {
		const { saver } = rig();
		expect(saver.machineState(MachineState.Idle, MachineState.Sleep, false, true)).toBe(SaverChange.Keep);
		expect(saver.visible).toBe(false);
	});

	it.each([
		['a shot', MachineState.Espresso],
		['steam', MachineState.Steam],
		['hot water', MachineState.HotWater],
		['a flush', MachineState.HotWaterRinse]
	])('%s begun at the DE1 hides it', (_name, flow) => {
		const { saver } = rig();
		saver.show();
		expect(saver.machineState(MachineState.Idle, flow, false, false)).toBe(SaverChange.Dismiss);
		expect(saver.visible).toBe(false);
		expect(saver.machineState(flow, MachineState.Idle, false, false)).toBe(SaverChange.Keep);
		expect(saver.visible).toBe(false);
	});

	it("the schedule's wake leaves it up", () => {
		const { saver } = rig();
		saver.show();
		saver.scheduleWoke();
		expect(saver.machineState(MachineState.Sleep, MachineState.Idle, false, false)).toBe(SaverChange.Keep);
		expect(saver.visible).toBe(true);
	});
});

describe('a tap wakes only the idle timer’s sleep (#1077)', () => {
	it('wakes a DE1 the idle timer put to sleep', () => {
		const { saver, advance } = rig();
		saver.idleSleepSent();
		advance(2_000);
		saver.machineState(MachineState.Idle, MachineState.Sleep, false, false);
		expect(saver.visible).toBe(true);
		const wake = vi.fn();
		expect(tapSaver(saver, true, asleep, wake)).toBe(true);
		expect(wake).toHaveBeenCalledTimes(1);
		expect(saver.visible).toBe(false);
	});

	it('leaves a sleep someone chose, the setting off, or no link alone', () => {
		const cases: [string, (s: ScreensaverState) => void, boolean, SaverMachine][] = [
			['a GHC sleep', (s) => s.machineState(MachineState.Idle, MachineState.Sleep, false, false), true, asleep],
			['the power button', (s) => {
				s.appSleepRequested();
				s.machineState(MachineState.Idle, MachineState.Sleep, false, false);
				s.show();
			}, true, asleep],
			['the schedule', (s) => {
				s.appSleepRequested();
				s.machineState(MachineState.Idle, MachineState.Sleep, false, false);
				s.show();
			}, true, asleep],
			['setting off', (s) => {
				s.idleSleepSent();
				s.machineState(MachineState.Idle, MachineState.Sleep, false, false);
			}, false, asleep],
			['no link', (s) => {
				s.idleSleepSent();
				s.machineState(MachineState.Idle, MachineState.Sleep, false, false);
			}, true, { ...asleep, de1State: 'reconnecting' }],
			['still going to sleep', (s) => {
				s.idleSleepSent();
				s.machineState(MachineState.Idle, MachineState.GoingToSleep, false, false);
			}, true, { ...asleep, machineStateName: MachineState.GoingToSleep }],
			['asleep at connect', (s) => {
				s.machineState(null, MachineState.Sleep, false, false);
				s.show();
			}, true, asleep]
		];
		for (const [name, setUp, setting, machine] of cases) {
			const { saver } = rig();
			setUp(saver);
			expect(saver.visible, name).toBe(true);
			const wake = vi.fn();
			expect(tapSaver(saver, setting, machine, wake), name).toBe(false);
			expect(wake, name).not.toHaveBeenCalled();
			expect(saver.visible, name).toBe(false);
		}
	});

	it("a sleep long after the timer's Sleep is someone else's", () => {
		const { saver, advance } = rig();
		saver.idleSleepSent();
		advance(15_000);
		saver.machineState(MachineState.Idle, MachineState.Sleep, false, false);
		const wake = vi.fn();
		tapSaver(saver, true, asleep, wake);
		expect(wake).not.toHaveBeenCalled();
	});

	it('the saver going away without a tap never wakes; only one tap counts', () => {
		const { saver } = rig();
		saver.idleSleepSent();
		saver.machineState(MachineState.Idle, MachineState.Sleep, false, false);
		// Leaving the app, a busy run, anything but a tap.
		saver.hide();
		const wake = vi.fn();
		// A late tap on a saver already gone does nothing.
		expect(tapSaver(saver, true, asleep, wake)).toBe(false);
		expect(wake).not.toHaveBeenCalled();
	});
});

describe('the busy guard', () => {
	const idle: SaverMachine = { de1State: 'ready', machineStateName: MachineState.Idle, shotInProgress: false, profileUploadProgress: null };

	it("a recipe run's hold keeps the idle saver away; an idle machine doesn't", () => {
		expect(saverBusy(saverBusyInput(idle, false, 'idle', false))).toBe(false);
		expect(saverBusy(saverBusyInput(idle, true, 'idle', false))).toBe(true);
		// The old facade's guided brew, live or paused; armed doesn't hold it.
		expect(saverBusy(saverBusyInput(idle, false, 'running', false))).toBe(true);
		expect(saverBusy(saverBusyInput(idle, false, 'paused', false))).toBe(true);
		expect(saverBusy(saverBusyInput(idle, false, 'armed', false))).toBe(false);
	});

	it('a shot, a running mode, an upload or a flash keeps it away', () => {
		expect(saverBusy(saverBusyInput({ ...idle, shotInProgress: true }, false, 'idle', false))).toBe(true);
		expect(saverBusy(saverBusyInput({ ...idle, machineStateName: MachineState.Steam }, false, 'idle', false))).toBe(true);
		expect(saverBusy(saverBusyInput({ ...idle, profileUploadProgress: { acks: 1, total: 4 } }, false, 'idle', false))).toBe(true);
		expect(saverBusy(saverBusyInput(idle, false, 'idle', true))).toBe(true);
	});
});
