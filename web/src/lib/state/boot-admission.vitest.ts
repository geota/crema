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
import { Env, openTab } from '#lib/history-db/test-kit.js';
import { freshStorage } from '#lib/history/idb-test-kit.js';
import { freshFile, memoryDetails, memoryDisk } from '#lib/history-source/sqlite-kit.js';
import { blankBean } from '#lib/bean/model.js';
import { decideBootAdmission } from './boot-admission.js';
import { drive, journalFile } from './local-recipe-kit.js';

const { bootHistoryDb } = vi.hoisted(() => ({ bootHistoryDb: vi.fn() }));
vi.mock('#lib/history-db/start.js', async (importOriginal) => ({
	...(await importOriginal<typeof import('#lib/history-db/start.js')>()),
	bootHistoryDb,
	stagedBootActive: () => true
}));

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

const DONE = JSON.stringify({ state: 'done', generation: 0, poolGeneration: 0, at: 1 });
const PENDING = JSON.stringify({ state: 'pending', failures: 1, nextTryAt: 0, lastError: null, rebuildIndex: false });

describe('the boot admission decision', () => {
	const storage = (marker: string | null) => ({ getItem: () => marker, setItem: () => {}, removeItem: () => {} });
	it.each([
		['the staged history boot cannot run', { storage: storage(DONE), staged: false }],
		['no storage', { storage: null, staged: true }],
		['no marker', { storage: storage(null), staged: true }],
		['a flip that has not passed', { storage: storage(PENDING), staged: true }],
		['an unreadable marker', { storage: storage('{'), staged: true }]
	] as const)('is ordinary when %s', (_, deps) => {
		expect(decideBootAdmission(deps)).toBe('ordinary');
	});
	it('is the recipe boot when the marker says stage 2 is the truth', () => {
		expect(decideBootAdmission({ storage: storage(DONE), staged: true })).toBe('recipes');
	});
});

/** A stage-2 history owner in this tab, and a fresh module graph. */
async function stage2Page(marker: string | null) {
	vi.resetModules();
	(await import('#lib/wasm/de1_wasm.js')).initSync({ module: readFileSync(path.resolve('src/lib/wasm/de1_wasm_bg.wasm')) });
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
	freshStorage({ stage2: async () => ({ client: tab.client, details: memoryDetails(), storage: localStorage }) });
	bootHistoryDb.mockResolvedValue({ client: tab.client, choice: { stage: 2, target, expect: expectFile } });
	if (marker === null) localStorage.removeItem(MARKER_KEY);
	else localStorage.setItem(MARKER_KEY, marker);
	const holds = () => env.locks.held.filter((h) => h.name === RECIPE_CAPTURE_LOCK && h.mode === 'shared' && h.ctx === tab.ctx).length;
	const shared = () => holds() > 0;
	const layout = async () => {
		const mod = await drive(import('../../routes/+layout.ts'));
		return (mod.load as unknown as () => { coreError: string | null; admission: string })();
	};
	return { tab, shared, holds, layout, close: async () => { await drive(tab.client.stop()); tab.close(); } };
}

test('the real layout on a stage-2 history takes no admission, and the recipe app boots', async () => {
	const page = await stage2Page(DONE);
	try {
		expect(await page.layout()).toEqual({ coreError: null, admission: 'recipes' });
		expect(page.shared(), 'no ordinary admission held').toBe(false);
		const { createLocalRecipeApp } = await import('./app.svelte.js');
		const app = await drive(createLocalRecipeApp(null));
		try {
			expect(app.localRecipeView).toBeNull();
		} finally { app.dispose(); }
	} finally { await page.close(); }
});

test('an ordinary layout holds admission for the page\'s life, so the recipe lease is never available', async () => {
	const page = await stage2Page(null);
	try {
		expect(await page.layout()).toEqual({ coreError: null, admission: 'ordinary' });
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
		expect(await page.layout()).toEqual({ coreError: null, admission: 'recipes' });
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
