/** The model save gates are also wired at the app's completion/reset funnel (#970). */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ShotDisposition, type CoreOutput } from '#lib/core/crema-core.js';
import { loadCore } from '#lib/core/index.js';
import { resetStorageStateForTest } from '#lib/utils/storage.js';
import { CremaApp } from './app.svelte';
import { FLOW_CALIBRATION_KEY, resetFlowCalibrationStoreForTest, seedFlowCalibration } from './flow-calibration-store';
import { SAW_MODEL_KEY, resetSawModelStoreForTest, seedSawModel } from './saw-model-store';

const LEDGER = '{"machines":{"1":{"rows":[{"shotId":"stored"}]}}}';
const MODEL = '{"entries":[1]}';
const EMPTY_LEDGER = '{"machines":{}}';
const EMPTY_MODEL = '{"entries":[]}';

async function harness() {
	const core = await loadCore();
	let resets = 0;
	let ledger = EMPTY_LEDGER;
	let model = EMPTY_MODEL;
	vi.spyOn(core, 'panicRecoveries').mockImplementation(() => resets);
	const loadLedger = vi.spyOn(core, 'loadFlowCalibrationJson').mockImplementation(async (blob) => {
		ledger = blob ?? EMPTY_LEDGER;
		return { type: 'Loaded' };
	});
	const loadModel = vi.spyOn(core, 'loadSawModelJson').mockImplementation(async (blob) => {
		model = blob ?? EMPTY_MODEL;
		return { type: 'Loaded' };
	});
	const readLedger = vi.spyOn(core, 'flowCalibrationJson').mockImplementation(async () => ledger);
	const readModel = vi.spyOn(core, 'sawModelJson').mockImplementation(async () => model);
	// Drive just the completion path; the fixture has no captured shot.
	vi.spyOn(core, 'takeStoredShot').mockReturnValue(null);
	localStorage.setItem(FLOW_CALIBRATION_KEY, LEDGER);
	localStorage.setItem(SAW_MODEL_KEY, JSON.stringify(MODEL));
	await seedFlowCalibration(core);
	await seedSawModel(core);
	const app = new CremaApp(core, null);
	const internals = app as unknown as {
		applyCoreOutput(output: CoreOutput): void;
		replayFiber: unknown;
	};
	return {
		loadLedger, loadModel, readLedger, readModel,
		setBlobs: (nextLedger: string, nextModel: string) => { ledger = nextLedger; model = nextModel; },
		/** The core says the ledger changed (a measured shot, a merge): the flow-cal store saves it. */
		ledgerChanged: () => internals.applyCoreOutput({ events: [{ type: 'FlowCalibrationChanged' }], commands: [] }),
		startFlowCalibration: () => app.startFlowCalibration(),
		complete: () => internals.applyCoreOutput({
			events: [{ type: 'ShotCompleted', content: { duration: 1000, sample_count: 0, disposition: ShotDisposition.SkipCleaning } }],
			commands: []
		}),
		// The replay's non-null fiber is the app's live-vs-replay seam. No
		// packets or capture are needed to exercise the completion funnel.
		replay: (active: boolean) => { internals.replayFiber = active ? {} : null; },
		reset: () => {
			ledger = EMPTY_LEDGER;
			model = EMPTY_MODEL;
			resets += 1;
			internals.applyCoreOutput({ events: [], commands: [] });
		}
	};
}

beforeEach(() => {
	localStorage.clear();
	resetStorageStateForTest();
	resetFlowCalibrationStoreForTest();
	resetSawModelStoreForTest();
});
afterEach(() => vi.restoreAllMocks());

describe('app model persistence', () => {
	it('a replay completion never saves the shadow ledger or model, but a live completion does', async () => {
		const h = await harness();
		h.setBlobs(EMPTY_LEDGER, EMPTY_MODEL);
		h.replay(true);
		try {
			h.complete();
			await Promise.resolve();
			expect(h.readLedger).not.toHaveBeenCalled();
			expect(h.readModel).not.toHaveBeenCalled();
			expect(localStorage.getItem(FLOW_CALIBRATION_KEY)).toBe(LEDGER);
			expect(localStorage.getItem(SAW_MODEL_KEY)).toBe(JSON.stringify(MODEL));
		} finally {
			h.replay(false);
		}
		const learnedLedger = LEDGER.replace('stored', 'learned');
		const learnedModel = MODEL.replace('[1]', '[1,2]');
		h.setBlobs(learnedLedger, learnedModel);
		h.complete();
		await vi.waitFor(() => {
			expect(localStorage.getItem(FLOW_CALIBRATION_KEY)).toBe(learnedLedger);
			expect(localStorage.getItem(SAW_MODEL_KEY)).toBe(JSON.stringify(learnedModel));
		});
	});

	it("a ledger change during a replay never saves; a live one does (the flow-cal store's replay gate)", async () => {
		const h = await harness();
		h.startFlowCalibration();
		const replayLedger = LEDGER.replace('stored', 'replayed');
		h.setBlobs(replayLedger, EMPTY_MODEL);
		h.replay(true);
		try {
			h.ledgerChanged();
			await new Promise((r) => setTimeout(r, 0));
			expect(localStorage.getItem(FLOW_CALIBRATION_KEY)).toBe(LEDGER);
		} finally {
			h.replay(false);
		}
		const liveLedger = LEDGER.replace('stored', 'live');
		h.setBlobs(liveLedger, EMPTY_MODEL);
		h.ledgerChanged();
		await vi.waitFor(() => expect(localStorage.getItem(FLOW_CALIBRATION_KEY)).toBe(liveLedger));
	});

	it('the app recovery watch seeds both models into the fresh core', async () => {
		const h = await harness();
		h.reset();
		await vi.waitFor(() => {
			expect(h.loadLedger.mock.calls).toEqual([[LEDGER], [LEDGER]]);
			expect(h.loadModel.mock.calls).toEqual([[MODEL], [MODEL]]);
		});
		const learnedLedger = LEDGER.replace('stored', 'after-reset');
		const learnedModel = MODEL.replace('[1]', '[1,3]');
		h.setBlobs(learnedLedger, learnedModel);
		h.complete();
		await vi.waitFor(() => {
			expect(localStorage.getItem(FLOW_CALIBRATION_KEY)).toBe(learnedLedger);
			expect(localStorage.getItem(SAW_MODEL_KEY)).toBe(JSON.stringify(learnedModel));
		});
	});
});
