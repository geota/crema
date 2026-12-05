/**
 * DECISIONS X13: a cup scale that reports slower than about 2 Hz is refused
 * for stop-on-weight. The real core says so, and the weight row shows the
 * core's note as given ("This scale reports too slowly for stop-on-weight").
 */
import { beforeAll, describe, expect, it } from 'vitest';
import { initTestWasm } from '#lib/testing/test-init.js';
import { blankProfile } from '#lib/profiles/model.js';

/** A Bookoo weight frame for `g` grams. */
function bookoo(g: number): Uint8Array {
	const c = Math.round(Math.abs(g) * 100);
	const p = new Uint8Array(20);
	p.set([3, 0x0b, 0, 0, 0, 0, g < 0 ? 0x2d : 0x2b, (c >> 16) & 0xff, (c >> 8) & 0xff, c & 0xff]);
	p[19] = p.slice(0, 19).reduce((a, b) => a ^ b, 0);
	return p;
}

describe('a slow cup scale', () => {
	beforeAll(async () => {
		await initTestWasm();
	});

	it('is refused for stop-on-weight, with the core note', async () => {
		const { loadCore } = await import('#lib/core/index.js');
		const core = await loadCore();
		await core.setDesiredProfile({ ...blankProfile(), id: 'p36', yieldOut: 36 }, 0);
		expect(await core.connectScale('BOOKOO_SC', [])).toBeTruthy();
		// A reading a second, for long enough that its pace is known.
		for (let k = 0; k < 8; k++) await core.onNotification('ScaleWeight', bookoo(0), k * 1_000);
		const p = await core.stopTargetsProjection();
		expect(p.weightBlocked).toBe('scale-too-slow');
		expect(p.weightBlockedNote).toBe('This scale reports too slowly for stop-on-weight');
		// A live 10 Hz scale keeps its authority.
		await core.disconnectScale();
		await core.connectScale('BOOKOO_SC', []);
		for (let k = 0; k < 12; k++) await core.onNotification('ScaleWeight', bookoo(0), 9_000 + k * 100);
		expect((await core.stopTargetsProjection()).weightBlocked).toBeNull();
	});
});
