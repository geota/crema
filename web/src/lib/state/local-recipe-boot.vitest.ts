import { readFileSync } from 'node:fs';
import path from 'node:path';
import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { CremaBridge } from '#lib/wasm/de1_wasm.js';
import { blankBean } from '#lib/bean/model.js';
import type { CremaCore } from '#lib/core/index.js';
import type { CaptureAuthority, CaptureCommit } from '#lib/history-db/recipe-capture.js';
import type { OnceName } from '#lib/history-db/protocol.js';
import { RECIPE_CAPTURE_LOCK, recipeInbox, recipeJournal } from '#lib/history-db/recipe-capture.js';
import { Env, openTab } from '#lib/history-db/test-kit.js';
import { freshStorage } from '#lib/history/idb-test-kit.js';
import { freshFile, memoryDetails, memoryDisk } from '#lib/history-source/sqlite-kit.js';
import { CupField, RunPhase } from '#lib/core/crema-core.js';
import { RECIPE_FIXTURE as recipe, advance, bookoo, drive, explicitTicks, journalFile, plantJournal, saved } from './local-recipe-kit.js';

const { bootHistoryDb } = vi.hoisted(() => ({ bootHistoryDb: vi.fn() }));
vi.mock('#lib/history-db/start.js', async (importOriginal) => ({
	...(await importOriginal<typeof import('#lib/history-db/start.js')>()),
	bootHistoryDb,
	stagedBootActive: () => false
}));

// One controlled clock for the core, the page and the fake history owner.
beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

type Internals = { core: CremaCore };

