/**
 * PR 1c: the layout decides the boot before it takes any writer admission.
 * The real `+layout.ts` on a stage-2 history takes none, so the recipe app's
 * exclusive lease is available; an ordinary page holds it for life; a
 * predicted recipe boot that falls back to the facade takes it late.
 */
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { afterEach, beforeEach, describe, expect, it, test, vi } from 'vitest';
import { RECIPE_CAPTURE_LOCK, recipeJournal } from '#lib/history-db/recipe-capture.js';
import { MARKER_KEY } from '#lib/history-db/names.js';
import { Env, openTab, row } from '#lib/history-db/test-kit.js';
import type { RecipeCaptureCoordinator } from '#lib/history/recipe-capture.js';
import { freshStorage } from '#lib/history/idb-test-kit.js';
import { freshFile, memoryDetails, memoryDisk } from '#lib/history-source/sqlite-kit.js';
import { blankBean } from '#lib/bean/model.js';
import { APP_OWNER_LOCK, decideBootAdmission } from './boot-admission.js';
import { countRecipeBusy, drive, journalFile } from './local-recipe-kit.js';

const { bootHistoryDb } = vi.hoisted(() => ({ bootHistoryDb: vi.fn() }));
vi.mock('#lib/history-db/start.js', async (importOriginal) => ({
	...(await importOriginal<typeof import('#lib/history-db/start.js')>()),
	bootHistoryDb,
	stagedBootActive: () => true
}));

beforeEach(() => vi.useFakeTimers());
afterEach(() => {
	vi.useRealTimers();
	vi.unstubAllEnvs();
});

const DONE = JSON.stringify({ state: 'done', generation: 0, poolGeneration: 0, at: 1 });
const PENDING = JSON.stringify({ state: 'pending', failures: 1, nextTryAt: 0, lastError: null, rebuildIndex: false });

describe('the boot admission decision', () => {
	const storage = (marker: string | null) => ({ getItem: () => marker, setItem: () => {}, removeItem: () => {} });
	it.each([
		['the recipe boot is switched off', { storage: storage(DONE), staged: true, enabled: false }],
		['the staged history boot cannot run', { storage: storage(DONE), staged: false, enabled: true }],
		['no storage', { storage: null, staged: true, enabled: true }],
		['no marker', { storage: storage(null), staged: true, enabled: true }],
		['a flip that has not passed', { storage: storage(PENDING), staged: true, enabled: true }],
		['an unreadable marker', { storage: storage('{'), staged: true, enabled: true }]
	] as const)('is ordinary when %s', (_, deps) => {
		expect(decideBootAdmission(deps)).toBe('ordinary');
	});
	it('is the recipe boot when the marker says stage 2 is the truth', () => {
		expect(decideBootAdmission({ storage: storage(DONE), staged: true, enabled: true })).toBe('recipes');
	});
});

/** Let the clock run until `done` holds (a lease the app started has ended). */
async function until(done: () => boolean): Promise<void> {
	for (let i = 0; i < 2_000 && !done(); i++) await vi.advanceTimersByTimeAsync(1);
}

/** A stage-2 history owner in this tab, and a fresh module graph. The
 * recipe path runs with the build switch on, as the flip will build it. */
async function stage2Page(marker: string | null, recipeBoot = true) {
	vi.stubEnv('VITE_RECIPE_BOOT', recipeBoot ? '1' : '0');
	vi.resetModules();
	(await import('#lib/wasm/de1_wasm.js')).initSync({ module: readFileSync(path.resolve('src/lib/wasm/de1_wasm_bg.wasm')) });
	journalFile();
	const disk = memoryDisk();
	const env = new Env({ engine: (ctx) => disk.engine(ctx), onKill: (ctx) => disk.kill(ctx), recipeJournal: () => recipeJournal.read() });
	const busy = countRecipeBusy(env.locks);
	const file = freshFile();
	await drive(disk.plant(file));
	const expectFile = { role: 'authority' as const, file, generation: 0 };
	const target = { pool: 'db' as const, generation: 0, file, role: 'authority' as const, create: false, journal: 'truncate' as const };
	const tab = openTab(env, { stage: 2, expect: expectFile, target });
	await drive(tab.client.read('writeSeq'));
	Object.defineProperty(navigator, 'locks', { configurable: true, value: env.locks.forCtx(tab.ctx) });
	freshStorage({ stage2: async () => ({ client: tab.client, details: memoryDetails(), storage: localStorage }) });
	bootHistoryDb.mockResolvedValue({ client: tab.client, choice: { stage: 2, target, expect: expectFile } });
	if (marker === null) localStorage.removeItem(MARKER_KEY);
	else localStorage.setItem(MARKER_KEY, marker);
	const holds = () => env.locks.held.filter((h) => h.name === RECIPE_CAPTURE_LOCK && h.mode === 'shared' && h.ctx === tab.ctx).length;
	const shared = () => holds() > 0;
	const layout = async () => {
		const mod = await drive(import('../../routes/+layout.ts'));
		return (mod.load as unknown as () => { coreError: string | null; admission: string; elsewhere: boolean })();
	};
	/** Another tab of this origin that owns the recipe app until `leave`. */
	const otherOwner = () => {
		let leave!: () => void;
		void env.locks.forCtx('other-tab').request(APP_OWNER_LOCK, { mode: 'exclusive' }, () => new Promise<void>((done) => { leave = done; }));
		return () => leave();
	};
	const owns = () => env.locks.held.some((h) => h.name === APP_OWNER_LOCK && h.ctx === tab.ctx);
	return { tab, env, busy, shared, holds, owns, otherOwner, layout, close: async () => { await drive(tab.client.stop()); tab.close(); } };
}

