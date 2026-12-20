/**
 * Start tapped while a group-head shot still settles (#1187), on the real
 * core and store: the core's refusal is a message, the shot is kept and
 * recipes go on. Its own file: the local recipe session is one per module load.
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
import { recipeJournal } from '#lib/history-db/recipe-capture.js';
import { Env, openTab } from '#lib/history-db/test-kit.js';
import { freshStorage } from '#lib/history/idb-test-kit.js';
import { freshFile, memoryDetails, memoryDisk } from '#lib/history-source/sqlite-kit.js';
import { RECIPE_FIXTURE, SAMPLE, bookoo, drive, explicitTicks, journalFile } from '#lib/state/local-recipe-kit.js';
import { ghcInfoReply } from '#lib/testing/mmr-replies.js';
import { getProfileStore } from '#lib/profiles/index.js';
import { blankProfile } from '#lib/profiles/model.js';
import { getRecipeStore } from '#lib/brew/recipes.svelte.js';
import { RecipeRun } from '#lib/brew/recipe-run.svelte.js';
import { getToasts } from '#lib/components/shared/toast.svelte.js';

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

test('Start while a shot settles is refused with a message, and the shot is kept', async () => {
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

	const profiles = getProfileStore();
	await drive(profiles.ensureLoaded());
	profiles.save({ ...blankProfile(), id: 'profile:example', name: 'Example', dose: 18, yieldOut: 45 });
	const { createBootedApp } = await import('#lib/state/app-boot.svelte.js');
	const apps = await import('#lib/state/app.svelte.js');
	const app = await drive(
		createBootedApp(null, { enabled: true, history: () => bootHistoryDb(), recipes: apps.createLocalRecipeApp, facade: apps.createCremaApp })
	);
	explicitTicks(app);
	const core = (app as unknown as { core: CremaCore }).core;
	getRecipeStore().putDoc(RECIPE_FIXTURE);

	const settle = (ms = 200) => drive(new Promise<void>((r) => setTimeout(r, ms)));
	const machine = async (state: number, sub: number) => {
		await drive(core.onNotification('De1State', new Uint8Array([state, sub]), performance.now()));
		await settle();
	};
	const weigh = (g: number) => drive(core.onNotification('ScaleWeight', bookoo(g), performance.now()));
	/** A 12 s shot at the group head into the cup on the scale, its drips not settled yet. */
	const shoot = async () => {
		await machine(4, 5);
		for (let i = 1; i <= 48; i++) {
			await vi.advanceTimersByTimeAsync(250);
			await drive(core.onNotification('De1ShotSample', SAMPLE, performance.now()));
			await weigh(i / 2);
		}
		await machine(2, 0);
	};
	const settled = async () => {
		for (let i = 0; i < 32; i++) {
			await vi.advanceTimersByTimeAsync(250);
			await weigh(24);
		}
	};
	const kept = async () => {
		await settle(1000);
		return drive(tab.client.read<number>('count', {}));
	};
	const start = async () => {
		let run!: RecipeRun;
		const stop = $effect.root(() => { run = new RecipeRun({ app: () => app, scaleConnected: () => false, recipeId: () => RECIPE_FIXTURE.id }); });
		try { return await drive(run.armAndStart(RECIPE_FIXTURE.id)); }
		finally { stop(); await settle(); }
	};
	try {
		app.state.patch({ de1State: 'ready' });
		await drive(core.onNotification('De1MmrRead', ghcInfoReply(0), performance.now()));
		await drive(core.connectScale('BOOKOO_SC', []));
		await machine(2, 0);

		const before = await kept();
		await shoot();
		expect(await kept()).toBe(before);
		expect(await start()).toBe(false);
		expect(getToasts().some((t) => t.message === 'Finish the current shot first')).toBe(true);
		expect(app.localRecipeStopped).toBe(false);
		await settled();
		expect(await kept()).toBe(before + 1);

		// Nothing else was stopped: Start works now.
		expect(await start()).toBe(true);

		// Back while the DE1 steams is refused the same way.
		const runId = app.localRecipeView!.runId!;
		await drive(app.localRecipeHandAction({ runId, action: RunActionKind.Next, stepId: 's_setup001' }));
		const back = () => drive(app.localRecipeRunnerAction({ runId, action: RunActionKind.Back, stepId: 's_shot0001' }));
		await machine(5, 5);
		expect(await back()).toBe('Finish steaming first');
		expect(app.localRecipeStopped).toBe(false);
		await machine(2, 0);
		expect(await back()).toBeNull();
		expect(app.localRecipeView!.current).toBe('s_setup001');
		await drive(app.localRecipeHandAction({ runId, action: RunActionKind.Next, stepId: 's_setup001' }));

		// And the recipe's own shot is kept.
		await shoot();
		await settled();
		expect(app.localRecipeStopped).toBe(false);
		expect(await kept()).toBe(before + 2);
	} finally {
		app.dispose();
	}
});
