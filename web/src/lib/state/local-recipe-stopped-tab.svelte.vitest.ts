/**
 * Two tabs (#1187): another tab moves this tab's run on. The next shot here is
 * saved as a plain one with its own bag debit, the run is read back from
 * history, and the shots after it are saved as ever. Its own file: the local
 * recipe session is one per module load.
 */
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
import { getBeanStore } from '#lib/bean/index.js';
import { blankBean } from '#lib/bean/model.js';
import { BeanLibraryStore } from '#lib/bean/store.svelte.js';
import { RECIPE_CAPTURE_LOCK, recipeInbox, recipeJournal } from '#lib/history-db/recipe-capture.js';
import { Env, openTab } from '#lib/history-db/test-kit.js';
import { freshStorage } from '#lib/history/idb-test-kit.js';
import { freshFile, memoryDetails, memoryDisk } from '#lib/history-source/sqlite-kit.js';
import { RECIPE_FIXTURE, SAMPLE, drive, explicitTicks, journalFile, saved } from '#lib/state/local-recipe-kit.js';
import { ghcInfoReply } from '#lib/testing/mmr-replies.js';
import { getProfileStore } from '#lib/profiles/index.js';
import { blankProfile } from '#lib/profiles/model.js';
import { getRecipeStore } from '#lib/brew/recipes.svelte.js';
import { RecipeRun } from '#lib/brew/recipe-run.svelte.js';
import { CremaBridge, recipeEntrySessionCaptureJson } from '#lib/wasm/de1_wasm.js';

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

test('the shots of a tab whose recipe another tab moved on are saved, each with its debit', async () => {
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
	getBeanStore().upsertBean({ ...blankBean('bean:example'), name: 'Example bag', bagSize: 60, remaining: 60 });
	getBeanStore().setActiveBean('bean:example');
	const profiles = getProfileStore();
	await drive(profiles.ensureLoaded());
	profiles.save({ ...blankProfile(), id: 'profile:example', name: 'Example', dose: 18, yieldOut: 45 });
	profiles.setActive('profile:example');
	const { createBootedApp } = await import('#lib/state/app-boot.svelte.js');
	const apps = await import('#lib/state/app.svelte.js');
	const app = await drive(
		createBootedApp(null, { enabled: true, history: () => bootHistoryDb(), recipes: apps.createLocalRecipeApp, facade: apps.createCremaApp })
	);
	explicitTicks(app);
	const core = (app as unknown as { core: CremaCore }).core;
	getRecipeStore().putDoc(RECIPE_FIXTURE);

	const settle = (ms = 200) => drive(new Promise<void>((r) => setTimeout(r, ms)));
	/** No input fails for it. */
	const failed: string[] = [];
	const hear = (source: 'De1State' | 'De1ShotSample', bytes: Uint8Array) =>
		drive(core.onNotification(source, bytes, performance.now()).catch((e: Error) => { failed.push(e.message); }));
	const machine = async (state: number, sub: number) => {
		await hear('De1State', new Uint8Array([state, sub]));
		await settle();
	};
	const shoot = async () => {
		await machine(4, 5);
		for (let i = 0; i < 48; i++) {
			await vi.advanceTimersByTimeAsync(250);
			await hear('De1ShotSample', SAMPLE);
		}
		await machine(2, 0);
		await settle(3000);
	};
	const rows = async () => {
		const { rows: all } = await drive(tab.client.read<{ rows: { id: string }[] }>('syncRows', { afterRid: 0, limit: 100 }));
		return (await drive(tab.client.read<{ rowJson: string }[]>('get', all.map((r) => r.id)))).map((r) => JSON.parse(r.rowJson) as { run?: unknown; bagDebit?: number });
	};
	const other = new CremaBridge();
	try {
		app.state.patch({ de1State: 'ready' });
		await drive(core.onNotification('De1MmrRead', ghcInfoReply(0), performance.now()));
		core.setShotSelections({ bean: { beanId: 'bean:example', name: 'Example bag' } });
		await machine(2, 0);
		let run!: RecipeRun;
		const stop = $effect.root(() => { run = new RecipeRun({ app: () => app, scaleConnected: () => false, recipeId: () => RECIPE_FIXTURE.id }); });
		expect(await drive(run.armAndStart(RECIPE_FIXTURE.id))).toBe(true);
		stop();
		await settle();
		await drive(app.localRecipeHandAction({ runId: app.localRecipeView!.runId!, action: RunActionKind.Next, stepId: 's_setup001' }));
		const before = await rows();
		expect(getBeanStore().getBean('bean:example')?.remaining).toBe(60);

		// The other tab gets its turn between two of this tab's messages. It
		// restores the run and moves it on.
		await machine(4, 5);
		await saved(app);
		const at = { monoMs: 0, wallMs: Date.now() };
		const taken = env.locks.forCtx('other-tab').request(RECIPE_CAPTURE_LOCK, { mode: 'exclusive' }, async () => {
			const authority = await tab.client.once('recipeCaptureAuthority');
			other.recipe_open_route_json(JSON.stringify({ authority, checkpoint: await tab.client.once('recipeCaptureCheckpoint'), at }));
			if (!other.recipe_pending_kind()) other.recipe_checkpoint_local_json(JSON.stringify({ at }));
			const commit: unknown = JSON.parse(recipeEntrySessionCaptureJson(other.recipe_head_entry_json(undefined, undefined), JSON.stringify({ marker: null, bags: [], fallbackDoseG: null })));
			expect(await tab.client.once('recipeEntryWrite', commit)).toMatchObject({ state: 'written' });
		});
		await vi.advanceTimersByTimeAsync(50);
		// Its own idle hold goes when it next writes.
		await hear('De1ShotSample', SAMPLE);

		for (let i = 0; i < 48; i++) {
			await vi.advanceTimersByTimeAsync(250);
			await hear('De1ShotSample', SAMPLE);
		}
		await machine(2, 0);
		await settle(3000);
		await drive(taken);
		expect(app.localRecipeStopped).toBe(false);
		const first = await rows();
		expect(first).toHaveLength(before.length + 1);
		expect(getBeanStore().getBean('bean:example')?.remaining).toBe(42);

		expect(app.state.current.eventLog.some((l) => l.text.includes('Recipe route reopened from history'))).toBe(true);
		await shoot();
		const both = await rows();
		expect(both).toHaveLength(before.length + 2);
		expect(both.filter((r) => r.bagDebit === 18)).toHaveLength(2);
		expect(both.filter((r) => !r.run)).toHaveLength(before.length + 1);
		expect(getBeanStore().getBean('bean:example')?.remaining).toBe(24);
		expect(new BeanLibraryStore().getBean('bean:example')?.remaining).toBe(24);
		expect(failed).toEqual([]);
		expect(await drive(recipeInbox.entries())).toEqual([]);
		expect(await drive(recipeJournal.read())).toBeNull();
	} finally {
		other.free();
		app.dispose();
	}
});
