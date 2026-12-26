/** The inbox kill scenario, shared by the recipe page and ordinary page
 * boots: each runs in its own test file, so each boots a fresh module graph. */
import { expect, vi, type Mock } from 'vitest';
import { readFileSync } from 'node:fs';
import path from 'node:path';
import type { CremaCore } from '#lib/core/index.js';
import { recipeInbox, recipeJournal } from '#lib/history-db/recipe-capture.js';
import { Env, openTab } from '#lib/history-db/test-kit.js';
import { freshStorage } from '#lib/history/idb-test-kit.js';
import { freshFile, memoryDetails, memoryDisk } from '#lib/history-source/sqlite-kit.js';
import { SAMPLE, advance, drive, explicitTicks, journalFile } from './local-recipe-kit.js';

/** A fresh page: new modules, so a new core, stores and coordinator. Only
 * the OPFS files, localStorage and the history owner's file remain. */
async function page() {
	// A reset registry has an uninitialized core module (vitest.setup.ts).
	(await import('#lib/wasm/de1_wasm.js')).initSync({ module: readFileSync(path.resolve('src/lib/wasm/de1_wasm_bg.wasm')) });
	const { createLocalRecipeApp } = await import('./app.svelte.js');
	const { loadCore } = await import('#lib/core/index.js');
	const { getBeanStore } = await import('#lib/bean/index.js');
	const { getHistoryStore } = await import('#lib/history/store.svelte.js');
	const app = await drive(createLocalRecipeApp(null));
	explicitTicks(app);
	return { app, core: (app as unknown as { core: CremaCore }).core, raw: await drive(loadCore()), library: getBeanStore(), history: getHistoryStore() };
}

/**
 * A can't be written; B and C are pulled through the live ingress behind it,
 * and all three are stored in the inbox, none delivered. The page is killed;
 * `next` boots next and delivers them: the recipe page, or an ordinary page
 * that started without the history, which opens late (#1343).
 */
export async function blockedInboxAfterKill(bootHistoryDb: Mock, next: 'the recipe page' | 'an ordinary page'): Promise<void> {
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
	const { getBeanStore } = await import('#lib/bean/index.js');
	const { blankBean } = await import('#lib/bean/model.js');
	getBeanStore().upsertBean({ ...blankBean('bean:example'), name: 'Example bag', bagSize: 60, remaining: 60 });
	getBeanStore().setActiveBean('bean:example');
	const { getProfileStore } = await import('#lib/profiles/index.js');
	const { blankProfile } = await import('#lib/profiles/model.js');
	await drive(getProfileStore().ensureLoaded());
	getProfileStore().save({ ...blankProfile(), id: 'profile:example', name: 'Example', dose: 18, yieldOut: 36 });
	getProfileStore().setActive('profile:example');

	let first = await page();
	let live = true;
	const pull = async (frame: number) => {
		const sample = SAMPLE.slice();
		sample[17] = frame;
		await drive(first.core.onNotification('De1State', new Uint8Array([4, 5]), await advance(1000)));
		await drive(first.core.onNotification('De1ShotSample', sample, await advance(250)));
		await drive(first.core.onNotification('De1State', new Uint8Array([2, 0]), await advance(11_750)));
	};
	try {
		first.core.setShotSelections({ bean: { beanId: 'bean:example', name: 'Example bag' } });
		await drive(first.core.onNotification('De1State', new Uint8Array([2, 0]), await advance(10)));
		// A can't be written. The live input goes on: B and C reach the core,
		// and all three completions are stored in the inbox, none delivered.
		const save = vi.spyOn(recipeInbox, 'update').mockRejectedValue(new Error('save failed'));
		const ingress = vi.spyOn(first.raw, 'onNotification');
		const log = vi.spyOn(first.app.state, 'log');
		await pull(3);
		await pull(4);
		await pull(5);
		expect(ingress).toHaveBeenCalledTimes(9);
		expect(log.mock.calls.filter(([line]) => line.startsWith('Recipe capture outage')).map(([line]) => line)).toEqual(['Recipe capture outage: save failed']);
		expect(log.mock.calls.some(([line]) => line.includes('input stopped'))).toBe(false);
		ingress.mockRestore();
		log.mockRestore();
		const stored = (await drive(recipeInbox.entries())).map((e) => JSON.parse(e.core) as { kind: string; shot: { id: string } });
		expect(stored.map((e) => e.kind)).toEqual(['unowned', 'unowned', 'unowned']);
		const ids = stored.map((e) => e.shot.id);
		expect(await drive(recipeJournal.read())).toBeNull();
		expect(await drive(tab.client.read<unknown[]>('get', ids))).toEqual([]);
		expect(first.library.getBean('bean:example')?.remaining).toBe(60);

		// Kill the page before any retry; a fresh boot delivers the inbox.
		first.app.dispose();
		live = false;
		await drive(first.app.recipeStopped);
		save.mockRestore();
		// Production's switch: the opener opens the store.
		if (next === 'an ordinary page') vi.stubEnv('VITE_RECIPE_BOOT', '1');
		vi.resetModules();
		let library = first.library;
		if (next === 'the recipe page') {
			first = await page();
			live = true;
			library = first.library;
		} else {
			(await import('#lib/wasm/de1_wasm.js')).initSync({ module: readFileSync(path.resolve('src/lib/wasm/de1_wasm_bg.wasm')) });
			(await import('#lib/history/store.svelte.js')).setHistoryStoreDefaultsForTest({
				locks: null, channel: null, visibility: false, estimate: async () => undefined, archiveRoot: null,
				opener: true, stage2: async () => null, waiting: { storage: localStorage, details: memoryDetails() }
			});
			const { historyOpening } = await import('#lib/history/opening.svelte.js');
			const admission = await import('#lib/history-db/recipe-capture.js');
			await drive(admission.holdOrdinaryRecipeWriter());
			historyOpening().startWithout();
			expect(await drive(admission.recipeCapturePending()), 'the page is there while they wait').toBe(true);
			expect(await drive(historyOpening().try())).toBe(true);
			expect(historyOpening().phase).toBe('open');
			expect(await drive(admission.recipeCapturePending())).toBe(false);
			library = (await import('#lib/bean/index.js')).getBeanStore();
		}
		expect(await drive(recipeInbox.entries())).toEqual([]);
		expect(await drive(recipeJournal.read())).toBeNull();
		const rows = await drive(tab.client.read<{ id: string; rowJson: string }[]>('get', ids));
		expect(rows.map((r) => (JSON.parse(r.rowJson) as { record: { samples: { sample: { frameNumber: number } }[] } }).record.samples[0].sample.frameNumber).sort()).toEqual([3, 4, 5]);
		expect(rows.map((r) => JSON.parse(r.rowJson).bagDebit)).toEqual([18, 18, 18]);
		expect(library.getBean('bean:example')?.remaining).toBe(6);
	} finally {
		if (live) first.app.dispose();
		await drive(tab.client.stop());
		tab.close();
	}
}
