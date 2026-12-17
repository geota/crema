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
import type { CremaCore } from '#lib/core/index.js';
import { RunActionKind } from '#lib/core/crema-core.js';
import { freshStorage } from '#lib/history/idb-test-kit.js';
import { freshFile, memoryDetails, memoryDisk } from '#lib/history-source/sqlite-kit.js';
import { blankBean } from '#lib/bean/model.js';
import { APP_OWNER_LOCK, decideBootAdmission } from './boot-admission.js';
import { countRecipeBusy, drive, explicitTicks, journalFile } from './local-recipe-kit.js';

const { bootHistoryDb, doneRecord } = vi.hoisted(() => ({ bootHistoryDb: vi.fn(), doneRecord: { text: null as string | null } }));
vi.mock('#lib/history-db/start.js', async (importOriginal) => ({
	...(await importOriginal<typeof import('#lib/history-db/start.js')>()),
	bootHistoryDb,
	stagedBootActive: () => true
}));
// The OPFS done-record the page reads: none unless a test plants one.
vi.mock('#lib/history-db/marker.js', async (importOriginal) => ({
	...(await importOriginal<typeof import('#lib/history-db/marker.js')>()),
	opfsDoneRecordReader: () => ({ read: async () => doneRecord.text })
}));

beforeEach(() => {
	vi.useFakeTimers();
	doneRecord.text = null;
});
afterEach(() => {
	vi.useRealTimers();
	vi.unstubAllEnvs();
});

const DONE = JSON.stringify({ state: 'done', generation: 0, poolGeneration: 0, at: 1 });
const PENDING = JSON.stringify({ state: 'pending', failures: 1, nextTryAt: 0, lastError: null, rebuildIndex: false });

describe('the boot admission decision', () => {
	const storage = (marker: string | null) => ({ getItem: () => marker, setItem: () => {}, removeItem: () => {} });
	const record = (read: () => Promise<string | null>) => ({ read });
	const none = record(async () => null);
	it.each([
		['the recipe boot is switched off', { storage: storage(DONE), doneRecord: none, staged: true, enabled: false }],
		['the staged history boot cannot run', { storage: storage(DONE), doneRecord: none, staged: false, enabled: true }],
		['no storage', { storage: null, doneRecord: none, staged: true, enabled: true }],
		['no marker and no done-record', { storage: storage(null), doneRecord: none, staged: true, enabled: true }],
		['no marker and no OPFS', { storage: storage(null), doneRecord: null, staged: true, enabled: true }],
		['a flip that has not passed', { storage: storage(PENDING), doneRecord: none, staged: true, enabled: true }],
		['an unreadable marker', { storage: storage('{'), doneRecord: none, staged: true, enabled: true }],
		// A read that throws boots stage 1 (REVIEW-473 B2): no stage 2 to find.
		['the done-record read throws', { storage: storage(null), doneRecord: record(() => Promise.reject(new DOMException('denied', 'SecurityError'))), staged: true, enabled: true }],
		['the switch is off, whatever the done-record says', { storage: storage(null), doneRecord: record(async () => DONE), staged: true, enabled: false }]
	] as const)('is ordinary when %s', async (_, deps) => {
		expect(await decideBootAdmission(deps)).toBe('ordinary');
	});
	it('is the recipe boot when the marker says stage 2 is the truth', async () => {
		expect(await decideBootAdmission({ storage: storage(DONE), doneRecord: none, staged: true, enabled: true })).toBe('recipes');
	});
	/** #1059: the history boot finds stage 2 from the done-record when the
	 * marker is missing, or scans for the file when the record doesn't
	 * parse; the prediction does the same. */
	it.each([
		['a done-record', DONE],
		['a done-record that does not parse', '{']
	])('is the recipe boot with no marker but %s', async (_, text) => {
		expect(await decideBootAdmission({ storage: storage(null), doneRecord: record(async () => text), staged: true, enabled: true })).toBe('recipes');
		expect(await decideBootAdmission({ storage: storage(PENDING), doneRecord: record(async () => text), staged: true, enabled: true })).toBe('recipes');
	});
});

