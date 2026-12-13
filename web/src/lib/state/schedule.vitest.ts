/**
 * The scheduled wake / sleep through the real wasm core: a wake time wakes a
 * sleeping DE1 once with an Idle write and nothing else (the profile stays),
 * and a time already past when the schedule is set never fires. A laptop
 * waking from sleep late doesn't wake the machine for a stale time, and a
 * scheduled wake sleeps by the one "Sleep after" (X36), which a touch in
 * Crema moves on.
 */
import { beforeAll, describe, expect, it } from 'vitest';
import { initTestWasm } from '#lib/testing/test-init.js';
import type { CoreOutput, CremaCore } from '#lib/core/index.js';
import { IdleActivity, type MachineSchedule } from '#lib/core/crema-core.js';

let core: CremaCore;

beforeAll(async () => {
	await initTestWasm();
	core = await (await import('#lib/core/index.js')).loadCore();
});

/** Monday 2026-11-30 00:00, local. */
const MONDAY = 1_795_996_800_000;
const H = 3_600_000;

const schedule: MachineSchedule = {
	enabled: true,
	wakes: [{ hour: 7, minute: 0, days: [1], enabled: true }],
	sleeps: []
};

function writes(out: CoreOutput) {
	return out.commands.filter((c) => c.type === 'WriteCharacteristic');
}

describe('scheduled wake through the core', () => {
	it('wakes a sleeping machine once at its time', async () => {
		await core.reset();
		await core.idleSleep({ type: 'Link', content: { ready: true } }, 0);
		await core.onNotification('De1State', new Uint8Array([0, 0]), 10);
		await core.setMachineSchedule(schedule, MONDAY);
		expect(writes(await core.presenceTick(MONDAY + 7 * H - 60_000, MONDAY + 7 * H - 60_000, 1_000, 1_000))).toHaveLength(0);
		const out = await core.presenceTick(MONDAY + 7 * H + 30_000, MONDAY + 7 * H + 30_000, 2_000, 2_000);
		expect(writes(out)).toHaveLength(1);
		expect(out.events.map((e) => e.type)).toContain('ScheduleWoke');
		expect(writes(await core.presenceTick(MONDAY + 7 * H + 60_000, MONDAY + 7 * H + 60_000, 3_000, 3_000))).toHaveLength(0);
	});

	it('a wake time already past when set never fires', async () => {
		// The core is shared: the last test's 07:00 wake still waits for the
		// machine to show it (the schedule survives a reset). A schedule
		// without it drops it.
		await core.setMachineSchedule({ enabled: false, wakes: [], sleeps: [] }, MONDAY);
		await core.reset();
		await core.idleSleep({ type: 'Link', content: { ready: true } }, 0);
		await core.onNotification('De1State', new Uint8Array([0, 0]), 10);
		await core.setMachineSchedule({ ...schedule, wakes: [{ hour: 7, minute: 0, days: [], enabled: true }] }, MONDAY + 7 * H + 60_000);
		expect(writes(await core.presenceTick(MONDAY + 7 * H + 90_000, MONDAY + 7 * H + 90_000, 1_000, 1_000))).toHaveLength(0);
	});

	it('a laptop resuming 90 min late, its performance clock paused, does not wake for 07:00', async () => {
		await core.reset();
		await core.idleSleep({ type: 'Link', content: { ready: true } }, 0);
		await core.onNotification('De1State', new Uint8Array([0, 0]), 10);
		await core.setMachineSchedule(schedule, MONDAY);
		const offset = -8 * H;
		const before = MONDAY + 7 * H - 60_000;
		expect(writes(await core.presenceTick(before, before - offset, 1_000, 1_000))).toHaveLength(0);
		// performance.now() barely moved while the lid was shut.
		const resumed = MONDAY + 8 * H + 29 * 60_000;
		expect(writes(await core.presenceTick(resumed, resumed - offset, 1_500, 1_500))).toHaveLength(0);
	});

	it('a scheduled wake sleeps by Sleep after, and a touch moves that sleep on (X36)', async () => {
		await core.reset();
		await core.idleSleep({ type: 'Configure', content: { minutes: 15 } }, 0);
		await core.idleSleep({ type: 'Link', content: { ready: true } }, 0);
		await core.onNotification('De1State', new Uint8Array([0, 0]), 10);
		// Tuesday: the shared core fired Monday's 07:00 in the first test, and
		// an occurrence that fired never fires again, a new link included
		// (the occurrence latch, B1-4).
		const day = MONDAY + 24 * H;
		await core.setMachineSchedule({ ...schedule, wakes: [{ hour: 7, minute: 0, days: [], enabled: true }] }, day);
		// Minutes from 07:00; the idle clock runs from midnight.
		const at = (min: number) => day + 7 * H + min * 60_000;
		const clock = (min: number) => 7 * H + min * 60_000;
		/** The one tick at `min` (schedule, then idle sleep); its state writes. */
		const tick = async (min: number) =>
			writes(await core.presenceTick(at(min), at(min), clock(min), clock(min)));
		// The timer ticks all night before the wake.
		for (let min = -60; min < 0; min++) expect(await tick(min)).toHaveLength(0);
		const woke = await core.presenceTick(at(0), at(0), clock(0), clock(0));
		expect(woke.events.map((e) => e.type)).toContain('ScheduleWoke');
		await core.onNotification('De1State', new Uint8Array([2, 0]), clock(0) + 2_000);
		const sleepsBetween = async (from: number, to: number) => {
			const slept: number[] = [];
			for (let min = from; min < to; min++) if ((await tick(min)).length > 0) slept.push(min);
			return slept;
		};
		expect(await sleepsBetween(1, 10)).toEqual([]);
		await core.idleSleep({ type: 'Activity', content: { kind: IdleActivity.Touch } }, clock(10));
		// Without the touch it would sleep at +15; with it, 15 min after the
		// touch. (The machine here never reports Sleep, so the timer resends.)
		const slept = await sleepsBetween(10, 40);
		expect(slept[0]).toBeGreaterThanOrEqual(25);
		expect(slept[0]).toBeLessThanOrEqual(26);
	});
});
