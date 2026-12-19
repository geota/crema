import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import type { SawModelLoad } from '#lib/core/crema-core.js';
import { resetStorageStateForTest } from '#lib/utils/storage.js';
import {
	SAW_MODEL_KEY,
	SAW_MODEL_QUARANTINE_AT_KEY,
	SAW_MODEL_QUARANTINE_KEY,
	readSawModelBlob,
	reseedSawModelAfterReset,
	resetSawModelStoreForTest,
	saveSawModel,
	seedSawModel
} from './saw-model-store';

/** A stand-in for the wasm core: records what it was handed, answers `verdict`. */
function fakeCore(verdict: (json: string | null) => SawModelLoad) {
	const seen: (string | null)[] = [];
	return {
		seen,
		sawModelJson: async () => '{"pairHistory":{}}',
		loadSawModelJson: async (json: string | null) => {
			seen.push(json);
			return verdict(json);
		}
	};
}

const AT = new Date('2026-10-02T12:00:00.000Z');

describe('SAW model seed', () => {
	beforeEach(() => {
		localStorage.clear();
		resetStorageStateForTest();
		resetSawModelStoreForTest();
	});
	afterEach(() => vi.restoreAllMocks());

	it('absent: hands the core null and writes nothing', async () => {
		const core = fakeCore(() => ({ type: 'Absent' }));
		const outcome = await seedSawModel(core, () => AT);
		expect(outcome.type).toBe('Absent');
		expect(core.seen).toEqual([null]);
		expect(localStorage.getItem(SAW_MODEL_QUARANTINE_KEY)).toBeNull();
	});

	it('valid: unwraps the stored string and leaves the store alone', async () => {
		localStorage.setItem(SAW_MODEL_KEY, JSON.stringify('{"pairHistory":{}}'));
		const core = fakeCore(() => ({ type: 'Loaded' }));
		await seedSawModel(core, () => AT);
		expect(core.seen).toEqual(['{"pairHistory":{}}']);
		expect(localStorage.getItem(SAW_MODEL_KEY)).not.toBeNull();
		expect(localStorage.getItem(SAW_MODEL_QUARANTINE_KEY)).toBeNull();
	});

	it('refuses saves when a corrupt blob could not be copied aside', async () => {
		const bad = '{"unreadable":';
		localStorage.setItem(SAW_MODEL_KEY, JSON.stringify(bad));
		vi.spyOn(console, 'warn').mockImplementation(() => undefined);
		const core = fakeCore(() => ({ type: 'Corrupt', content: { raw: bad, error: 'EOF' } }));
		const fail = vi.spyOn(localStorage, 'setItem').mockImplementation(() => {
			throw new DOMException('full', 'QuotaExceededError');
		});
		expect((await seedSawModel(core)).type).toBe('Corrupt');
		fail.mockRestore();
		// Even once storage is writable again, the only copy must survive.
		await saveSawModel(core);
		await saveSawModel(core);
		expect(localStorage.getItem(SAW_MODEL_KEY)).toBe(JSON.stringify(bad));
	});

	it('corrupt: a model another tab saved while the core judged stays (#1015)', async () => {
		vi.spyOn(console, 'warn').mockImplementation(() => undefined);
		const bad = '{"pairHistory":';
		const theirs = JSON.stringify('{"pairHistory":{}}');
		localStorage.setItem(SAW_MODEL_KEY, JSON.stringify(bad));
		const core = fakeCore(() => {
			localStorage.setItem(SAW_MODEL_KEY, theirs);
			return { type: 'Corrupt', content: { raw: bad, error: 'EOF' } };
		});
		await seedSawModel(core);
		expect(localStorage.getItem(SAW_MODEL_KEY)).toBe(theirs);
		expect(localStorage.getItem(SAW_MODEL_QUARANTINE_KEY)).toBe(bad);
	});

	it('corrupt: quarantines the raw text with a timestamp, clears the store, warns', async () => {
		const bad = '{"pairHistory":{"p::s":[{"drip":1.35,';
		localStorage.setItem(SAW_MODEL_KEY, JSON.stringify(bad));
		const warn = vi.spyOn(console, 'warn').mockImplementation(() => undefined);
		const core = fakeCore((json) => ({
			type: 'Corrupt',
			content: { raw: json ?? '', error: 'EOF while parsing' }
		}));

		const outcome = await seedSawModel(core, () => AT);

		expect(outcome.type).toBe('Corrupt');
		expect(localStorage.getItem(SAW_MODEL_QUARANTINE_KEY)).toBe(bad);
		expect(localStorage.getItem(SAW_MODEL_QUARANTINE_AT_KEY)).toBe(AT.toISOString());
		expect(localStorage.getItem(SAW_MODEL_KEY)).toBeNull();
		expect(warn).toHaveBeenCalledOnce();
		expect(String(warn.mock.calls[0][0])).toContain('kept at');
		await saveSawModel(core);
		expect(readSawModelBlob()).toBe('{"pairHistory":{}}');
		expect(localStorage.getItem(SAW_MODEL_QUARANTINE_KEY)).toBe(bad);
	});

	it('newest capture wins, as in Decenza', async () => {
		localStorage.setItem(SAW_MODEL_QUARANTINE_KEY, 'older');
		localStorage.setItem(SAW_MODEL_KEY, JSON.stringify('{newer'));
		vi.spyOn(console, 'warn').mockImplementation(() => undefined);
		await seedSawModel(
			fakeCore((json) => ({
				type: 'Corrupt',
				content: { raw: json ?? '', error: 'x' }
			})),
			() => AT
		);
		expect(localStorage.getItem(SAW_MODEL_QUARANTINE_KEY)).toBe('{newer');
	});

	it('a damaged outer wrapper reaches the core as raw text, not as absent', () => {
		localStorage.setItem(SAW_MODEL_KEY, '"{\\"pairHist');
		expect(readSawModelBlob()).toBe('"{\\"pairHist');
	});
});

