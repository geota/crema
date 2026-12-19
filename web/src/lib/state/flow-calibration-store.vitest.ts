import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import type { SawModelLoad } from '#lib/core/crema-core.js';
import { flowMultiplierLine } from '#lib/history/index.js';
import { coerceStoredShot } from '#lib/history/store.svelte.js';
import {
	FLOW_CALIBRATION_KEY,
	FLOW_CALIBRATION_QUARANTINE_AT_KEY,
	FLOW_CALIBRATION_QUARANTINE_KEY,
	reseedFlowCalibrationAfterReset,
	resetFlowCalibrationStoreForTest,
	restoreFlowCalibration,
	saveFlowCalibration,
	seedFlowCalibration
} from './flow-calibration-store';
import { resetStorageStateForTest } from '#lib/utils/storage.js';

const EMPTY = '{"machines":{}}';
const ROWS = '{"machines":{"1790":{"rows":[{"shotId":"a"}],"nextSeq":1,"checks":{}}}}';

/** A stand-in for the wasm core that holds a ledger, as the real one does. */
function ledgerCore() {
	const core = {
		ledger: EMPTY,
		flowCalibrationJson: async () => core.ledger,
		loadFlowCalibrationJson: async (json: string | null): Promise<SawModelLoad> => {
			core.ledger = json ?? EMPTY;
			return json == null ? { type: 'Absent' } : { type: 'Loaded' };
		}
	};
	return core;
}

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
	beforeEach(() => {
		localStorage.clear();
		resetStorageStateForTest();
		resetFlowCalibrationStoreForTest();
	});
	afterEach(() => vi.restoreAllMocks());

	it('seeds the stored ledger at startup and saves the core\'s after a shot', async () => {
		localStorage.setItem(FLOW_CALIBRATION_KEY, ROWS);
		const core = ledgerCore();
		expect((await seedFlowCalibration(core)).type).toBe('Loaded');
		expect(core.ledger).toBe(ROWS);
		core.ledger = ROWS.replace('"a"}', '"a"},{"shotId":"b"}');
		await saveFlowCalibration(core);
		expect(localStorage.getItem(FLOW_CALIBRATION_KEY)).toBe(core.ledger);
	});

	it('saves nothing before the core holds the stored ledger', async () => {
		localStorage.setItem(FLOW_CALIBRATION_KEY, ROWS);
		await saveFlowCalibration(ledgerCore());
		expect(localStorage.getItem(FLOW_CALIBRATION_KEY)).toBe(ROWS);
	});

	it('a replay leaves the stored ledger unchanged', async () => {
		localStorage.setItem(FLOW_CALIBRATION_KEY, ROWS);
		const core = ledgerCore();
		await seedFlowCalibration(core);
		// What a replay's shadow core would hold.
		core.ledger = EMPTY;
		await saveFlowCalibration(core, { replaying: true });
		expect(localStorage.getItem(FLOW_CALIBRATION_KEY)).toBe(ROWS);
	});

	it('after a panic reset, the next shot keeps the stored rows', async () => {
		localStorage.setItem(FLOW_CALIBRATION_KEY, ROWS);
		const core = ledgerCore();
		await seedFlowCalibration(core);
		// The bridge's fresh core: an empty ledger.
		core.ledger = EMPTY;
		const reseed = reseedFlowCalibrationAfterReset(core);
		await saveFlowCalibration(core);
		expect(localStorage.getItem(FLOW_CALIBRATION_KEY)).toBe(ROWS);
		await reseed;
		expect(core.ledger).toBe(ROWS);
		await saveFlowCalibration(core);
		expect(localStorage.getItem(FLOW_CALIBRATION_KEY)).toBe(ROWS);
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

	it('refuses saves when a corrupt blob could not be copied aside', async () => {
		const bad = '{"unreadable":';
		localStorage.setItem(FLOW_CALIBRATION_KEY, bad);
		vi.spyOn(console, 'warn').mockImplementation(() => undefined);
		const core = fakeCore(() => ({ type: 'Corrupt', content: { raw: bad, error: 'EOF' } }));
		const fail = vi.spyOn(localStorage, 'setItem').mockImplementation(() => {
			throw new DOMException('full', 'QuotaExceededError');
		});
		expect((await seedFlowCalibration(core)).type).toBe('Corrupt');
		fail.mockRestore();
		// Even once storage is writable again, the only copy must survive.
		await saveFlowCalibration(core);
		await saveFlowCalibration(core);
		expect(localStorage.getItem(FLOW_CALIBRATION_KEY)).toBe(bad);
		expect(await restoreFlowCalibration({ machines: {} })).toBe('failed');
		expect(localStorage.getItem(FLOW_CALIBRATION_KEY)).toBe(bad);
	});

	it('saves again once a later seed keeps the corrupt blob aside (#1015)', async () => {
		const bad = '{"unreadable":';
		localStorage.setItem(FLOW_CALIBRATION_KEY, bad);
		vi.spyOn(console, 'warn').mockImplementation(() => undefined);
		const core = fakeCore(() => ({ type: 'Corrupt', content: { raw: bad, error: 'EOF' } }));
		const fail = vi.spyOn(localStorage, 'setItem').mockImplementation(() => {
			throw new DOMException('full', 'QuotaExceededError');
		});
		await seedFlowCalibration(core);
		fail.mockRestore();
		// The core was reset after a panic, and there is room now.
		await reseedFlowCalibrationAfterReset(core);
		expect(localStorage.getItem(FLOW_CALIBRATION_QUARANTINE_KEY)).toBe(bad);
		await saveFlowCalibration(core);
		expect(localStorage.getItem(FLOW_CALIBRATION_KEY)).toBe(EMPTY);
		expect(await restoreFlowCalibration({ machines: {} })).toBe('applied');
	});

	it('corrupt: a ledger another tab saved while the core judged stays, and is taken (#1015)', async () => {
		vi.spyOn(console, 'warn').mockImplementation(() => undefined);
		const bad = '{"machines":{';
		localStorage.setItem(FLOW_CALIBRATION_KEY, bad);
		const core = ledgerCore();
		const load = core.loadFlowCalibrationJson;
		core.loadFlowCalibrationJson = async (json) => {
			if (json !== bad) return load(json);
			localStorage.setItem(FLOW_CALIBRATION_KEY, ROWS);
			return { type: 'Corrupt', content: { raw: bad, error: 'EOF' } };
		};
		await seedFlowCalibration(core);
		expect(localStorage.getItem(FLOW_CALIBRATION_KEY)).toBe(ROWS);
		expect(localStorage.getItem(FLOW_CALIBRATION_QUARANTINE_KEY)).toBe(bad);
		// Until its event arrives this tab's core is empty: nothing is saved.
		await saveFlowCalibration(core);
		expect(localStorage.getItem(FLOW_CALIBRATION_KEY)).toBe(ROWS);
		window.dispatchEvent(new StorageEvent('storage', { key: FLOW_CALIBRATION_KEY, newValue: ROWS }));
		await vi.waitFor(() => expect(core.ledger).toBe(ROWS));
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
		await saveFlowCalibration(core);
		expect(localStorage.getItem(FLOW_CALIBRATION_KEY)).toBe(EMPTY);
		expect(localStorage.getItem(FLOW_CALIBRATION_QUARANTINE_KEY)).toBe('{"machines":{');
	});
});

