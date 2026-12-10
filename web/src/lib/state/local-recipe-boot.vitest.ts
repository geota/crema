import { readFileSync } from 'node:fs';
import path from 'node:path';
import { expect, test, vi } from 'vitest';
import { CremaBridge } from '#lib/wasm/de1_wasm.js';
import { blankBean } from '#lib/bean/model.js';
import type { CremaCore } from '#lib/core/index.js';
import type { CaptureAuthority, CaptureCommit } from '#lib/history-db/recipe-capture.js';
import { RECIPE_CAPTURE_LOCK, recipeJournal } from '#lib/history-db/recipe-capture.js';
import { Env, openTab } from '#lib/history-db/test-kit.js';
import { freshStorage } from '#lib/history/idb-test-kit.js';
import { freshFile, memoryDetails, memoryDisk } from '#lib/history-source/sqlite-kit.js';
import { RunActionKind, RunPhase } from '#lib/core/crema-core.js';

const { bootHistoryDb } = vi.hoisted(() => ({ bootHistoryDb: vi.fn() }));
vi.mock('#lib/history-db/start.js', async (importOriginal) => ({
	...(await importOriginal<typeof import('#lib/history-db/start.js')>()),
	bootHistoryDb,
	stagedBootActive: () => false
}));

/** Test-only OPFS atomic replacement; it outlives a module reload. */
function journalFile() {
	let text: string | null = null;
	Object.defineProperty(navigator, 'storage', { configurable: true, value: { getDirectory: async () => ({
		async getFileHandle(_name: string, opts?: { create?: boolean }) {
			if (text === null) {
				if (!opts?.create) throw new DOMException('missing', 'NotFoundError');
				text = '';
			}
			return { getFile: async () => ({ text: async () => text }), createWritable: async () => {
				let staged = '';
				return { write: async (value: string) => { staged = value; }, close: async () => { text = staged; }, abort: async () => {} };
			} };
		},
		async removeEntry() { text = null; }
	}) } });
}

// Same synthetic Bookoo frame used by the core's scale unit tests.
function bookoo(g: number): Uint8Array {
	const c = Math.round(g * 100);
	const bytes = new Uint8Array(20);
	bytes.set([3, 0x0b, 0, 0, 0, 0, 0x2b, (c >> 16) & 0xff, (c >> 8) & 0xff, c & 0xff]);
	bytes[19] = bytes.slice(0, 19).reduce((a, b) => a ^ b, 0);
	return bytes;
}

const recipe = { v: 1, id: 'recipe:example', name: 'Example', createdAt: 1, updatedAt: 1, steps: [
	{ id: 's_setup001', kind: 'instruction', body: 'Prepare the cup' },
	{ id: 's_shot0001', kind: 'shot', profile: { type: 'profile', id: 'profile:example', name: 'Example' }, doseG: 18, yieldTarget: { mode: 'grams', value: 36 } }
] };

type Internals = { core: CremaCore; stopBrewTick(): void };

