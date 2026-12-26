/**
 * PR 1c: the layout decides the boot before it takes any writer admission.
 * The real `+layout.ts` on a stage-2 history takes none, so the recipe app's
 * exclusive lock is available; an ordinary page is admitted at load and holds
 * no lock; a predicted recipe boot that starts without recipes is admitted late.
 */
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { afterEach, beforeEach, describe, expect, it, test, vi } from 'vitest';
import type { OnceName } from '#lib/history-db/protocol.js';
import { RECIPE_CAPTURE_LOCK, recipeInbox, recipeJournal } from '#lib/history-db/recipe-capture.js';
import { NoPrivateFiles } from '#lib/history-db/authority.js';
import { MARKER_KEY, TAB_LOCK_PREFIX } from '#lib/history-db/names.js';
import { Env, openTab, row } from '#lib/history-db/test-kit.js';
import type { RecipeCaptureCoordinator } from '#lib/history/recipe-capture.js';
import type { CremaCore } from '#lib/core/index.js';
import { RunActionKind } from '#lib/core/crema-core.js';
import { freshStorage } from '#lib/history/idb-test-kit.js';
import { freshFile, memoryDetails, memoryDisk } from '#lib/history-source/sqlite-kit.js';
import { blankBean } from '#lib/bean/model.js';
import { HISTORY_WAIT_MS } from './app-boot.svelte.js';
import { APP_OWNER_LOCK, decideBootAdmission } from './boot-admission.js';
import { countRecipeBusy, drive, explicitTicks, journalFile, plantJournal } from './local-recipe-kit.js';

