/**
 * A recipe shot whose charge was worked out, but not written, when its page
 * died (#1343): the next page starts without the history, and the history
 * opens late. The shot lands with what it takes, or, its bag deleted
 * meanwhile, takes from none; nothing gets stuck. With the history lost and
 * recovered in between, it lands as an ordinary shot, and recipes may return.
 * On the real core and store.
 */
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { vi } from 'vitest';
vi.hoisted(() => vi.stubEnv('VITE_RECIPE_BOOT', '1'));
const { bootHistoryDb } = vi.hoisted(() => ({ bootHistoryDb: vi.fn() }));
vi.mock('#lib/history-db/start.js', async (importOriginal) => ({
	...(await importOriginal<typeof import('#lib/history-db/start.js')>()),
	bootHistoryDb,
	stagedBootActive: () => false
}));

import { afterEach, beforeEach, expect, test } from 'vitest';
import { RunActionKind } from '#lib/core/crema-core.js';
import type { CremaCore } from '#lib/core/index.js';
import type { OnceName } from '#lib/history-db/protocol.js';
import { recipeInbox, recipeJournal, type CaptureCommit } from '#lib/history-db/recipe-capture.js';
import { Env, openTab } from '#lib/history-db/test-kit.js';
import { freshStorage } from '#lib/history/idb-test-kit.js';
import { freshFile, memoryDetails, memoryDisk } from '#lib/history-source/sqlite-kit.js';
import { ghcInfoReply } from '#lib/testing/mmr-replies.js';
import { RECIPE_FIXTURE, SAMPLE, drive, explicitTicks, journalFile, saved } from './local-recipe-kit.js';

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

const settle = (ms = 200) => drive(new Promise<void>((r) => setTimeout(r, ms)));
const freshPage = async () => {
	vi.resetModules();
	(await import('#lib/wasm/de1_wasm.js')).initSync({ module: readFileSync(path.resolve('src/lib/wasm/de1_wasm_bg.wasm')) });
	await Promise.all([import('./app.svelte.js'), import('#lib/history/opening.svelte.js')]);
};
/** This page's store: the app's, which only the opener opens. */
const openerStore = async () => {
	(await import('#lib/history/store.svelte.js')).setHistoryStoreDefaultsForTest({
		locks: null, channel: null, visibility: false, estimate: async () => undefined, archiveRoot: null,
		opener: true, stage2: async () => null, waiting: { storage: localStorage, details: memoryDetails() }
	});
};