test('fresh local boot constructs the library singleton, recovers, then migrates; cup dose input is ordered, refused when uncertain and survives reload', async () => {
	journalFile();
	const disk = memoryDisk();
	const env = new Env({ engine: (ctx) => disk.engine(ctx), onKill: (ctx) => disk.kill(ctx), recipeJournal: () => recipeJournal.read() });
	const file = freshFile();
	await disk.plant(file);
	const expectFile = { role: 'authority' as const, file, generation: 0 };
	const target = { pool: 'db' as const, generation: 0, file, role: 'authority' as const, create: false, journal: 'truncate' as const };
	const tab = openTab(env, { stage: 2, expect: expectFile, target });
	await tab.client.read('writeSeq');
	Object.defineProperty(navigator, 'locks', { configurable: true, value: env.locks.forCtx(tab.ctx) });
	const stage2 = async () => ({ client: tab.client, details: memoryDetails(), storage: localStorage });
	freshStorage({ stage2 });
	bootHistoryDb.mockResolvedValue({ client: tab.client, choice: { stage: 2, target, expect: expectFile } });

	// The stored library as an earlier page left it: a bag naming its grinder,
	// no grinder records yet. Written by a separate instance, never the singleton.
	const { BeanLibraryStore } = await import('#lib/bean/store.svelte.js');
	const stored = new BeanLibraryStore();
	stored.upsertBean({ ...blankBean('bean:example'), name: 'Example bag', bagSize: 40, remaining: 40, grinder: 'Example grinder' });
	stored.setActiveBean('bean:example');
	expect(stored.allGrinders).toEqual([]);
	const seed = new CremaBridge();
	try {
		await navigator.locks.request(RECIPE_CAPTURE_LOCK, { mode: 'exclusive' }, async () => {
			const authority = await tab.client.once<CaptureAuthority>('recipeCaptureAuthority');
			const at = { monoMs: 0, wallMs: Date.now() - 1000 };
			const capture = JSON.parse(seed.recipe_arm_local_json(JSON.stringify({ facts: { authority, expected: null, ...stored.recipeCaptureFacts(), fallbackDoseG: null }, at, recipe, arm: {}, validation: {} }))) as CaptureCommit;
			await recipeJournal.save({ tab: 'recipe:prepared', seq: 1, atMs: at.wallMs, capture });
		});
	} finally { seed.free(); }

	// Loaded first, so boot's profile sync is in the lane before the fault below.
	await (await import('#lib/profiles/index.js')).getProfileStore().ensureLoaded();
	const migrate = vi.spyOn(BeanLibraryStore.prototype, 'migrateGrinders');
	const once = vi.spyOn(tab.client, 'once');
	const { createLocalRecipeApp, DOSE_FILL_KEY } = await import('./app.svelte.js');
	const app = await createLocalRecipeApp(null);
	const { getBeanStore } = await import('#lib/bean/index.js');
	const library = getBeanStore();
	const internals = app as unknown as Internals;
	try {
		expect(library).not.toBe(stored);
		expect(app.localRecipeView?.phase).toBe(RunPhase.Armed);
		expect(await recipeJournal.read()).toBeNull();
		// The load migration ran once, on the singleton, after the recovery's
		// delivery and with admission: the bag's grinder is now a record.
		expect(migrate).toHaveBeenCalledTimes(1);
		expect(migrate.mock.contexts[0]).toBe(library);
		const delivered = once.mock.calls.findIndex(([name]) => name === 'recipeCaptureDelivery');
		expect(delivered).toBeGreaterThanOrEqual(0);
		expect(once.mock.invocationCallOrder[delivered]).toBeLessThan(migrate.mock.invocationCallOrder[0]);
		expect(library.allGrinders.map((g) => g.name)).toEqual(['Example grinder']);
		once.mockRestore();
		migrate.mockRestore();

		const core = internals.core;
		const raw = await (await import('#lib/core/index.js')).loadCore();
		let mono = performance.now() + 1000;
		const clock = vi.spyOn(performance, 'now').mockImplementation(() => mono);
		try {
			await core.onNotification('De1State', new Uint8Array([2, 0]), mono);
			// One cup scale, no dose scale: an empty scale, then a steady
			// 18.3 g put on it, is offered as the dose (#665).
			expect(await core.connectScale('BOOKOO_SC', [])).toBeTruthy();
			for (const g of [0, 0, 18.3, 18.3, 18.3, 18.3, 18.3, 18.3, 18.3, 18.3]) {
				mono += 150;
				await core.onNotification('ScaleWeight', bookoo(g), mono);
			}
			expect(core.doseFollow().cupOfferG).toBeCloseTo(18.3);
			const checkpoint = vi.spyOn(recipeJournal, 'save');
			await app.useCupWeightAsDose();
			// The ordered lane journaled a checkpoint for the attributed cup.
			expect(checkpoint).toHaveBeenCalled();
			checkpoint.mockRestore();
			expect(JSON.parse(await raw.cupJson()).doseReading?.g).toBeCloseTo(18.3);
			expect(await recipeJournal.read()).toBeNull();

			// An uncertain capture: the journal write landed, its
			// acknowledgement didn't. Cup inputs never reach the core after it.
			const runId = app.localRecipeView!.runId!;
			const save = recipeJournal.save;
			const fault = vi.spyOn(recipeJournal, 'save').mockImplementationOnce(async (item) => {
				await save(item);
				throw new Error('lost journal acknowledgement');
			});
			try {
				mono += 100;
				await expect(app.localRecipeHandAction({ runId, action: RunActionKind.Start })).rejects.toThrow('lost journal acknowledgement');
			} finally { fault.mockRestore(); }
			const pending = await recipeJournal.read();
			expect(pending).toBeTruthy();
			const useDose = vi.spyOn(raw, 'useCupWeightAsDose');
			const fill = vi.spyOn(raw, 'setDoseFillEnabled');
			mono += 100;
			await expect(app.useCupWeightAsDose()).rejects.toThrow('Local recipe input stopped');
			await expect(app.setDoseFillBrew(false)).rejects.toThrow('Local recipe input stopped');
			expect(useDose).not.toHaveBeenCalled();
			expect(fill).not.toHaveBeenCalled();
			expect(localStorage.getItem(DOSE_FILL_KEY)).toBeNull();
			expect(app.state.current.doseScale.fillBrew).toBe(true);
			expect(await recipeJournal.read()).toEqual(pending);
			useDose.mockRestore();
			fill.mockRestore();
		} finally { clock.mockRestore(); }
	} finally {
		internals.stopBrewTick();
		app.idleSleep.stop();
	}

	// Reload: fresh modules (core, admission, stores) over the same storage,
	// history authority and journal. Recovery delivers the pending item; the
	// chosen dose comes back from the attributed checkpoint, not legacy storage.
	vi.resetModules();
	(await import('#lib/wasm/de1_wasm.js')).initSync({ module: readFileSync(path.resolve('src/lib/wasm/de1_wasm_bg.wasm')) });
	(await import('#lib/history/store.svelte.js')).setHistoryStoreDefaultsForTest({ locks: null, channel: null, visibility: false, estimate: async () => undefined, stage2 });
	await (await import('#lib/profiles/index.js')).getProfileStore().ensureLoaded();
	const reloaded = await import('./app.svelte.js');
	const next = await reloaded.createLocalRecipeApp(null);
	try {
		// Waits behind boot's own lane inputs (dose fill, profile sync).
		await (next as unknown as Internals).core.onTick(performance.now());
		expect(await recipeJournal.read()).toBeNull();
		expect(next.localRecipeView?.current).toBe('s_setup001');
		const cup = JSON.parse(await (next as unknown as Internals).core.cupJson());
		expect(cup.doseReading?.g).toBeCloseTo(18.3);
		expect(next.state.current.doseScale.fillBrew).toBe(true);
		const { getBeanStore: reloadedLibrary } = await import('#lib/bean/index.js');
		expect(reloadedLibrary().allGrinders.map((g) => g.name)).toEqual(['Example grinder']);
	} finally {
		(next as unknown as Internals).stopBrewTick();
		next.idleSleep.stop();
		await tab.client.stop();
		tab.close();
	}
}, 20_000); // a whole boot, twice: slow under a loaded parallel run