test('the real layout on a stage-2 history takes no admission, and the recipe app boots', async () => {
	const page = await stage2Page(DONE);
	try {
		expect(await page.layout()).toEqual({ coreError: null, admission: 'recipes', elsewhere: false });
		expect(page.shared(), 'no ordinary admission held').toBe(false);
		const { createLocalRecipeApp } = await import('./app.svelte.js');
		const app = await drive(createLocalRecipeApp(null));
		try {
			expect(app.localRecipeView).toBeNull();
			expect(page.owns(), 'this tab owns the recipe app').toBe(true);
			await until(() => page.holds() > 0);
			expect(page.holds(), 'the coordinator holds the page\'s admission while idle').toBe(1);
		} finally { app.dispose(); }
		await until(() => !page.shared());
		expect(page.shared(), 'let go with the app').toBe(false);
	} finally { await page.close(); }
});

/** The switch off (the build today): the facade path exactly as before. On
 * a stage-2 history every page takes ordinary admission at load, recovers
 * first, and the boot selector chooses the facade. */
test('with the recipe boot switched off, a stage-2 page boots the facade as before', async () => {
	const page = await stage2Page(DONE, false);
	try {
		const { RECIPE_BOOT_ENABLED, chooseAppBoot } = await import('./app-boot.svelte.js');
		expect(RECIPE_BOOT_ENABLED).toBe(false);
		expect(await page.layout()).toEqual({ coreError: null, admission: 'ordinary', elsewhere: false });
		expect(page.shared(), 'ordinary admission at load').toBe(true);
		expect(page.owns(), 'no recipe app owner').toBe(false);
		expect(chooseAppBoot({ client: page.tab.client, choice: { stage: 2 } })).toBe('facade');
		const { getBeanStore } = await import('#lib/bean/index.js');
		getBeanStore().upsertBean({ ...blankBean('bean:example'), name: 'Example bag', bagSize: 40, remaining: 40 });
		expect(getBeanStore().getBean('bean:example')?.remaining).toBe(40);
	} finally {
		(await import('./boot-admission.js')).releaseOrdinaryAdmission();
		await page.close();
	}
});

/** The recipe app (1c B): its coordinator holds this page's ordinary
 * admission while idle, lets it go for each lease and takes it back after.
 * Each ordinary write kind lands between leases; none lands during one. */
