/**
 * A capture failure is no refusal (Codex review of #1057, C): End on an
 * imported recipe whose later step this app doesn't know has no run-only
 * summary, and history refuses such a close. The reason is logged, never shown
 * as an ordinary message; the person is told once, in the core's plain words,
 * that the record couldn't be saved (#1323).
 * Its own file: the local recipe session is one per module load.
 */
import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { RunActionKind, RunPhase } from '#lib/core/crema-core.js';
import { recipeJournal } from '#lib/history-db/recipe-capture.js';
import { Env, openTab } from '#lib/history-db/test-kit.js';
import { freshStorage } from '#lib/history/idb-test-kit.js';
import { freshFile, memoryDetails, memoryDisk } from '#lib/history-source/sqlite-kit.js';
import { drive, explicitTicks, journalFile, saved } from '#lib/state/local-recipe-kit.js';

const { bootHistoryDb } = vi.hoisted(() => ({ bootHistoryDb: vi.fn() }));
vi.mock('#lib/history-db/start.js', async (importOriginal) => ({
	...(await importOriginal<typeof import('#lib/history-db/start.js')>()),
	bootHistoryDb,
	stagedBootActive: () => false
}));

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

const RECIPE = { v: 1, id: 'recipe:imported-shake', name: 'Imported', createdAt: 1, updatedAt: 1, steps: [
	{ id: 's_pour0001', kind: 'instruction', body: 'Pour' },
	{ id: 's_shake001', group: 'hand', kind: 'shake' }
] };

test('an End that history refuses is logged and said once, and stops no recipe input', async () => {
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
		run = new RecipeRun({ app: () => app, scaleConnected: () => false });
	});
	try {
		const core = (app as unknown as { core: import('#lib/core/index.js').CremaCore }).core;
		await drive(core.onNotification('De1State', new Uint8Array([2, 0]), performance.now()));
		expect(await drive(run.arm(RECIPE.id))).toBe(true);
		await drive(run.act(RunActionKind.Start));
		expect(run.phase).toBe(RunPhase.Running);
		const before = toasts().length;
		// The End is answered at once, and no input stops for what becomes of it.
		await drive(run.act(RunActionKind.End));
		expect(app.localRecipeView?.phase).not.toBe(RunPhase.Running);
		await saved(app);
		expect(app.localRecipeStopped).toBe(false);
		expect(toasts().slice(before).map((t) => t.message)).toEqual(['The recipe’s record couldn’t be saved']);
		// History refuses a close with no row of its own: the log says so, and
		// the run is back as history has it.
		const log = app.state.current.eventLog.map((l) => l.text);
		expect(log.some((l) => l.includes('No proven run-only summary'))).toBe(true);
		expect(log.some((l) => l.startsWith('Recipe capture refused: '))).toBe(true);
		expect(app.localRecipeView?.phase).toBe(RunPhase.Running);
	} finally {
		stop();
		app.dispose?.();
	}
});
