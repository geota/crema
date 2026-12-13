/**
 * An armed run's "Start now" (Codex review of #1057, E): the footer shows it
 * for the first step that runs here, and the core takes it there, past an
 * imported machine step this app skips. Its own file: the local recipe
 * session is one per module load.
 */
import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { RunActionKind, RunPhase } from '#lib/core/crema-core.js';
import { recipeJournal } from '#lib/history-db/recipe-capture.js';
import { Env, openTab } from '#lib/history-db/test-kit.js';
import { freshStorage } from '#lib/history/idb-test-kit.js';
import { freshFile, memoryDetails, memoryDisk } from '#lib/history-source/sqlite-kit.js';
import { drive, explicitTicks, journalFile } from '#lib/state/local-recipe-kit.js';

const { bootHistoryDb } = vi.hoisted(() => ({ bootHistoryDb: vi.fn() }));
vi.mock('#lib/history-db/start.js', async (importOriginal) => ({
	...(await importOriginal<typeof import('#lib/history-db/start.js')>()),
	bootHistoryDb,
	stagedBootActive: () => false
}));

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

const RECIPE = { v: 1, id: 'recipe:imported-flush', name: 'Imported', createdAt: 1, updatedAt: 1, steps: [
	{ id: 's_flush001', group: 'machine', kind: 'flush' },
	{ id: 's_pour0001', kind: 'instruction', body: 'Pour' }
] };

test("an armed run's Start now begins the first step that runs here", async () => {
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

	const { getRecipeStore } = await import('./recipes.svelte');
	vi.spyOn(getRecipeStore(), 'docJson').mockImplementation((id) => (id === RECIPE.id ? JSON.stringify(RECIPE) : null));
	const { createBootedApp } = await import('#lib/state/app-boot.svelte.js');
	const apps = await import('#lib/state/app.svelte.js');
	const app = await drive(
		createBootedApp(null, { enabled: true, history: () => bootHistoryDb(), recipes: apps.createLocalRecipeApp, facade: apps.createCremaApp })
	);
	explicitTicks(app);
	const toasts = (await import('#lib/components/shared/toast.svelte.js')).getToasts;
	const { RecipeRun } = await import('./recipe-run.svelte');
	let run!: InstanceType<typeof RecipeRun>;
	const stop = $effect.root(() => {
		run = new RecipeRun({ app: () => app, weighScaleConnected: () => false });
	});
	try {
		const core = (app as unknown as { core: import('#lib/core/index.js').CremaCore }).core;
		await drive(core.onNotification('De1State', new Uint8Array([2, 0]), performance.now()));
		expect(await drive(run.arm(RECIPE.id))).toBe(true);
		expect(run.phase).toBe(RunPhase.Armed);
		expect(run.foot).toBe('start');
		const before = toasts().length;
		await drive(run.actFoot(run.press));
		expect(toasts().length).toBe(before);
		expect(run.phase).toBe(RunPhase.Running);
		expect(run.current?.id).toBe('s_pour0001');
		expect(app.localRecipeStopped).toBe(false);
	} finally {
		stop();
		app.dispose?.();
	}
});