test('the recipe app admits each ordinary write kind between its leases, and none during one', async () => {
	const page = await stage2Page(DONE);
	try {
		await page.layout();
		const { createLocalRecipeApp } = await import('./app.svelte.js');
		const { getBeanStore } = await import('#lib/bean/index.js');
		const app = await drive(createLocalRecipeApp(null));
		const recipe = (app as unknown as { localRecipe: RecipeCaptureCoordinator }).localRecipe;
		const library = getBeanStore();
		try {
			await until(() => recipe.holdingIdle);
			expect(recipe.holdingIdle).toBe(true);
			// Between leases: the bean store's synchronous write, a short
			// ordinary library effect, and the history owner's row write.
			library.upsertBean({ ...blankBean('bean:example'), name: 'Example bag', bagSize: 40, remaining: 40 });
			await drive(recipe.ordinaryLibraryEffect(() => library.updateBean('bean:example', { remaining: 30 })));
			expect(await drive(page.tab.client.capture(row('shot:ordinary-a', 1)))).toBe('written');
			expect(page.busy.count).toBe(0);
			// During this tab's own lease: none of them.
			let late: Promise<unknown> | null = null;
			await drive(recipe.exclusive(async () => {
				expect(page.holds(), 'the idle hold is let go for the lease').toBe(0);
				expect(() => library.updateBean('bean:example', { remaining: 1 })).toThrow('committing');
				await expect(recipe.ordinaryLibraryEffect(() => library.updateBean('bean:example', { remaining: 1 }))).rejects.toThrow('Another tab');
				late = page.tab.client.capture(row('shot:ordinary-b', 2));
				await vi.advanceTimersByTimeAsync(50);
				expect(page.busy.count, 'the history owner was refused under the lease').toBeGreaterThan(0);
			}));
			expect(library.getBean('bean:example')?.remaining).toBe(30);
			await until(() => page.holds() > 0);
			expect(page.holds(), 'taken back once the lease ends').toBe(1);
			expect(await drive(late!), 'the refused row lands after the lease').toBe('written');
			library.updateBean('bean:example', { remaining: 25 });
			expect(library.getBean('bean:example')?.remaining).toBe(25);
			// A lease that leaves a backlog leaves the hold off: every ordinary
			// writer stays fenced until a later lease ends without one.
			const item = { tab: 'recipe:example', seq: 1, atMs: 1, capture: { checkpoint: { stamp: { lineage: 'example' } } } } as never;
			await drive(recipe.exclusive(async () => { await recipeJournal.save(item); }));
			await vi.advanceTimersByTimeAsync(50);
			expect(recipe.holdingIdle, 'not under a backlog').toBe(false);
			expect(() => library.updateBean('bean:example', { remaining: 20 })).toThrow('admission required');
			await drive(recipe.exclusive(async () => { await recipeJournal.retire(item); }));
			await until(() => recipe.holdingIdle);
			library.updateBean('bean:example', { remaining: 20 });
			expect(library.getBean('bean:example')?.remaining).toBe(20);
		} finally { app.dispose(); }
	} finally { await page.close(); }
});

/** 1c: one recipe tab per origin. A second one takes no admission, runs no
 * recovery, builds no app and shows that Crema is open in another tab. */
test('a second recipe tab shows that Crema is open elsewhere and writes nothing', async () => {
	const page = await stage2Page(DONE);
	const leave = page.otherOwner();
	try {
		const recovery = await import('#lib/history/recipe-boot.js');
		const recover = vi.spyOn(recovery, 'recoverRecipeCaptureAtBoot');
		expect(await page.layout()).toEqual({ coreError: null, admission: 'recipes', elsewhere: true });
		expect(recover).not.toHaveBeenCalled();
		expect(page.shared()).toBe(false);
		const { getBeanLibraryStoreForRecovery } = await import('#lib/bean/store.svelte.js');
		expect(() => getBeanLibraryStoreForRecovery().upsertBean({ ...blankBean('bean:example'), name: 'Example bag', bagSize: 40, remaining: 40 })).toThrow('admission required');
		// The boot selector refuses the recipe app here too, before building it.
		const { createBootedApp } = await import('./app-boot.svelte.js');
		const { OpenElsewhereError } = await import('./boot-admission.js');
		await expect(drive(createBootedApp(null))).rejects.toBeInstanceOf(OpenElsewhereError);
		expect(page.holds()).toBe(0);
	} finally {
		leave();
		await page.close();
	}
});

test('an ordinary layout holds admission for the page\'s life, so the recipe lease is never available', async () => {
	const page = await stage2Page(null);
	try {
		expect(await page.layout()).toEqual({ coreError: null, admission: 'ordinary', elsewhere: false });
		expect(page.shared()).toBe(true);
		const { createLocalRecipeApp } = await import('./app.svelte.js');
		await expect(drive(createLocalRecipeApp(null))).rejects.toThrow('Another local writer');
	} finally {
		(await import('./boot-admission.js')).releaseOrdinaryAdmission();
		await page.close();
	}
});

test('a predicted recipe boot that falls back to the facade takes admission late', async () => {
	const page = await stage2Page(DONE);
	try {
		expect(await page.layout()).toEqual({ coreError: null, admission: 'recipes', elsewhere: false });
		const { getBeanLibraryStoreForRecovery } = await import('#lib/bean/store.svelte.js');
		const library = getBeanLibraryStoreForRecovery();
		const bag = { ...blankBean('bean:example'), name: 'Example bag', bagSize: 40, remaining: 40 };
		expect(() => library.upsertBean(bag), 'no write outside the fence before admission').toThrow('admission required');
		const { takeOrdinaryAdmission } = await import('./boot-admission.js');
		await drive(takeOrdinaryAdmission());
		expect(page.shared()).toBe(true);
		library.upsertBean(bag);
		expect(library.getBean('bean:example')?.remaining).toBe(40);
		expect(await drive(takeOrdinaryAdmission()), 'taken once').toBeTypeOf('function');
		expect(page.holds()).toBe(1);
	} finally {
		(await import('./boot-admission.js')).releaseOrdinaryAdmission();
		await page.close();
	}
});