const STORED = '{"bootstrapLag":0.4,"entries":[1]}';
const EMPTY_MODEL = '{"bootstrapLag":0.0,"entries":[]}';

/** A stand-in for the wasm core that holds a model, as the real one does. */
function modelCore() {
	const core = {
		model: EMPTY_MODEL,
		resets: 0,
		panicRecoveries: () => core.resets,
		sawModelJson: async () => core.model,
		loadSawModelJson: async (json: string | null): Promise<SawModelLoad> => {
			core.model = json ?? EMPTY_MODEL;
			return json == null ? { type: 'Absent' } : { type: 'Loaded' };
		}
	};
	return core;
}

function stored(): string | null {
	const raw = localStorage.getItem(SAW_MODEL_KEY);
	return raw == null ? null : (JSON.parse(raw) as string);
}

/** #697: the model feeds the weight stop; a save never writes a model that isn't this device's. */
describe('SAW model saves', () => {
	beforeEach(() => {
		localStorage.clear();
		resetStorageStateForTest();
		resetSawModelStoreForTest();
	});

	it('saves the core\'s model after a shot, once the core holds the stored one', async () => {
		localStorage.setItem(SAW_MODEL_KEY, JSON.stringify(STORED));
		const core = modelCore();
		await saveSawModel(core);
		expect(stored()).toBe(STORED);
		await seedSawModel(core);
		core.model = STORED.replace('[1]', '[1,2]');
		await saveSawModel(core);
		expect(stored()).toBe(core.model);
	});

	it('a replay leaves the stored model unchanged', async () => {
		localStorage.setItem(SAW_MODEL_KEY, JSON.stringify(STORED));
		const core = modelCore();
		await seedSawModel(core);
		core.model = EMPTY_MODEL;
		await saveSawModel(core, { replaying: true });
		expect(stored()).toBe(STORED);
	});

	it('after a panic reset, nothing is saved until the stored model is back in the core', async () => {
		localStorage.setItem(SAW_MODEL_KEY, JSON.stringify(STORED));
		const core = modelCore();
		await seedSawModel(core);
		// The bridge's fresh core, before the recovery watch has seen it.
		core.resets = 1;
		core.model = EMPTY_MODEL;
		await saveSawModel(core);
		expect(stored()).toBe(STORED);
		await reseedSawModelAfterReset(core);
		expect(core.model).toBe(STORED);
		core.model = STORED.replace('[1]', '[1,3]');
		await saveSawModel(core);
		expect(stored()).toBe(core.model);
	});

	it('a reset during a save\'s await keeps the stored model (#967 review)', async () => {
		localStorage.setItem(SAW_MODEL_KEY, JSON.stringify(STORED));
		const core = modelCore();
		await seedSawModel(core);
		core.sawModelJson = async () => {
			core.resets += 1;
			return EMPTY_MODEL;
		};
		await saveSawModel(core);
		expect(stored()).toBe(STORED);
	});

	it('does not save the empty core while the startup seed is still loading', async () => {
		localStorage.setItem(SAW_MODEL_KEY, JSON.stringify(STORED));
		const core = modelCore();
		let release!: () => void;
		const held = new Promise<void>((resolve) => { release = resolve; });
		const load = core.loadSawModelJson;
		core.loadSawModelJson = async (blob) => {
			await held;
			return load(blob);
		};
		const seed = seedSawModel(core);
		try {
			expect(core.model).toBe(EMPTY_MODEL);
			await saveSawModel(core);
			expect(stored()).toBe(STORED);
		} finally {
			release();
			await seed;
		}
		core.model = STORED.replace('[1]', '[1,2]');
		await saveSawModel(core);
		expect(stored()).toBe(core.model);
	});

	it('pauses saves while another tab’s model is being adopted, then resumes', async () => {
		localStorage.setItem(SAW_MODEL_KEY, JSON.stringify(STORED));
		const core = modelCore();
		await seedSawModel(core);
		let release!: () => void;
		const held = new Promise<void>((resolve) => { release = resolve; });
		const load = core.loadSawModelJson;
		core.loadSawModelJson = async (blob) => {
			await held;
			return load(blob);
		};
		const theirs = STORED.replace('[1]', '[1,4]');
		localStorage.setItem(SAW_MODEL_KEY, JSON.stringify(theirs));
		window.dispatchEvent(new StorageEvent('storage', { key: SAW_MODEL_KEY, newValue: localStorage.getItem(SAW_MODEL_KEY) }));
		try {
			expect(core.model).toBe(STORED);
			await saveSawModel(core);
			expect(stored()).toBe(theirs);
		} finally {
			release();
		}
		await vi.waitFor(() => expect(core.model).toBe(theirs));
		core.model = theirs.replace('[1,4]', '[1,4,5]');
		await saveSawModel(core);
		expect(stored()).toBe(core.model);
	});

	it('stops in-flight and future saves after another tab’s model is corrupt to the core', async () => {
		localStorage.setItem(SAW_MODEL_KEY, JSON.stringify(STORED));
		const core = modelCore();
		await seedSawModel(core);
		const warn = vi.spyOn(console, 'warn').mockImplementation(() => undefined);
		const bad = '{"pairHistory":';
		let finishRead!: (blob: string) => void;
		const read = new Promise<string>((resolve) => { finishRead = resolve; });
		const readModel = vi.spyOn(core, 'sawModelJson').mockReturnValueOnce(read);
		const saving = saveSawModel(core);
		try {
			// The save already passed its first gate at the same reset count.
			expect(readModel).toHaveBeenCalledOnce();
			core.loadSawModelJson = async () => {
				core.model = EMPTY_MODEL;
				return { type: 'Corrupt', content: { raw: bad, error: 'EOF' } };
			};
			localStorage.setItem(SAW_MODEL_KEY, JSON.stringify(bad));
			window.dispatchEvent(new StorageEvent('storage', { key: SAW_MODEL_KEY, newValue: localStorage.getItem(SAW_MODEL_KEY) }));
			await vi.waitFor(() => expect(warn).toHaveBeenCalledOnce());
		} finally {
			finishRead(STORED);
			await saving;
			warn.mockRestore();
		}
		expect(stored()).toBe(bad);
		expect(core.model).toBe(EMPTY_MODEL);
		await saveSawModel(core);
		await saveSawModel(core);
		expect(stored()).toBe(bad);
	});

	it('takes what another tab saved, so this tab never saves an older model over it', async () => {
		localStorage.setItem(SAW_MODEL_KEY, JSON.stringify(STORED));
		const core = modelCore();
		await seedSawModel(core);
		const theirs = STORED.replace('[1]', '[1,4]');
		localStorage.setItem(SAW_MODEL_KEY, JSON.stringify(theirs));
		window.dispatchEvent(new StorageEvent('storage', { key: SAW_MODEL_KEY, newValue: localStorage.getItem(SAW_MODEL_KEY) }));
		await vi.waitFor(() => expect(core.model).toBe(theirs));
		await saveSawModel(core);
		expect(stored()).toBe(theirs);
	});
});