/** The boot selector's own imports, loaded before a test drives the fake
 * clock: on a slow runner a real module load would outlast the clock's
 * budget (CI on #1063). */
async function preloadBoot(): Promise<void> {
	await Promise.all([import('./app.svelte.js'), import('#lib/history-db/start.js'), import('./app-boot.svelte.js')]);
}

/** Let the clock run until `done` holds (a lease the app started has ended). */
async function until(done: () => boolean, ms = 2_000): Promise<void> {
	for (let i = 0; i < ms && !done(); i++) await vi.advanceTimersByTimeAsync(1);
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

/** #1063 review 1: a cold load of `/` with the switch on. Brew's bean
 * library migrates on first use, which needs admission: the shell renders
 * no screen until the recipe app has recovered and holds it. */
test('a cold load of the Brew screen on the recipe boot reads the stores only once admitted', { timeout: 60_000 }, async () => {
	const page = await stage2Page(DONE);
	await preloadBoot();
	const { mount, unmount, flushSync, createRawSnippet } = await import('svelte');
	await import('#lib/testing/dom-stubs.js');
	const Layout = (await import('../../routes/+layout.svelte')).default;
	const Brew = (await import('../../routes/+page.svelte')).default;
	const WithAppContext = (await import('#lib/testing/WithAppContext.svelte')).default;
	const bootMod = await import('./app-boot.svelte.js');
	const screens: ReturnType<typeof mount>[] = [];
	let bootedAtFirstRead: string | null | undefined;
	const children = createRawSnippet(() => ({
		render: () => '<div class="route"></div>',
		setup: (el: Element) => {
			bootedAtFirstRead ??= bootMod.appBoot.kind;
			screens.push(mount(WithAppContext, { target: el, props: { app: null, component: Brew } }));
		}
	}));
	const target = document.body.appendChild(document.createElement('div'));
	let shell: ReturnType<typeof mount> | null = null;
	const errors: unknown[] = [];
	const onError = (e: PromiseRejectionEvent | ErrorEvent) => errors.push('reason' in e ? e.reason : e.error);
	window.addEventListener('error', onError);
	try {
		const data = await page.layout();
		expect(data.admission).toBe('recipes');
		shell = mount(Layout, { target, props: { data, children } as never });
		flushSync();
		expect(target.querySelector('.route'), 'no screen before the recipe app is up').toBeNull();
		expect(target.querySelector('[role="status"]')?.textContent).toContain('Opening Crema');
		await until(() => { flushSync(); return target.querySelector('.route') !== null; });
		expect(target.querySelector('.route'), 'the Brew screen once admitted').not.toBeNull();
		expect(bootedAtFirstRead, 'the recipe app had recovered and migrated the library when Brew first read it').toBe('recipes');
		expect(errors).toEqual([]);
		// The shell's teardown disposes the app, and its owner goes (#1063 review 2.4).
		expect(page.owns()).toBe(true);
		for (const screen of screens.splice(0)) unmount(screen);
		unmount(shell);
		shell = null;
		await until(() => !page.owns());
		expect(page.owns(), 'let go when the shell is torn down').toBe(false);
	} finally {
		window.removeEventListener('error', onError);
		for (const screen of screens) unmount(screen);
		if (shell) unmount(shell);
		target.remove();
		const { bootedRecipeApp } = await import('./app-boot.svelte.js');
		bootedRecipeApp()?.dispose();
		await page.close();
	}
});

/** #1063 review 2.1: a recipe boot that fails over a lost history still
 * shows the history's recovery choices, not only Reload. */
test('a failed recipe boot over a lost history shows the recovery choices', { timeout: 60_000 }, async () => {
	const page = await stage2Page(DONE);
	await preloadBoot();
	const { mount, unmount, flushSync, createRawSnippet } = await import('svelte');
	await import('#lib/testing/dom-stubs.js');
	const Layout = (await import('../../routes/+layout.svelte')).default;
	const { getHistoryStore } = await import('#lib/history/store.svelte.js');
	const lost = vi.spyOn(getHistoryStore(), 'health', 'get').mockReturnValue('lost');
	const children = createRawSnippet(() => ({ render: () => '<div class="route"></div>' }));
	const target = document.body.appendChild(document.createElement('div'));
	let shell: ReturnType<typeof mount> | null = null;
	// An older facade tab's admission: the recipe boot's first lease fails.
	const facade = holdLock(page, 'facade-tab', 'shared');
	try {
		const data = await page.layout();
		shell = mount(Layout, { target, props: { data, children } as never });
		await until(() => { flushSync(); return target.querySelector('.clf-detail') !== null; }, 10_000);
		expect(target.querySelector('.route'), 'no screen').toBeNull();
		const buttons = [...target.querySelectorAll('button')].map((b) => b.textContent?.trim());
		expect(buttons, 'the lost history\'s recovery choices').toContain('Start empty');
	} finally {
		facade();
		lost.mockRestore();
		if (shell) unmount(shell);
		target.remove();
		await page.close();
	}
});

/** #1063 review 2.4: a layout that cannot load (a failed WASM download)
 * keeps no other tab out. */
test('a layout load that fails lets the recipe app owner go', async () => {
	const page = await stage2Page(DONE);
	vi.doMock('#lib/core/index.js', async (importOriginal) => ({
		...(await importOriginal<typeof import('#lib/core/index.js')>()),
		loadCore: () => Promise.reject(new Error('The wasm download failed'))
	}));
	try {
		const data = await page.layout();
		expect(data.coreError).toContain('wasm download failed');
		expect(page.owns(), 'no owner kept by a page that cannot load').toBe(false);
	} finally {
		vi.doUnmock('#lib/core/index.js');
		await page.close();
	}
});

/** #1063 review 2.2: only a lease never granted is contention. An abort
 * inside a granted lease is that work's own failure. */
test('an abort inside a granted lease is a failure, not contention', async () => {
	const page = await stage2Page(DONE);
	try {
		const { app, recipe } = await recipeApp(page);
		const { RecipeLeaseUnavailable } = await import('#lib/history/recipe-capture.js');
		try {
			const failed = await drive(recipe.exclusive(async () => { throw new DOMException('The write was aborted', 'AbortError'); })).catch((e: unknown) => e);
			expect(failed).not.toBeInstanceOf(RecipeLeaseUnavailable);
			expect((failed as DOMException).name).toBe('AbortError');
		} finally { app.dispose(); }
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

/** The recipe app booted on `page`, with its coordinator and core. */
async function recipeApp(page: Awaited<ReturnType<typeof stage2Page>>) {
	await page.layout();
	const { createLocalRecipeApp, CremaApp } = await import('./app.svelte.js');
	const { RecipeCaptureCoordinator } = await import('#lib/history/recipe-capture.js');
	const app = await drive(createLocalRecipeApp(null));
	explicitTicks(app);
	const recipe = (app as unknown as { localRecipe: RecipeCaptureCoordinator }).localRecipe;
	await until(() => recipe.holdingIdle);
	return { app, recipe, core: (app as unknown as { core: CremaCore }).core, CremaApp, Coordinator: RecipeCaptureCoordinator };
}

/** Hold the writer lock in `mode` from another context until the returned call. */
function holdLock(page: Awaited<ReturnType<typeof stage2Page>>, ctx: string, mode: 'shared' | 'exclusive'): () => void {
	let leave: (() => void) | null = null;
	let over = false;
	void page.env.locks.forCtx(ctx).request(RECIPE_CAPTURE_LOCK, { mode }, () => over ? undefined : new Promise<void>((done) => { leave = done; }));
	return () => { over = true; leave?.(); };
}

/** #1063 review 2: the daily history snapshot holds the shared writer lock
 * while it copies the database. A lease that waits past its bound was never
 * granted and changed nothing: live input waits in its place and runs once
 * the copy is done, an explicit action is refused, and nothing stops. */
test('a lease kept waiting by the snapshot copy keeps live input in order and stops nothing', async () => {
	const page = await stage2Page(DONE);
	try {
		const { app, core, Coordinator } = await recipeApp(page);
		try {
			const copyDone = holdLock(page, `${page.tab.ctx}/w-snapshot`, 'shared');
			await expect(drive(app.localRecipeHandAction({ runId: 'run:example', action: RunActionKind.Start } as never))).rejects.toThrow('Another local writer');
			expect(app.localRecipeStopped, 'a refused action stops nothing').toBe(false);
			const order: string[] = [];
			const first = core.onTick(performance.now()).then(() => order.push('first'));
			const second = core.onTick(performance.now() + 1).then(() => order.push('second'));
			await vi.advanceTimersByTimeAsync(Coordinator.leaseWaitMs * 3);
			expect(order, 'waiting, not dropped').toEqual([]);
			expect(app.localRecipeStopped).toBe(false);
			copyDone();
			await drive(Promise.all([first, second]));
			expect(order, 'in their order').toEqual(['first', 'second']);
			expect(app.localRecipeStopped).toBe(false);
		} finally { app.dispose(); }
	} finally { await page.close(); }
});

/** #1063 review 2: an idle hold that meets another writer asks again once
 * that writer has finished, without waiting for a later lease. */
test('the idle hold is taken again once a competing writer finishes', async () => {
	const page = await stage2Page(DONE);
	try {
		const { app, recipe, Coordinator } = await recipeApp(page);
		try {
			let other: (() => void) | null = null;
			await drive(recipe.exclusive(async () => { other = holdLock(page, 'other-writer', 'exclusive'); }));
			await vi.advanceTimersByTimeAsync(Coordinator.idleRetryMs * 2);
			expect(recipe.holdingIdle, 'not under another writer').toBe(false);
			other!();
			await vi.advanceTimersByTimeAsync(Coordinator.idleRetryMs * 2);
			expect(recipe.holdingIdle, 'taken again without a lease').toBe(true);
		} finally { app.dispose(); }
	} finally { await page.close(); }
});

/** #1063 review 4: a capture the inbox couldn't store stays only in this
 * page's memory (the core's head). Every ordinary writer is fenced by the
 * one check they share, the writer lock: the history owner's row write and
 * a short library effect are refused until a later lease ends without it. */
test('a capture held only in memory fences the history owner and library effects', async () => {
	const page = await stage2Page(DONE);
	try {
		const { app, recipe } = await recipeApp(page);
		try {
			// The core keeps a head this page couldn't store: its pending kind.
			const seat = recipe as unknown as { core: object };
			const real = seat.core;
			seat.core = new Proxy(real, { get: (target, prop) => {
				if (prop === 'recipe_pending_kind') return () => 'shot';
				const value: unknown = Reflect.get(target, prop);
				return typeof value === 'function' ? value.bind(target) : value;
			} });
			await drive(recipe.exclusive(async () => {}));
			await vi.advanceTimersByTimeAsync(50);
			expect(recipe.holdingIdle).toBe(false);
			const before = page.busy.count;
			const late = page.tab.client.capture(row('shot:ordinary-c', 3));
			await vi.advanceTimersByTimeAsync(50);
			expect(page.busy.count, 'the history owner was refused').toBeGreaterThan(before);
			await expect(drive(recipe.ordinaryLibraryEffect(() => {}))).rejects.toThrow('Another tab');
			seat.core = real; // stored: the core holds it no longer
			await drive(recipe.exclusive(async () => {}));
			await until(() => recipe.holdingIdle);
			expect(await drive(late), 'the refused row lands once the capture is stored').toBe('written');
		} finally { app.dispose(); }
	} finally { await page.close(); }
});

/** #1063 review 5: the app owner goes when the recipe boot fails (an older
 * facade tab still holds its admission), and once a torn-down app's input
 * has stopped, so no tab is kept out by one that no longer runs it. */
test('the recipe app owner is let go when its boot fails and when the app is torn down', async () => {
	const page = await stage2Page(DONE);
	await preloadBoot();
	try {
		expect((await page.layout()).elsewhere).toBe(false);
		expect(page.owns()).toBe(true);
		const { createBootedApp } = await import('./app-boot.svelte.js');
		const facade = holdLock(page, 'facade-tab', 'shared');
		await expect(drive(createBootedApp(null))).rejects.toThrow('Another local writer');
		expect(page.owns(), 'a failed boot lets it go').toBe(false);
		facade();
		const app = await drive(createBootedApp(null));
		expect(page.owns(), 'owned again by the booted app').toBe(true);
		app.dispose();
		await until(() => !page.owns());
		expect(page.owns(), 'let go once its input has stopped').toBe(false);
	} finally { await page.close(); }
});

/** 1c: one recipe tab per origin. A second one takes no admission, runs no
 * recovery, builds no app and shows that Crema is open in another tab. */
test('a second recipe tab shows that Crema is open elsewhere and writes nothing', async () => {
	const page = await stage2Page(DONE);
	await preloadBoot();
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

/** #1059: the marker is missing (a failed localStorage rewrite) but the
 * done-record says stage 2, while another tab owns the recipe app. The
 * layout resolves ownership first: no recovery of the owner's backlog, no
 * ordinary admission that would fence its leases. */
test('a page with no marker but a done-record checks ownership before recovery or admission', async () => {
	const page = await stage2Page(null);
	doneRecord.text = DONE;
	await preloadBoot();
	const leave = page.otherOwner();
	try {
		const recovery = await import('#lib/history/recipe-boot.js');
		const recover = vi.spyOn(recovery, 'recoverRecipeCaptureAtBoot');
		expect(await page.layout()).toEqual({ coreError: null, admission: 'recipes', elsewhere: true });
		expect(recover).not.toHaveBeenCalled();
		expect(page.shared(), 'no ordinary admission').toBe(false);
	} finally {
		leave();
		await page.close();
	}
});

/** #1059: a page that predicted an ordinary boot (no marker, no
 * done-record) and whose recovery finds stage 2 anyway, while another tab
 * owns the recipe app: that owner delivers its own backlog. This page
 * delivers none of it and takes no ordinary admission. */
test('a recovery that finds stage 2 on a predicted ordinary page leaves the owner\'s backlog to the owner', async () => {
	const page = await stage2Page(null);
	await preloadBoot();
	const item = { tab: 'recipe:example', seq: 1, atMs: 1, capture: { checkpoint: { stamp: { lineage: 'example' } } } } as never;
	await drive(recipeJournal.save(item));
	const leave = page.otherOwner();
	try {
		const { RecipeCaptureCoordinator: Coordinator } = await import('#lib/history/recipe-capture.js');
		const lease = vi.spyOn(Coordinator.prototype, 'exclusive');
		expect(await page.layout()).toEqual({ coreError: null, admission: 'ordinary', elsewhere: true });
		expect(lease, 'no lease taken to deliver the owner\'s backlog').not.toHaveBeenCalled();
		expect(await drive(recipeJournal.read()), 'the owner\'s item is where it was').not.toBeNull();
		expect(page.shared(), 'no ordinary admission').toBe(false);
	} finally {
		leave();
		await drive(recipeJournal.retire(item));
		await page.close();
	}
});

/** #1059: a predicted ordinary page that finds stage 2 only at its boot
 * (a flip another tab finished) while another tab owns the recipe app lets
 * its ordinary admission go: held for the page's life it would fence the
 * owner's leases. */
test('a boot refused as open elsewhere lets its ordinary admission go', async () => {
	const page = await stage2Page(null);
	await preloadBoot();
	try {
		expect(await page.layout()).toEqual({ coreError: null, admission: 'ordinary', elsewhere: false });
		expect(page.shared()).toBe(true);
		const leave = page.otherOwner();
		try {
			const { createBootedApp } = await import('./app-boot.svelte.js');
			const { OpenElsewhereError } = await import('./boot-admission.js');
			await expect(drive(createBootedApp(null))).rejects.toBeInstanceOf(OpenElsewhereError);
			await until(() => !page.shared());
			expect(page.shared(), 'the owner\'s leases are not fenced').toBe(false);
		} finally { leave(); }
	} finally { await page.close(); }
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