/** A {@link ledgerCore} that counts panic resets and merges as the core does (#697). */
function mergingCore() {
	const core = {
		...ledgerCore(),
		resets: 0,
		merged: [] as string[],
		panicRecoveries: () => core.resets,
		mergeFlowCalibrationJson: async (json: string) => {
			core.merged.push(json);
			core.ledger = ROWS.replace('[{"shotId":"a"}]', '[{"shotId":"b"},{"shotId":"a"}]');
			return true;
		}
	};
	core.flowCalibrationJson = async () => core.ledger;
	core.loadFlowCalibrationJson = async (json: string | null): Promise<SawModelLoad> => {
		core.ledger = json ?? EMPTY;
		return json == null ? { type: 'Absent' } : { type: 'Loaded' };
	};
	return core;
}

describe('flow-calibration ledger follow-ups (#697)', () => {
	beforeEach(() => {
		localStorage.clear();
		resetStorageStateForTest();
		resetFlowCalibrationStoreForTest();
	});
	afterEach(() => vi.restoreAllMocks());

	it('a save after a reset the recovery watch hasn\'t seen yet keeps the stored rows', async () => {
		localStorage.setItem(FLOW_CALIBRATION_KEY, ROWS);
		const core = mergingCore();
		await seedFlowCalibration(core);
		core.resets = 1;
		core.ledger = EMPTY;
		await saveFlowCalibration(core);
		expect(localStorage.getItem(FLOW_CALIBRATION_KEY)).toBe(ROWS);
	});

	it('takes what another tab saved', async () => {
		localStorage.setItem(FLOW_CALIBRATION_KEY, ROWS);
		const core = mergingCore();
		await seedFlowCalibration(core);
		const theirs = ROWS.replace('"a"}', '"a"},{"shotId":"c"}');
		localStorage.setItem(FLOW_CALIBRATION_KEY, theirs);
		window.dispatchEvent(new StorageEvent('storage', { key: FLOW_CALIBRATION_KEY, newValue: theirs }));
		await vi.waitFor(() => expect(core.ledger).toBe(theirs));
		await saveFlowCalibration(core);
		expect(localStorage.getItem(FLOW_CALIBRATION_KEY)).toBe(theirs);
	});

	it('pauses saves while another tab’s ledger is being adopted, then resumes', async () => {
		localStorage.setItem(FLOW_CALIBRATION_KEY, ROWS);
		const core = mergingCore();
		await seedFlowCalibration(core);
		let release!: () => void;
		const held = new Promise<void>((resolve) => { release = resolve; });
		const load = core.loadFlowCalibrationJson;
		core.loadFlowCalibrationJson = async (blob) => {
			await held;
			return load(blob);
		};
		const theirs = ROWS.replace('"a"}', '"a"},{"shotId":"c"}');
		localStorage.setItem(FLOW_CALIBRATION_KEY, theirs);
		window.dispatchEvent(new StorageEvent('storage', { key: FLOW_CALIBRATION_KEY, newValue: theirs }));
		try {
			// The core is still stale while the follower awaits its load.
			expect(core.ledger).toBe(ROWS);
			await saveFlowCalibration(core);
			expect(localStorage.getItem(FLOW_CALIBRATION_KEY)).toBe(theirs);
		} finally {
			release();
		}
		await vi.waitFor(() => expect(core.ledger).toBe(theirs));
		core.ledger = theirs.replace('"c"}', '"c"},{"shotId":"d"}');
		await saveFlowCalibration(core);
		expect(localStorage.getItem(FLOW_CALIBRATION_KEY)).toBe(core.ledger);
	});

	it('stops in-flight and future saves after another tab’s ledger is corrupt to the core', async () => {
		localStorage.setItem(FLOW_CALIBRATION_KEY, ROWS);
		const core = mergingCore();
		await seedFlowCalibration(core);
		const warn = vi.spyOn(console, 'warn').mockImplementation(() => undefined);
		// Valid outer JSON, but unreadable by the core: the failed load leaves
		// an empty core. The stored bytes must survive all save attempts.
		const bad = '{"machines":{"1790":{"rows":"unreadable"}}}';
		let finishRead!: (blob: string) => void;
		const read = new Promise<string>((resolve) => { finishRead = resolve; });
		const readLedger = vi.spyOn(core, 'flowCalibrationJson').mockReturnValueOnce(read);
		const saving = saveFlowCalibration(core);
		try {
			// The save already passed its first gate at the same reset count.
			expect(readLedger).toHaveBeenCalledOnce();
			core.loadFlowCalibrationJson = async () => {
				core.ledger = EMPTY;
				return { type: 'Corrupt', content: { raw: bad, error: 'invalid rows' } };
			};
			localStorage.setItem(FLOW_CALIBRATION_KEY, bad);
			window.dispatchEvent(new StorageEvent('storage', { key: FLOW_CALIBRATION_KEY, newValue: bad }));
			await vi.waitFor(() => expect(warn).toHaveBeenCalledOnce());
		} finally {
			finishRead(ROWS);
			await saving;
		}
		expect(localStorage.getItem(FLOW_CALIBRATION_KEY)).toBe(bad);
		expect(core.ledger).toBe(EMPTY);
		await saveFlowCalibration(core);
		await saveFlowCalibration(core);
		expect(localStorage.getItem(FLOW_CALIBRATION_KEY)).toBe(bad);
	});

	it('a replacement restore pauses an already-seeded core’s saves until the new rows load', async () => {
		localStorage.setItem(FLOW_CALIBRATION_KEY, ROWS);
		const core = mergingCore();
		await seedFlowCalibration(core);
		let release!: () => void;
		const held = new Promise<void>((resolve) => { release = resolve; });
		const load = core.loadFlowCalibrationJson;
		core.loadFlowCalibrationJson = async (blob) => {
			await held;
			return load(blob);
		};
		const replacement = ROWS.replace('"a"', '"restored"');
		const restoring = restoreFlowCalibration(JSON.parse(replacement));
		try {
			// Unlike startup, the previous seed was valid at this reset count.
			expect(localStorage.getItem(FLOW_CALIBRATION_KEY)).toBe(replacement);
			expect(core.ledger).toBe(ROWS);
			await saveFlowCalibration(core);
			expect(localStorage.getItem(FLOW_CALIBRATION_KEY)).toBe(replacement);
		} finally {
			release();
			await restoring;
		}
		expect(await restoring).toBe('applied');
		expect(core.ledger).toBe(replacement);
		core.ledger = replacement.replace('"restored"}', '"restored"},{"shotId":"learned"}');
		await saveFlowCalibration(core);
		expect(localStorage.getItem(FLOW_CALIBRATION_KEY)).toBe(core.ledger);
	});

	it('seeding after an early panic records that reset count and allows learning to save', async () => {
		localStorage.setItem(FLOW_CALIBRATION_KEY, ROWS);
		const core = mergingCore();
		core.resets = 2;
		await seedFlowCalibration(core);
		core.ledger = ROWS.replace('"a"}', '"a"},{"shotId":"b"}');
		await saveFlowCalibration(core);
		const learned = core.ledger;
		expect(localStorage.getItem(FLOW_CALIBRATION_KEY)).toBe(learned);
		core.resets += 1;
		core.ledger = EMPTY;
		await saveFlowCalibration(core);
		expect(localStorage.getItem(FLOW_CALIBRATION_KEY)).toBe(learned);
	});

	it('a merge restore merges into the core\'s ledger and stores the result', async () => {
		localStorage.setItem(FLOW_CALIBRATION_KEY, ROWS);
		const core = mergingCore();
		await seedFlowCalibration(core);
		const backup = { machines: { '1790': { rows: [{ shotId: 'b' }], nextSeq: 1, checks: {} } } };
		expect(await restoreFlowCalibration(backup, true)).toBe('applied');
		expect(core.merged).toEqual([JSON.stringify(backup)]);
		expect(localStorage.getItem(FLOW_CALIBRATION_KEY)).toBe(core.ledger);
		expect(core.ledger).toContain('"b"');
	});

	it('a reset during the merge\'s awaits never stores the fresh core\'s empty ledger (#967 review)', async () => {
		vi.spyOn(console, 'warn').mockImplementation(() => undefined);
		localStorage.setItem(FLOW_CALIBRATION_KEY, ROWS);
		const core = mergingCore();
		await seedFlowCalibration(core);
		// The bridge traps on another call while the merge awaits: a fresh,
		// empty core answers the read.
		core.flowCalibrationJson = async () => {
			core.resets += 1;
			core.ledger = EMPTY;
			return core.ledger;
		};
		expect(await restoreFlowCalibration({ machines: {} }, true)).toBe('kept');
		expect(localStorage.getItem(FLOW_CALIBRATION_KEY)).toBe(ROWS);
	});

	it('a reset during a save\'s await keeps the stored rows', async () => {
		localStorage.setItem(FLOW_CALIBRATION_KEY, ROWS);
		const core = mergingCore();
		await seedFlowCalibration(core);
		core.flowCalibrationJson = async () => {
			core.resets += 1;
			return EMPTY;
		};
		await saveFlowCalibration(core);
		expect(localStorage.getItem(FLOW_CALIBRATION_KEY)).toBe(ROWS);
	});

	it('a refused merge keeps the bytes and never reads or saves the declined core', async () => {
		vi.spyOn(console, 'warn').mockImplementation(() => undefined);
		localStorage.setItem(FLOW_CALIBRATION_KEY, ROWS);
		const core = mergingCore();
		await seedFlowCalibration(core);
		core.mergeFlowCalibrationJson = async () => false;
		const read = vi.spyOn(core, 'flowCalibrationJson');
		expect(await restoreFlowCalibration({ machines: {} }, true)).toBe('kept');
		expect(read).not.toHaveBeenCalled();
		expect(localStorage.getItem(FLOW_CALIBRATION_KEY)).toBe(ROWS);
	});

	it('an exceptional core failure reports failed and leaves the stored ledger alone', async () => {
		localStorage.setItem(FLOW_CALIBRATION_KEY, ROWS);
		const core = mergingCore();
		await seedFlowCalibration(core);
		core.mergeFlowCalibrationJson = async () => { throw new Error('core unavailable'); };
		expect(await restoreFlowCalibration({ machines: {} }, true)).toBe('failed');
		expect(localStorage.getItem(FLOW_CALIBRATION_KEY)).toBe(ROWS);
	});

	it('a merged blob that cannot land is failed, not kept or applied', async () => {
		localStorage.setItem(FLOW_CALIBRATION_KEY, ROWS);
		const core = mergingCore();
		await seedFlowCalibration(core);
		vi.spyOn(localStorage, 'setItem').mockImplementation(() => { throw new DOMException('full', 'QuotaExceededError'); });
		expect(await restoreFlowCalibration({ machines: {} }, true)).toBe('failed');
		expect(localStorage.getItem(FLOW_CALIBRATION_KEY)).toBe(ROWS);
	});

	it('a merge with no core holding the stored ledger keeps the device\'s', async () => {
		vi.spyOn(console, 'warn').mockImplementation(() => undefined);
		localStorage.setItem(FLOW_CALIBRATION_KEY, ROWS);
		expect(await restoreFlowCalibration({ machines: {} }, true)).toBe('kept');
		expect(localStorage.getItem(FLOW_CALIBRATION_KEY)).toBe(ROWS);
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
