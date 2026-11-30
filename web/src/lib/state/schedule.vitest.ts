/**
 * The scheduled wake / sleep through the real wasm core: a wake time wakes a
 * sleeping DE1 once with an Idle write and nothing else (the profile stays),
 * and a time already past when the schedule is set never fires. A laptop
 * waking from sleep late doesn't wake the machine for a stale time, and a
 * touch in Crema restarts the wake's after-use sleep.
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
		expect(writes(await core.scheduleTick(MONDAY + 7 * H - 60_000, MONDAY + 7 * H - 60_000, 1_000))).toHaveLength(0);
		const out = await core.scheduleTick(MONDAY + 7 * H + 30_000, MONDAY + 7 * H + 30_000, 2_000);
		expect(writes(out)).toHaveLength(1);
		expect(out.events.map((e) => e.type)).toContain('ScheduleWoke');
		expect(writes(await core.scheduleTick(MONDAY + 7 * H + 60_000, MONDAY + 7 * H + 60_000, 3_000))).toHaveLength(0);
	});

	it('a wake time already past when set never fires', async () => {
		await core.reset();
		await core.idleSleep({ type: 'Link', content: { ready: true } }, 0);
		await core.onNotification('De1State', new Uint8Array([0, 0]), 10);
		await core.setMachineSchedule({ ...schedule, wakes: [{ hour: 7, minute: 0, days: [], enabled: true }] }, MONDAY + 7 * H + 60_000);
		expect(writes(await core.scheduleTick(MONDAY + 7 * H + 90_000, MONDAY + 7 * H + 90_000, 1_000))).toHaveLength(0);
	});

	it('a laptop resuming 90 min late, its performance clock paused, does not wake for 07:00', async () => {
		await core.reset();
		await core.idleSleep({ type: 'Link', content: { ready: true } }, 0);
		await core.onNotification('De1State', new Uint8Array([0, 0]), 10);
		await core.setMachineSchedule(schedule, MONDAY);
		const offset = -8 * H;
		const before = MONDAY + 7 * H - 60_000;
		expect(writes(await core.scheduleTick(before, before - offset, 1_000))).toHaveLength(0);
		// performance.now() barely moved while the lid was shut.
		const resumed = MONDAY + 8 * H + 29 * 60_000;
		expect(writes(await core.scheduleTick(resumed, resumed - offset, 1_500))).toHaveLength(0);
	});

	it('a touch in Crema restarts the after-use sleep', async () => {
		await core.reset();
		await core.idleSleep({ type: 'Link', content: { ready: true } }, 0);
		await core.onNotification('De1State', new Uint8Array([0, 0]), 10);
		await core.setMachineSchedule({ ...schedule, wakes: [{ hour: 7, minute: 0, days: [], enabled: true }] }, MONDAY);
		const at = (min: number) => MONDAY + 7 * H + min * 60_000;
		const tick = (min: number) => core.scheduleTick(at(min), at(min), 10_000 + min * 60_000);
		expect((await tick(0)).events.map((e) => e.type)).toContain('ScheduleWoke');
		await core.onNotification('De1State', new Uint8Array([2, 0]), 12_000);
		await core.idleSleep({ type: 'Activity', content: { kind: IdleActivity.Touch } }, 0);
		await tick(20);
		expect(writes(await tick(31))).toHaveLength(0);
		expect(writes(await tick(51))).toHaveLength(1);
	});
});