const { bootHistoryDb, doneRecord } = vi.hoisted(() => ({ bootHistoryDb: vi.fn(), doneRecord: { text: null as string | null } }));
vi.mock('#lib/history-db/start.js', async (importOriginal) => ({
	...(await importOriginal<typeof import('#lib/history-db/start.js')>()),
	bootHistoryDb,
	searchHistoryAgain: () => bootHistoryDb(),
	stagedBootActive: () => true
}));
// The OPFS done-record the page reads: none unless a test plants one.
vi.mock('#lib/history-db/authority.js', async (importOriginal) => ({
	...(await importOriginal<typeof import('#lib/history-db/authority.js')>()),
	opfsRecords: () => ({ names: async () => [], doneRecord: async () => doneRecord.text })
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
	const record = (doneRecord: () => Promise<string | null>, names: string[] = []) => ({ doneRecord, names: async () => names });
	const none = record(async () => null);
	const refused = { doneRecord: () => Promise.reject(new NoPrivateFiles('SecurityError')), names: () => Promise.reject(new NoPrivateFiles('SecurityError')) };
	it.each([
		['the recipe boot is switched off', { storage: storage(DONE), records: none, staged: true, enabled: false }],
		['the staged history boot cannot run', { storage: storage(DONE), records: none, staged: false, enabled: true }],
		['no storage', { storage: null, records: none, staged: true, enabled: true }],
		['no marker and no done-record', { storage: storage(null), records: none, staged: true, enabled: true }],
		['no marker and no OPFS', { storage: storage(null), records: null, staged: true, enabled: true }],
		['a flip that has not passed', { storage: storage(PENDING), records: none, staged: true, enabled: true }],
		['an unreadable marker', { storage: storage('{'), records: none, staged: true, enabled: true }],
		// Boots stage 1 (REVIEW-473 B2): no stage 2 to find.
		['there is no private file system', { storage: storage(null), records: refused, staged: true, enabled: true }],
		['the switch is off, whatever the done-record says', { storage: storage(null), records: record(async () => DONE), staged: true, enabled: false }]
	] as const)('is ordinary when %s', async (_, deps) => {
		expect(await decideBootAdmission(deps)).toBe('ordinary');
	});
	it('is the recipe boot when the marker says stage 2 is the truth', async () => {
		expect(await decideBootAdmission({ storage: storage(DONE), records: none, staged: true, enabled: true })).toBe('recipes');
	});
	it('is the recipe boot when the records can’t be read: the history boot finds stage 2, unavailable', async () => {
		const records = record(() => Promise.reject(new DOMException('broken', 'InvalidStateError')));
		expect(await decideBootAdmission({ storage: storage(null), records, staged: true, enabled: true })).toBe('recipes');
	});
	it('is the recipe boot when only a published name says so', async () => {
		expect(await decideBootAdmission({ storage: storage(null), records: record(async () => null, ['.crema-history-at-0-1']), staged: true, enabled: true })).toBe('recipes');
	});
	it('is the recipe boot when the search takes too long: the history may be there', async () => {
		const { resetAppBootForTest } = await import('./app-boot.svelte.js');
		resetAppBootForTest();
		const slow = decideBootAdmission({ storage: storage(null), records: record(() => new Promise(() => {})), staged: true, enabled: true });
		await vi.advanceTimersByTimeAsync(HISTORY_WAIT_MS);
		expect(await slow).toBe('recipes');
		resetAppBootForTest();
	});
	/** #1059: the history boot finds stage 2 from the done-record when the
	 * marker is missing, or scans for the file when the record doesn't
	 * parse; the prediction does the same. */
	it.each([
		['a done-record', DONE],
		['a done-record that does not parse', '{']
	])('is the recipe boot with no marker but %s', async (_, text) => {
		expect(await decideBootAdmission({ storage: storage(null), records: record(async () => text), staged: true, enabled: true })).toBe('recipes');
		expect(await decideBootAdmission({ storage: storage(PENDING), records: record(async () => text), staged: true, enabled: true })).toBe('recipes');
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
		expect(page.owns()).toBe(true);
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

/** #1343: over a lost history Crema starts, with the recovery choices. */
test('over a lost history Crema starts without recipes and shows the recovery choices', { timeout: 60_000 }, async () => {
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
	const other = holdLock(page, 'other-writer', 'shared');
	try {
		const data = await page.layout();
		shell = mount(Layout, { target, props: { data, children } as never });
		await until(() => { flushSync(); return target.querySelector('.route') !== null; }, 10_000);
		expect(target.querySelector('.route'), 'the screens').not.toBeNull();
		expect(target.querySelector('.clf-detail'), 'no failed start').toBeNull();
		const buttons = [...target.querySelectorAll('button')].map((b) => b.textContent?.trim());
		expect(buttons, 'the lost history\'s recovery choices').toContain('Start empty');
	} finally {
		other();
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

/** The switch off (the build today): the facade path exactly as before. On
 * a stage-2 history every page takes ordinary admission at load, recovers
 * first, and the boot selector chooses the facade. */
test('with the recipe boot switched off, a stage-2 page boots the facade as before', async () => {
	const page = await stage2Page(DONE, false);
	try {
		const { RECIPE_BOOT_ENABLED, chooseAppBoot } = await import('./app-boot.svelte.js');
		expect(RECIPE_BOOT_ENABLED).toBe(false);
		expect(await page.layout()).toEqual({ coreError: null, admission: 'ordinary', elsewhere: false });
		expect(page.shared(), 'admitted with no lock').toBe(false);
		expect(page.owns(), 'one tab on this boot too (#1334)').toBe(true);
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
 * admission while nothing is written, lets it go to write and takes it back
 * after. The history owner's writes land around that, none during it; the
 * library's at any time (X70, D). */
test('the recipe app admits the history owner\'s writes while no change is written, and the library\'s always', async () => {
	const page = await stage2Page(DONE);
	try {
		const { app, recipe } = await recipeApp(page);
		const { getBeanStore } = await import('#lib/bean/index.js');
		const library = getBeanStore();
		try {
			expect(page.holds()).toBe(1);
			// The bean store's synchronous write and the history owner's row write.
			library.upsertBean({ ...blankBean('bean:example'), name: 'Example bag', bagSize: 40, remaining: 40 });
			expect(await drive(page.tab.client.capture(row('shot:ordinary-a', 1)))).toBe('written');
			expect(page.busy.count).toBe(0);
			// While a change is written: the library's only.
			const stuck = stickWrites(page);
			expect(await drive(app.armLocalRecipe(RECIPE, {}, {}))).toBeNull();
			await until(() => stuck.asked > 0);
			expect(page.holds(), 'the idle hold is let go to write').toBe(0);
			library.updateBean('bean:example', { notes: 'first' });
			expect(library.getBean('bean:example')?.notes).toBe('first');
			const late = page.tab.client.capture(row('shot:ordinary-b', 2));
			await vi.advanceTimersByTimeAsync(50);
			expect(page.busy.count, 'the history owner was refused').toBeGreaterThan(0);
			// The write fails, and the change waits: still fenced.
			stuck.fail();
			await vi.advanceTimersByTimeAsync(500);
			expect(recipe.holdingIdle, 'not under a backlog').toBe(false);
			library.updateBean('bean:example', { notes: 'second' });
			// Written by the consumer's own next try: all of them go.
			await until(() => recipe.holdingIdle, 5_000);
			expect(library.getBean('bean:example')?.notes).toBe('second');
			expect(await drive(late), 'the refused row lands after').toBe('written');
			library.updateBean('bean:example', { notes: 'third' });
			expect(library.getBean('bean:example')).toMatchObject({ notes: 'third', remaining: 40 });
		} finally { app.dispose(); }
	} finally { await page.close(); }
});

const RECIPE = JSON.stringify({ v: 1, id: 'recipe:example', name: 'Example', createdAt: 1, updatedAt: 1, steps: [
	{ id: 's_hand0001', kind: 'instruction', body: 'Prepare the cup' }, { id: 's_hand0002', kind: 'instruction', body: 'Serve' }
] });

/** The first entry's write waits until `fail`; the ones after go as usual. */
function stickWrites(page: Awaited<ReturnType<typeof stage2Page>>): { asked: number; fail: () => void } {
	const once = page.tab.client.once.bind(page.tab.client);
	const stuck = { asked: 0, fail: () => {} };
	vi.spyOn(page.tab.client, 'once').mockImplementation((async (name: OnceName, arg?: unknown) => {
		if (name === 'recipeEntryTake' && !stuck.asked++) await new Promise((_, reject) => { stuck.fail = () => reject(new Error('store down')); });
		return once(name, arg);
	}) as typeof once);
	return stuck;
}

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
function holdLock(page: Awaited<ReturnType<typeof stage2Page>>, ctx: string, mode: 'shared' | 'exclusive', name = RECIPE_CAPTURE_LOCK): () => void {
	let leave: (() => void) | null = null;
	let over = false;
	void page.env.locks.forCtx(ctx).request(name, { mode }, () => over ? undefined : new Promise<void>((done) => { leave = done; }));
	return () => { over = true; leave?.(); };
}

/** #1063 review 2: the daily history snapshot holds the shared writer lock
 * while it copies the database. Taps and live input don't wait for it (X66);
 * their changes are written once it's done, in order. */
test('a snapshot copy holding the lock delays no tap and no live input, only their saving', async () => {
	const page = await stage2Page(DONE);
	try {
		const { app, core, recipe, Coordinator } = await recipeApp(page);
		try {
			await drive(core.onNotification('De1State', new Uint8Array([2, 0]), performance.now()));
			const copyDone = holdLock(page, `${page.tab.ctx}/w-snapshot`, 'shared');
			const before = performance.now();
			expect(await drive(app.armLocalRecipe(RECIPE, {}, {}))).toBeNull();
			const runId = app.localRecipeView!.runId!;
			expect(await drive(app.localRecipeHandAction({ runId, action: RunActionKind.Start }))).toBeNull();
			await drive(core.onTick(performance.now()));
			expect(await drive(app.localRecipeHandAction({ runId, stepId: 's_hand0001', action: RunActionKind.Next }))).toBeNull();
			expect(app.localRecipeView?.current).toBe('s_hand0002');
			expect(performance.now() - before, 'none waited for the lock').toBeLessThan(100);
			await vi.advanceTimersByTimeAsync(Coordinator.lockWaitMs * 3);
			expect((await recipeInbox.entries()).length).toBe(3);
			expect(app.localRecipeStopped).toBe(false);
			copyDone();
			// At once, not at the next try.
			await until(() => recipe.holdingIdle, 100);
			expect(recipe.holdingIdle).toBe(true);
			expect(await recipeInbox.entries()).toEqual([]);
			expect(await drive(page.tab.client.once('recipeCaptureCheckpoint'))).toMatchObject({ stamp: { revision: 3 } });
		} finally { app.dispose(); }
	} finally { await page.close(); }
});

/** #1063 review 2: an idle hold that meets another writer asks again once
 * that writer has finished, without waiting for a later change. */
test('the idle hold is taken again once a competing writer finishes', async () => {
	const page = await stage2Page(DONE);
	try {
		const { app, recipe, Coordinator } = await recipeApp(page);
		try {
			// Asked for while this page writes, so it is next in line.
			const stuck = stickWrites(page);
			expect(await drive(app.armLocalRecipe(RECIPE, {}, {}))).toBeNull();
			await until(() => stuck.asked > 0);
			const other = holdLock(page, 'other-writer', 'exclusive');
			stuck.fail();
			await vi.advanceTimersByTimeAsync(3_000 + Coordinator.idleRetryMs * 2);
			expect(await recipeInbox.entries(), 'written').toEqual([]);
			expect(recipe.holdingIdle, 'not under another writer').toBe(false);
			other();
			await vi.advanceTimersByTimeAsync(Coordinator.idleRetryMs * 2);
			expect(recipe.holdingIdle, 'taken again by itself').toBe(true);
		} finally { app.dispose(); }
	} finally { await page.close(); }
});

/** #1063 review 4: a change the inbox can't store stays only in this page's
 * memory (the core's queue). The one fence counts it: the history owner's
 * row write, a backup, a restore and an update's reload
 * all wait until it is stored. */
test('a change held only in memory fences the history owner, a restore and a reload', async () => {
	const page = await stage2Page(DONE);
	try {
		const { app, recipe } = await recipeApp(page);
		try {
			const { recipeInbox: inbox, recipeCapturePending, recipeChangesHeld, recipeChangesWaiting } = await import('#lib/history-db/recipe-capture.js');
			const { planNow } = await import('#lib/restore/engine.js');
			const append = vi.spyOn(inbox, 'append').mockRejectedValue(new Error('disk full'));
			expect(await drive(app.armLocalRecipe(RECIPE, {}, {}))).toBeNull();
			await vi.advanceTimersByTimeAsync(50);
			expect(recipe.holdsChanges).toBe(true);
			expect(await inbox.entries()).toEqual([]);
			expect(recipe.holdingIdle).toBe(false);
			const before = page.busy.count;
			const late = page.tab.client.capture(row('shot:ordinary-c', 3));
			await vi.advanceTimersByTimeAsync(50);
			expect(page.busy.count, 'the history owner was refused').toBeGreaterThan(before);
			expect(await drive(recipeCapturePending())).toBe(true);
			expect([recipeChangesHeld(), recipeChangesWaiting()]).toEqual([true, true]);
			await expect(drive(planNow({} as never, 'merge'))).rejects.toThrow('still being saved');
			await expect(drive(planNow({} as never, 'wipe'))).rejects.toThrow('still being saved');
			append.mockRestore();
			await until(() => !recipe.holdsChanges && recipe.holdingIdle, 5_000);
			expect(await drive(late), 'the refused row lands once the change is stored').toBe('written');
			expect(await drive(recipeCapturePending())).toBe(false);
			expect([recipeChangesHeld(), recipeChangesWaiting()]).toEqual([false, false]);
		} finally { app.dispose(); }
	} finally { await page.close(); }
});

/** #1334: the app is this tab's for the page's life. #1343: a writer that
 * doesn't let go leaves the page without recipes, never without Crema. */
test('a tab keeps the app when recipes don’t open and when the app is torn down', async () => {
	const page = await stage2Page(DONE);
	await preloadBoot();
	try {
		expect((await page.layout()).elsewhere).toBe(false);
		expect(page.owns()).toBe(true);
		const { createBootedApp } = await import('./app-boot.svelte.js');
		const { appBoot } = await import('./app-boot.svelte.js');
		const other = holdLock(page, 'other-writer', 'shared');
		const without = await drive(createBootedApp(null, undefined, true));
		expect(appBoot.kind).toBe('facade');
		expect(page.owns(), 'without recipes').toBe(true);
		const { historyOpening } = await import('#lib/history/opening.svelte.js');
		expect(historyOpening().phase).toBe('closed');
		other();
		await until(() => historyOpening().phase === 'open', 20_000);
		expect(historyOpening().phase, 'opened late, by itself').toBe('open');
		expect(appBoot.kind, 'the same app').toBe('facade');
		without.dispose();
		expect(page.owns(), 'after a teardown').toBe(true);
	} finally { await page.close(); }
});

/** #1343: the one wait covers the recipes' own start, which reads two things
 * more. Late, the page has one app, without recipes, and nothing of theirs is held. */
test('a recipe route that isn’t read in time leaves one app, without recipes, whose shots are saved', async () => {
	const page = await stage2Page(DONE);
	await preloadBoot();
	try {
		await page.layout();
		const { createBootedApp, appBoot } = await import('./app-boot.svelte.js');
		const { historyOpening } = await import('#lib/history/opening.svelte.js');
		const once = page.tab.client.once.bind(page.tab.client);
		const asked: OnceName[] = [];
		vi.spyOn(page.tab.client, 'once').mockImplementation(((name: OnceName, arg?: unknown) => {
			asked.push(name);
			return name === 'recipeCaptureCheckpoint' ? new Promise(() => {}) : once(name, arg);
		}) as typeof once);
		const from = performance.now();
		const app = await drive(createBootedApp(null, undefined, true));
		try {
			expect(performance.now() - from).toBeLessThan(HISTORY_WAIT_MS + 1_000);
			expect(appBoot.kind).toBe('facade');
			expect(asked.filter((name) => name === 'reconcileBags'), 'the recovery isn’t done twice').toHaveLength(1);
			expect(historyOpening().phase).toBe('open');
			expect(await drive(page.tab.client.capture(row('shot:ordinary', 3)))).toBe('written');
		} finally { app.dispose(); }
	} finally { await page.close(); }
});

/** #1343: the recipe app holds the writer lock, so its page opens the
 * history again without a second recipe writer. */
test('a history that closes under the recipe app opens again by itself', async () => {
	const page = await stage2Page(DONE);
	await preloadBoot();
	try {
		await page.layout();
		const { createBootedApp, appBoot, bootedRecipeApp } = await import('./app-boot.svelte.js');
		const { getHistoryStore } = await import('#lib/history/store.svelte.js');
		const app = await drive(createBootedApp(null, undefined, true));
		try {
			expect(appBoot.kind).toBe('recipes');
			const recipe = (bootedRecipeApp() as unknown as { localRecipe: RecipeCaptureCoordinator }).localRecipe;
			await until(() => recipe.holdingIdle);
			(getHistoryStore() as unknown as { block(h: 'unavailable', e: string): void }).block('unavailable', 'no answer');
			expect(getHistoryStore().health).toBe('unavailable');
			await until(() => getHistoryStore().health === 'ok', 20_000);
			expect(getHistoryStore().health).toBe('ok');
			expect(recipe.holdingIdle, 'still the one recipe writer').toBe(true);
			expect(await drive(app.armLocalRecipe(RECIPE, {}, {}))).toBeNull();
		} finally { app.dispose(); }
	} finally { await page.close(); }
});

/** #1334: one tab per origin, on every boot. A second one takes no
 * admission, runs no recovery, builds no app and shows that Crema is open in
 * another tab. */
test.each([
	['the recipe boot', DONE, true],
	['an ordinary boot, before the flip', null, true],
	['an ordinary boot, the recipe boot switched off', DONE, false]
] as const)('a second tab shows that Crema is open elsewhere and reads and writes nothing: %s', async (_, marker, recipeBoot) => {
	const page = await stage2Page(marker, recipeBoot);
	await preloadBoot();
	const leave = page.otherOwner();
	try {
		const { HistoryOpening } = await import('#lib/history/opening.svelte.js');
		const recover = vi.spyOn(HistoryOpening.prototype, 'try');
		const sync = JSON.stringify({ username: 'placeholder-user', password: 'placeholder-secret' });
		localStorage.setItem('crema.beans.sync.v1', sync);
		expect(await page.layout()).toMatchObject({ coreError: null, elsewhere: true });
		expect(recover).not.toHaveBeenCalled();
		expect(localStorage.getItem('crema.beans.sync.v1'), 'left to the tab that has the app').toBe(sync);
		expect(page.shared()).toBe(false);
		const { getBeanLibraryStoreForRecovery } = await import('#lib/bean/store.svelte.js');
		expect(() => getBeanLibraryStoreForRecovery().upsertBean({ ...blankBean('bean:example'), name: 'Example bag', bagSize: 40, remaining: 40 })).toThrow('admission required');
		expect(page.holds()).toBe(0);
	} finally {
		leave();
		await page.close();
	}
});

/** #1334: a reload starts while the page it replaces still has the lock. */
test('a page waits a moment for the lock, and boots once it is let go', async () => {
	const page = await stage2Page(null);
	await preloadBoot();
	const leave = page.otherOwner();
	setTimeout(leave, 1_000);
	try {
		expect(await page.layout()).toMatchObject({ coreError: null, elsewhere: false });
		expect(page.owns()).toBe(true);
		await vi.advanceTimersByTimeAsync(10_000);
		expect(page.owns(), 'past the wait').toBe(true);
	} finally { await page.close(); }
});

/** #1334: v0.13.0 and before take no app lock, but hold one for their history. */
test('an older build\'s open tab keeps this one out, and it lets the app go', async () => {
	const page = await stage2Page(null);
	await preloadBoot();
	const old = holdLock(page, 'old-tab', 'exclusive', `${TAB_LOCK_PREFIX}old`);
	try {
		expect(await page.layout()).toMatchObject({ coreError: null, elsewhere: true });
		await until(() => !page.owns(), 100);
		expect(page.owns(), 'or the older tab could not reload into this build').toBe(false);
		expect(page.shared(), 'nothing taken').toBe(false);
	} finally {
		old();
		await page.close();
	}
});

test('an older build\'s page that this one replaces is waited for', async () => {
	const page = await stage2Page(null);
	await preloadBoot();
	setTimeout(holdLock(page, 'old-tab', 'exclusive', `${TAB_LOCK_PREFIX}old`), 1_000);
	try {
		// This page's own history has such a lock too: it doesn't count.
		expect(page.env.locks.held.filter((h) => h.name.startsWith(TAB_LOCK_PREFIX))).toHaveLength(2);
		expect(await page.layout()).toMatchObject({ coreError: null, elsewhere: false });
		expect(page.owns()).toBe(true);
	} finally { await page.close(); }
});

/** #1334: a sign-in leaves for another site and comes back as a new page. */
test('a page kept for the Back button lets the app go, and starts over when shown again', async () => {
	const page = await stage2Page(null);
	try {
		const { takeAppOwner, letAppGoWhenKept } = await import('./boot-admission.js');
		const reload = vi.fn();
		letAppGoWhenKept(reload);
		await drive(takeAppOwner());
		const event = (type: string, persisted: boolean) => window.dispatchEvent(Object.assign(new Event(type), { persisted }));
		event('pageshow', false);
		expect(page.owns()).toBe(true);
		event('pagehide', true);
		await until(() => !page.owns());
		expect(page.owns()).toBe(false);
		expect(reload).not.toHaveBeenCalled();
		event('pageshow', true);
		expect(reload).toHaveBeenCalledOnce();
	} finally { await page.close(); }
});

/** #1334: it can't tell, and it can run neither history.db nor the recipe app. */
test('a browser with no Web Locks boots', async () => {
	const { takeAppOwner } = await import('./boot-admission.js');
	Object.defineProperty(navigator, 'locks', { configurable: true, value: undefined });
	expect(await takeAppOwner()).toBe(true);
});

/** #1323: a refused change found as the history opens is said. */
test('a recovery tells the person what history refused', async () => {
	const page = await stage2Page(DONE);
	await preloadBoot();
	await drive(plantJournal({ tab: 'recipe:example', seq: 1, atMs: 1, capture: { checkpoint: { stamp: { lineage: 'example' } } } } as never));
	try {
		const { RecipeCaptureCoordinator: Coordinator } = await import('#lib/history/recipe-capture.js');
		vi.spyOn(Coordinator.prototype, 'deliverBacklog').mockImplementation(async function (this: InstanceType<typeof Coordinator>) {
			this.onRefused('Example line');
			return 1;
		});
		const { historyOpening } = await import('#lib/history/opening.svelte.js');
		await drive(historyOpening().try());
		const { getToasts } = await import('#lib/components/shared/toast.svelte.js');
		expect(getToasts().map((t) => t.message)).toEqual(['Example line']);
	} finally {
		await page.close();
	}
});

test('an ordinary layout is admitted at load, and leaves the recipe lock free (#1343)', async () => {
	const page = await stage2Page(null);
	try {
		expect(await page.layout()).toEqual({ coreError: null, admission: 'ordinary', elsewhere: false });
		expect(page.shared()).toBe(false);
		const { assertOrdinaryLibraryWriter } = await import('#lib/history-db/recipe-capture.js');
		expect(() => assertOrdinaryLibraryWriter()).not.toThrow();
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
		expect(page.shared()).toBe(false);
		library.upsertBean(bag);
		expect(library.getBean('bean:example')?.remaining).toBe(40);
		expect(await drive(takeOrdinaryAdmission()), 'taken once').toBeTypeOf('function');
	} finally {
		(await import('./boot-admission.js')).releaseOrdinaryAdmission();
		await page.close();
	}
});
