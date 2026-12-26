/**
 * The saver card's inputs and rows (SS3, #841): the shell's projection onto
 * the core's `SaverSnapshot`, the last-shot line, and which optional rows fit.
 */
import { describe, expect, it } from 'vitest';
import { MachineState, SaverFreshness, SaverTone, SubState, TtrStatus } from '#lib/core/crema-core.js';
import { INITIAL_SNAPSHOT, type UiSnapshot } from '#lib/state/ui-state.svelte.js';
import { lastShotText, saverRows, saverSnapshotOf } from './overlay.js';
import { saverStatusLines } from './rules.js';

const ready: UiSnapshot = {
	...INITIAL_SNAPSHOT,
	de1State: 'ready',
	machineStateName: MachineState.Sleep,
	machineSubstate: SubState.Ready,
	waterLevel: 40,
	waterRefillThreshold: 5
};

describe('the machine overlay', () => {
	it("reads the core's lines from the live readouts", () => {
		const lines = saverStatusLines(saverSnapshotOf(ready, true, null, 'en-US'), null);
		expect(lines[0]).toEqual({ text: 'Asleep · tap to wake', tone: SaverTone.Normal });
		const plain = saverStatusLines(saverSnapshotOf(ready, false, null, 'en-US'), null);
		expect(plain[0].text).toBe('Asleep');
	});

	it('says when it will be ready from when the seconds came, not from now', () => {
		const came = new Date(2026, 5, 1, 7, 39, 30).getTime();
		const timeToReady = { status: TtrStatus.Estimating, secs: 150, priorRows: 0 };
		const heating = { ...ready, machineStateName: MachineState.Idle, machineSubstate: SubState.Heating, timeToReady, timeToReadyFromWallMs: came };
		const lines = saverStatusLines(saverSnapshotOf(heating, true, null, 'en-US'), timeToReady);
		expect(lines[0].text).toBe('Heating · ready about 7:42 AM');
	});

	it('claims nothing about the machine without a link, and withholds old readouts while connecting', () => {
		const gone = saverSnapshotOf({ ...ready, de1State: 'disconnected' }, true, null);
		expect(gone.connected).toBe(false);
		expect(saverStatusLines(gone, null)[0].text).toBe('Disconnected');
		const connecting = saverSnapshotOf({ ...ready, de1State: 'connecting' }, true, null);
		expect(connecting.connected).toBe(true);
		expect(connecting.state).toBeUndefined();
		expect(connecting.tankDepthMm).toBeUndefined();
	});
});

describe('the last shot', () => {
	it('reads "Last shot 8:04 · 36 g · 29 s", leaving out a missing weight', () => {
		const at = new Date(2026, 5, 1, 8, 4).getTime();
		const shot = { duration: 29_400, yieldOut: 36, peakPressure: 9, peakTemp: 93, completedAt: 5_000 };
		expect(lastShotText(shot, 'g', at + 60_000, 65_000, 'en-US')).toBe('Last shot 8:04 AM · 36.0 g · 29 s');
		expect(lastShotText({ ...shot, yieldOut: null }, 'g', at, 5_000, 'en-US')).toBe('Last shot 8:04 AM · 29 s');
		expect(lastShotText(null, 'g', at, 0)).toBeNull();
	});
});

describe('the rows', () => {
	const machine = [{ text: 'Ready', tone: SaverTone.Normal }];
	const bean = { text: 'Placeholder Bag · day 12 · in its best window', freshness: SaverFreshness.Best, shotsLeft: '≈ 9 shots left' };

	it('the machine first, then the optional rows that fit', () => {
		expect(saverRows(machine, bean, 'Last shot 8:04', 0).map((r) => r.text)).toEqual([
			'Ready', 'Placeholder Bag · day 12 · in its best window · ≈ 9 shots left', 'Last shot 8:04'
		]);
	});

	it('with less room, the optional rows rotate', () => {
		const two = [...machine, { text: 'Water low · refill', tone: SaverTone.Warning }];
		expect(saverRows(two, bean, 'Last shot 8:04', 0).map((r) => r.text)[2]).toContain('Placeholder Bag');
		expect(saverRows(two, bean, 'Last shot 8:04', 1).map((r) => r.text)[2]).toBe('Last shot 8:04');
		expect(saverRows(two, bean, 'Last shot 8:04', 2).map((r) => r.text)[2]).toContain('Placeholder Bag');
	});
});