test('fresh local boot recovers, then migrates with every library writer excluded; cup inputs are ordered checkpoints, taken while saves fail, and survive reload', async () => {
	journalFile();
	const disk = memoryDisk();
	const env = new Env({ engine: (ctx) => disk.engine(ctx), onKill: (ctx) => disk.kill(ctx), recipeJournal: () => recipeJournal.read() });
	const file = freshFile();
	await drive(disk.plant(file));
	const expectFile = { role: 'authority' as const, file, generation: 0 };
	const target = { pool: 'db' as const, generation: 0, file, role: 'authority' as const, create: false, journal: 'truncate' as const };
	const tab = openTab(env, { stage: 2, expect: expectFile, target });
	await drive(tab.client.read('writeSeq'));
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
		await drive(navigator.locks.request(RECIPE_CAPTURE_LOCK, { mode: 'exclusive' }, async () => {
			const authority = await tab.client.once<CaptureAuthority>('recipeCaptureAuthority');
			const at = { monoMs: 0, wallMs: Date.now() - 1000 };
			const capture = JSON.parse(seed.recipe_arm_local_json(JSON.stringify({ facts: { authority, expected: null, ...stored.recipeCaptureFacts(), fallbackDoseG: null }, at, recipe, arm: {}, validation: {} }))) as CaptureCommit;
			await plantJournal({ tab: 'recipe:prepared', seq: 1, atMs: at.wallMs, capture });
		}));
	} finally { seed.free(); }

	// Loaded first, so boot's profile sync is in the lane before the inputs below.
	await drive((await import('#lib/profiles/index.js')).getProfileStore().ensureLoaded());
	// The migration replaces the library with no other writer admitted: its
	// lock is exclusive, and another tab's ordinary writer is refused.
	const migrateGrinders = BeanLibraryStore.prototype.migrateGrinders;
	let during: { exclusive: boolean; otherWriter: Promise<unknown> } | null = null;
	const migrate = vi.spyOn(BeanLibraryStore.prototype, 'migrateGrinders').mockImplementation(function (this: InstanceType<typeof BeanLibraryStore>, ...args) {
		during ??= {
			exclusive: env.locks.held.some((h) => h.name === RECIPE_CAPTURE_LOCK && h.mode === 'exclusive' && h.ctx === tab.ctx),
			otherWriter: env.locks.forCtx('other-tab').request(RECIPE_CAPTURE_LOCK, { mode: 'shared', ifAvailable: true }, async (lock) => lock !== null)
		};
		return migrateGrinders.apply(this, args);
	});
	const once = vi.spyOn(tab.client, 'once');
	const { createLocalRecipeApp, DOSE_FILL_KEY } = await import('./app.svelte.js');
	const app = await drive(createLocalRecipeApp(null));
	explicitTicks(app);
	const { getBeanStore } = await import('#lib/bean/index.js');
	const library = getBeanStore();
	const core = (app as unknown as Internals).core;
	const raw = await drive((await import('#lib/core/index.js')).loadCore());
	let down: { mockRestore(): void } | null = null;
	let expectedCup: { doseReading?: { g: number } } | null = null;
	try {
		expect(library).not.toBe(stored);
		expect(app.localRecipeView?.phase).toBe(RunPhase.Armed);
		expect(await drive(recipeJournal.read())).toBeNull();
		// The load migration ran once, on the singleton, after the recovery's
		// delivery: the bag's grinder is now a record.
		expect(migrate).toHaveBeenCalledTimes(1);
		expect(migrate.mock.contexts[0]).toBe(library);
		const delivered = once.mock.calls.findIndex(([name]) => name === 'recipeEntryWrite');
		expect(delivered).toBeGreaterThanOrEqual(0);
		expect(once.mock.invocationCallOrder[delivered]).toBeLessThan(migrate.mock.invocationCallOrder[0]);
		expect(during!.exclusive).toBe(true);
		expect(await drive(during!.otherWriter)).toBe(false);
		expect(library.allGrinders.map((g) => g.name)).toEqual(['Example grinder']);
		once.mockRestore();
		migrate.mockRestore();

		await drive(core.onNotification('De1State', new Uint8Array([2, 0]), performance.now()));
		// One cup scale, no dose scale: an empty scale, then a steady
		// 18.3 g put on it, is offered as the dose (#665).
		expect(await drive(core.connectScale('BOOKOO_SC', []))).toBeTruthy();
		for (const g of [0, 0, 18.3, 18.3, 18.3, 18.3, 18.3, 18.3, 18.3, 18.3]) {
			await drive(core.onNotification('ScaleWeight', bookoo(g), await advance(150)));
		}
		expect(core.doseFollow().cupOfferG).toBeCloseTo(18.3);
		await saved(app);
		const checkpoints = vi.spyOn(recipeInbox, 'append');
		await drive(app.useCupWeightAsDose());
		// The ordered lane stored a checkpoint for the attributed cup.
		await saved(app);
		expect(checkpoints).toHaveBeenCalledTimes(1);
		expect(JSON.parse(await drive(raw.cupJson())).doseReading?.g).toBeCloseTo(18.3);

		// Fill Brew off with that reading held: taken by the core in the lane,
		// then stored; the held reading stays the cup's dose.
		await advance(100);
		await drive(app.setDoseFillBrew(false));
		expect(localStorage.getItem(DOSE_FILL_KEY)).toBe('false');
		expect(app.state.current.doseScale.fillBrew).toBe(false);
		expect(JSON.parse(await drive(raw.cupJson())).doseReading?.g).toBeCloseTo(18.3);

		// An attributed cup load is a discrete checkpoint even when the loader
		// emits no CupChanged: a reopen restores what it loaded.
		const loaded = JSON.parse(await drive(raw.cupJson()));
		loaded.doseReading.g = 19.1;
		checkpoints.mockClear();
		await drive(core.loadCupJson(JSON.stringify(loaded), await advance(100)));
		await saved(app);
		expect(checkpoints).toHaveBeenCalledTimes(1);
		expectedCup = JSON.parse(await drive(raw.cupJson()));
		expect(expectedCup!.doseReading?.g).toBeCloseTo(19.1);
		checkpoints.mockRestore();
		expect(await drive(recipeJournal.read())).toBeNull();

		// A cup edit whose save fails: it is taken all the same, as are the
		// ones after it, and all of them wait in the inbox.
		const ask = tab.client.once.bind(tab.client);
		down = vi.spyOn(tab.client, 'once').mockImplementation((async (name: OnceName, arg?: unknown) => {
			if (name === 'recipeEntryWrite') throw new Error('store down');
			return ask(name, arg);
		}) as typeof tab.client.once);
		await drive(core.setCupValue(CupField.Yield, 40, await advance(100), Date.now()));
		await drive(core.setCupValue(CupField.Yield, 42, await advance(100), Date.now()));
		await advance(50);
		expectedCup = JSON.parse(await drive(raw.cupJson()));
		expect(app.localRecipeStopped).toBe(false);
		expect(await recipeInbox.entries()).toHaveLength(2);
	} finally {
		// The page closes: its reactive root, timers and held handles go.
		app.dispose();
		await drive(app.recipeStopped);
		down?.mockRestore();
	}

	// Reload: fresh modules (core, admission, stores) over the same storage,
	// history authority and inbox. Recovery writes what waited; the
	// cup comes back from the attributed checkpoint, not legacy storage.
	vi.resetModules();
	(await import('#lib/wasm/de1_wasm.js')).initSync({ module: readFileSync(path.resolve('src/lib/wasm/de1_wasm_bg.wasm')) });
	(await import('#lib/history/store.svelte.js')).setHistoryStoreDefaultsForTest({ locks: null, channel: null, visibility: false, estimate: async () => undefined, stage2 });
	await drive((await import('#lib/profiles/index.js')).getProfileStore().ensureLoaded());
	const reloaded = await import('./app.svelte.js');
	const next = await drive(reloaded.createLocalRecipeApp(null));
	explicitTicks(next);
	try {
		// Waits behind boot's own lane inputs (dose fill, profile sync).
		await drive((next as unknown as Internals).core.onTick(await advance(100)));
		expect(await recipeInbox.entries()).toEqual([]);
		expect(next.localRecipeView?.phase).toBe(RunPhase.Armed);
		const nextRaw = await drive((await import('#lib/core/index.js')).loadCore());
		expect(JSON.parse(await drive(nextRaw.cupJson()))).toEqual(expectedCup);
		expect(next.state.current.doseScale.fillBrew).toBe(false);
		const { getBeanStore: reloadedLibrary } = await import('#lib/bean/index.js');
		expect(reloadedLibrary().allGrinders.map((g) => g.name)).toEqual(['Example grinder']);
	} finally {
		next.dispose();
		await drive(tab.client.stop());
		tab.close();
	}
});
