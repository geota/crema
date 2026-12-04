/**
 * #628: the Visualizer gates are the core's. While the core isn't loaded (its
 * wasm exports throw), each answers at once, synchronously, and closed:
 * nothing pushes, nothing pulls, uploads are held, nothing is offered for a
 * remote delete. No await, no retry.
 */
import { describe, expect, it, vi } from 'vitest';

const unloaded = () => {
	throw new Error('wasm not initialised');
};
vi.mock('#lib/wasm/de1_wasm.js', () => ({
	canDeleteRemoteJson: unloaded,
	canPushShotsJson: unloaded,
	directionPulls: unloaded,
	directionPushes: unloaded,
	uploadsHeld: unloaded
}));

const { DEFAULT_SYNC_CONFIG, canDeleteRemote, canPushShots, directionPulls, directionPushes, uploadsHeld } =
	await import('./sync-config');

describe('the Visualizer gates with the core not loaded', () => {
	it('answer closed, synchronously', () => {
		const started = performance.now();
		const answers = [
			directionPushes('two-way'),
			directionPulls('two-way'),
			uploadsHeld({ ...DEFAULT_SYNC_CONFIG, accountUnconfirmed: false, accountChangeAsk: false }),
			canPushShots(true, DEFAULT_SYNC_CONFIG),
			canDeleteRemote(true, { hasRemoteId: true, uploadPending: false }, DEFAULT_SYNC_CONFIG)
		];
		// Plain values, not promises: nothing waits for the core.
		expect(answers).toEqual([false, false, true, false, false]);
		expect(performance.now() - started).toBeLessThan(50);
	});
});
