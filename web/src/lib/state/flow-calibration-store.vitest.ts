import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import type { SawModelLoad } from '#lib/core/crema-core.js';
import { flowMultiplierLine } from '#lib/history/index.js';
import { coerceStoredShot } from '#lib/history/store.svelte.js';
import {
	FLOW_CALIBRATION_KEY,
	FLOW_CALIBRATION_QUARANTINE_AT_KEY,
	FLOW_CALIBRATION_QUARANTINE_KEY,
	saveFlowCalibration,
	seedFlowCalibration
} from './flow-calibration-store';

/** A stand-in for the wasm core holding one ledger blob. */
function fakeCore(verdict: (json: string | null) => SawModelLoad, blob = '{"machines":{}}') {
	const seen: (string | null)[] = [];
	return {
		seen,
		flowCalibrationJson: async () => blob,
		loadFlowCalibrationJson: async (json: string | null) => {
			seen.push(json);
			return verdict(json);
		}
	};
}

const AT = new Date('2026-12-02T12:00:00.000Z');

describe('flow-calibration ledger persistence', () => {
	beforeEach(() => localStorage.clear());
	afterEach(() => vi.restoreAllMocks());

	it('saves the core blob and seeds it back at startup', async () => {
		const blob = '{"machines":{"1790":{"rows":[],"nextSeq":0,"checks":{}}}}';
		await saveFlowCalibration(fakeCore(() => ({ type: 'Loaded' }), blob));
		expect(localStorage.getItem(FLOW_CALIBRATION_KEY)).toBe(blob);
		const core = fakeCore(() => ({ type: 'Loaded' }));
		expect((await seedFlowCalibration(core)).type).toBe('Loaded');
		expect(core.seen).toEqual([blob]);
	});

	it('absent: hands the core null', async () => {
		const core = fakeCore(() => ({ type: 'Absent' }));
		await seedFlowCalibration(core);
		expect(core.seen).toEqual([null]);
	});

	it('a restored backup seeds the core with its blob', async () => {
		const core = fakeCore(() => ({ type: 'Loaded' }));
		await seedFlowCalibration(core, '{"machines":{}}');
		expect(core.seen).toEqual(['{"machines":{}}']);
	});

	it('corrupt: quarantines the raw text and clears the store', async () => {
		vi.spyOn(console, 'warn').mockImplementation(() => undefined);
		localStorage.setItem(FLOW_CALIBRATION_KEY, '{"machines":{');
		const core = fakeCore((raw) => ({
			type: 'Corrupt',
			content: { raw: raw ?? '', error: 'EOF' }
		}));
		await seedFlowCalibration(core, undefined, () => AT);
		expect(localStorage.getItem(FLOW_CALIBRATION_QUARANTINE_KEY)).toBe('{"machines":{');
		expect(localStorage.getItem(FLOW_CALIBRATION_QUARANTINE_AT_KEY)).toBe(AT.toISOString());
		expect(localStorage.getItem(FLOW_CALIBRATION_KEY)).toBeNull();
	});
});

describe('the shot-detail flow line', () => {
	it('shows two decimals, a dash for unknown, and nothing on older shots', () => {
		expect(flowMultiplierLine({ flowMultiplier: 1.0625 })).toBe('Flow ×1.06');
		expect(flowMultiplierLine({ flowMultiplier: null })).toBe('Flow —');
		expect(flowMultiplierLine({})).toBeNull();
	});

	it('a stored row keeps its multiplier through the history normaliser', () => {
		const base = { id: 'shot:1', completedAt: 1, metadata: {}, record: { duration: 1000, samples: [] } };
		expect(coerceStoredShot({ ...base, flowMultiplier: 1.06 })?.flowMultiplier).toBe(1.06);
		expect(coerceStoredShot(base)?.flowMultiplier).toBeUndefined();
	});
});