test.each([
	['the bag is still there', false, false],
	['the bag was deleted meanwhile', true, false],
	['the history was lost, and recovered', false, true]
])('a recipe shot left by a killed page lands when the history opens late: %s', { timeout: 60_000 }, async (_, gone, lost) => {
	await freshPage();
	journalFile();
	const disk = memoryDisk();
	const env = new Env({ engine: (ctx) => disk.engine(ctx), onKill: (ctx) => disk.kill(ctx), recipeJournal: () => recipeJournal.read(), recipeInbox: () => recipeInbox.entries() });
	const file = freshFile();
	await drive(disk.plant(file));
	const expectFile = { role: 'authority' as const, file, generation: 0 };
	const target = { pool: 'db' as const, generation: 0, file, role: 'authority' as const, create: false, journal: 'truncate' as const };
	let tab = openTab(env, { stage: 2, expect: expectFile, target });
	await drive(tab.client.read('writeSeq'));
	Object.defineProperty(navigator, 'locks', { configurable: true, value: env.locks.forCtx(tab.ctx) });
	freshStorage();
	await openerStore();
	bootHistoryDb.mockResolvedValue({ client: tab.client, choice: { stage: 2, target, expect: expectFile } });

	const profiles = (await import('#lib/profiles/index.js')).getProfileStore();
	const { blankProfile } = await import('#lib/profiles/model.js');
	await drive(profiles.ensureLoaded());
	profiles.save({ ...blankProfile(), id: 'profile:example', name: 'Example', dose: 18, yieldOut: 45 });
	profiles.setActive('profile:example');
	const app = await drive((await import('./app.svelte.js')).createLocalRecipeApp(null));
	explicitTicks(app);
	const { core } = app as unknown as { core: CremaCore };
	const { blankBean } = await import('#lib/bean/model.js');
	const first = (await import('#lib/bean/index.js')).getBeanStore();
	for (const id of ['bean:shot', 'bean:other']) first.upsertBean({ ...blankBean(id), name: `Example ${id}`, bagSize: 200, remaining: 200 });
	first.setActiveBean('bean:shot');
	const machine = async (state: number, sub: number) => {
		await drive(core.onNotification('De1State', new Uint8Array([state, sub]), performance.now()));
		await settle();
	};
	(await import('#lib/brew/recipes.svelte.js')).getRecipeStore().putDoc(RECIPE_FIXTURE);
	const { RecipeRun } = await import('#lib/brew/recipe-run.svelte.js');
	try {
		app.state.patch({ de1State: 'ready' });
		await drive(core.onNotification('De1MmrRead', ghcInfoReply(0), performance.now()));
		await machine(2, 0);
		let run!: InstanceType<typeof RecipeRun>;
		const stop = (await import('#lib/testing/effect-root.svelte.js')).effectRoot(() => { run = new RecipeRun({ app: () => app, scaleConnected: () => false, recipeId: () => RECIPE_FIXTURE.id }); });
		try { expect(await drive(run.armAndStart(RECIPE_FIXTURE.id))).toBe(true); }
		finally { stop(); }
		await settle();
		await drive(app.localRecipeHandAction({ runId: app.localRecipeView!.runId!, action: RunActionKind.Next, stepId: 's_setup001' }));
		await saved(app);
		// The history goes: the shot's change is worked out and recorded, never written.
		const once = tab.client.once.bind(tab.client);
		const down = vi.spyOn(tab.client, 'once').mockImplementation((async (name: OnceName, arg?: unknown) => {
			if (name === 'recipeEntryTake' && (arg as CaptureCommit).component_debit) throw new Error('store down');
			return once(name, arg);
		}) as typeof once);
		core.setShotSelections({ bean: { beanId: 'bean:shot', name: 'Example bag' } });
		await machine(4, 5);
		for (let i = 0; i < 48; i++) {
			await vi.advanceTimersByTimeAsync(250);
			await drive(core.onNotification('De1ShotSample', SAMPLE, performance.now()));
		}
		await machine(2, 0);
		await settle(1_000);
		app.dispose();
		await drive(app.recipeStopped);
		down.mockRestore();
		const left = await drive(recipeInbox.entries());
		const frozen = left.find((e) => e.progress && 'commit' in e.progress);
		expect(frozen, 'a charge worked out, not written').toBeDefined();
		const { kind, id: shotId } = JSON.parse(frozen!.core) as { kind: string; id: string };
		expect(kind).toBe('shot');
		expect(JSON.stringify(frozen!.progress), 'from its bag').toContain('bean:shot');

		if (lost) {
			await drive(tab.client.stop());
			tab.close();
			const recovered = { file: freshFile(), generation: 0, role: 'authority' as const };
			await drive(disk.plant(recovered.file));
			tab = openTab(env, { stage: 2, expect: recovered, target: { ...target, file: recovered.file } });
			await drive(tab.client.read('writeSeq'));
			Object.defineProperty(navigator, 'locks', { configurable: true, value: env.locks.forCtx(tab.ctx) });
			bootHistoryDb.mockResolvedValue({ client: tab.client, choice: { stage: 2, target: { ...target, file: recovered.file }, expect: recovered } });
		}
		await freshPage();
		await openerStore();
		const { holdOrdinaryRecipeWriter } = await import('#lib/history-db/recipe-capture.js');
		const { historyOpening } = await import('#lib/history/opening.svelte.js');
		await drive(holdOrdinaryRecipeWriter());
		historyOpening().startWithout();
		const library = (await import('#lib/bean/index.js')).getBeanStore();
		if (gone) library.deleteBean('bean:shot');
		expect(await drive(historyOpening().try())).toBe(true);
		expect(historyOpening().phase).toBe('open');
		expect(historyOpening().recipesReady).toBe(true);
		expect((await import('#lib/history/store.svelte.js')).getHistoryStore().get(shotId), 'shown').toBeDefined();
		expect(await drive(recipeInbox.entries())).toEqual([]);
		const [row] = await drive(tab.client.read<{ rowJson: string }[]>('get', [shotId]));
		expect('run' in (JSON.parse(row.rowJson) as object), 'its recipe run').toBe(!lost);
		expect((JSON.parse(row.rowJson) as { bagDebit?: number | null }).bagDebit ?? 0).toBe(gone ? 0 : 18);
		expect(library.getBean('bean:shot')?.remaining ?? null).toBe(gone ? null : 182);
		expect(library.getBean('bean:other')?.remaining, 'no other bag pays').toBe(200);
	} finally {
		await drive(tab.client.stop());
		tab.close();
	}
});
