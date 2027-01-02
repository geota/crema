/**
 * A DE1 that Crema can start hasn't passed its test of the hot water after a
 * shot (#864), so the web never shows its row or lets it follow there, whatever
 * the setting says. One started at its group head has it. The Android twin is
 * `WaterAfterShotMachinesTest`; its nightly may try the rest.
 */
import { expect, test } from 'vitest';
import * as wasm from '#lib/wasm/de1_wasm.js';
import { ghcInfoReply, mmrReply } from '#lib/testing/mmr-replies.js';
import { initTestWasm } from '#lib/testing/test-init.js';
import { loadCore } from './index.js';

const RECIPE = { v: 1, id: 'recipe:t', name: 'Test', createdAt: 1, updatedAt: 1, steps: [
	{ id: 's_shot0001', kind: 'shot', profile: { type: 'profile', id: 'profile:latte', name: 'Latte' }, doseG: 18, yieldTarget: { mode: 'grams', value: 36 } },
	{ id: 's_water001', kind: 'water', amount: { mode: 'grams', value: 109 }, tempC: 85 }
] };

test('only a DE1 started at its group head gets the row and the water, with the setting on', async () => {
	await initTestWasm();
	const core = await loadCore();
	await core.setWaterFollow(true);
	await core.onNotification('De1MmrRead', mmrReply(0x80000c, 1), 0);
	await core.onNotification('De1MmrRead', mmrReply(0x800010, 1359), 0);
	// One that the app starts, and one that starts at its group head.
	for (const [groupHead, offered] of [[0, false], [3, true]] as const) {
		await core.onNotification('De1MmrRead', ghcInfoReply(groupHead), 0);
		expect(JSON.parse(core.waterFollowSettingJson()).shown, `${groupHead}`).toBe(offered);
		expect(JSON.parse(core.recipeReadyView!(JSON.stringify({ doc: RECIPE }))).waterFollow !== undefined, `${groupHead}`).toBe(offered);
	}
	// The core's one way past that is for a trial build: the web has none.
	expect(Object.getOwnPropertyNames(wasm.CremaBridge.prototype).filter((name) => /untested/i.test(name))).toEqual([]);
});
