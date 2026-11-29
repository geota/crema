/**
 * The shower-screen and burr counters: the web store edits them through the
 * core (`de1_domain::maintenance_apply`), so a shot counts the same way on
 * both shells. Drives the real store and the real wasm core.
 */
import { beforeAll, beforeEach, describe, expect, it } from 'vitest';
import { initTestWasm } from '#lib/testing/test-init.js';

beforeAll(async () => {
	await initTestWasm();
});

beforeEach(() => {
	localStorage.clear();
});

async function freshStore() {
	const { MaintenanceStore } = await import('./store.svelte');
	return new MaintenanceStore();
}

describe('shower screen and burrs', () => {
	it('counts each ground shot for the screen and its dose for its grinder', async () => {
		const m = await freshStore();
		m.recordShot('grinder:niche', 18);
		m.recordShot('grinder:niche', 20);
		m.recordShot(null, 18);
		const r = m.readout;
		expect(r.screenSinceShots).toBe(3);
		expect(r.screenOk).toBe(true);
		expect(r.burrs).toHaveLength(1);
		expect(r.burrs[0].grinderId).toBe('grinder:niche');
		expect(r.burrs[0].sinceKg).toBeCloseTo(0.038, 6);
		expect(r.burrs[0].intervalKg).toBe(450);
	});

	it('marks reset the counters and intervals persist', async () => {
		const m = await freshStore();
		m.recordShot('g', 18);
		m.setScreenInterval(5, 30);
		for (let i = 0; i < 4; i++) m.recordShot('g', 18);
		expect(m.readout.screenOk).toBe(false);
		m.markScreenCleaned();
		expect(m.readout.screenSinceShots).toBe(0);
		expect(m.readout.screenOk).toBe(true);
		m.setBurrInterval('g', 0.05);
		expect(m.readout.burrs[0].intervalKg).toBe(10);
		m.markBurrsReplaced('g');
		expect(m.readout.burrs[0].sinceKg).toBe(0);
		// A reload reads the same counters back.
		const again = await freshStore();
		expect(again.readout.screenIntervalShots).toBe(5);
		expect(again.current.shotCount).toBe(5);
	});
});
