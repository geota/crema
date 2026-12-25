/**
 * The scale's Next step (recipes-unified §3.11) on the real local recipe app:
 * the core takes the press, and the runner shows and saves what it moved.
 */
import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { ButtonAction, ButtonContext, RunActionKind, ScaleRole } from '#lib/core/crema-core.js';
import type { CremaCore } from '#lib/core/index.js';
import { recipeJournal } from '#lib/history-db/recipe-capture.js';
import { Env, openTab } from '#lib/history-db/test-kit.js';
import { getScaleButtonFeedback } from '#lib/scale/button-feedback.svelte.js';
import { freshStorage } from '#lib/history/idb-test-kit.js';
import { freshFile, memoryDetails, memoryDisk } from '#lib/history-source/sqlite-kit.js';
import { advance, drive, explicitTicks, journalFile } from '#lib/state/local-recipe-kit.js';
import { getRecipeStore } from './recipes.svelte';

const { bootHistoryDb } = vi.hoisted(() => ({ bootHistoryDb: vi.fn() }));
vi.mock('#lib/history-db/start.js', async (importOriginal) => ({
	...(await importOriginal<typeof import('#lib/history-db/start.js')>()),
	bootHistoryDb,
	stagedBootActive: () => false
}));

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

const wait = (id: string) => ({ id, kind: 'wait', durationS: 30, advance: 'manual' });
const RECIPE = {
	v: 1,
	id: 'recipe:example-steam',
	name: 'Example steamed drink',
	steps: [wait('s_wait0001'), { id: 's_steam001', kind: 'steam', target: { mode: 'time', value: 20 } }, wait('s_wait0002')],
	createdAt: 1,
	updatedAt: 1
};

test('a press moves a hand step on, and is refused while the steam waits', async () => {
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

	const { createBootedApp } = await import('#lib/state/app-boot.svelte.js');
	const apps = await import('#lib/state/app.svelte.js');
	const app = await drive(
		createBootedApp(null, { enabled: true, history: () => bootHistoryDb(), recipes: apps.createLocalRecipeApp, facade: apps.createCremaApp })
	);
	explicitTicks(app);
	expect(app.localRecipesEnabled).toBe(true);

	const core = (app as unknown as { core: CremaCore }).core;
	const { RecipeRun } = await import('./recipe-run.svelte');
	expect(getRecipeStore().putDoc(RECIPE)).toBe(true);

	const press = async () => {
		await advance(1_000);
		await drive(core.onNotification('ScaleButton', new Uint8Array([2]), performance.now()));
		for (let i = 0; i < 50; i++) await vi.advanceTimersByTimeAsync(1);
	};
	const fb = getScaleButtonFeedback();
	let run!: InstanceType<typeof RecipeRun>;
	const stop = $effect.root(() => {
		run = new RecipeRun({ app: () => app, scaleConnected: () => true, recipeId: () => RECIPE.id });
	});
	try {
		await drive(core.onNotification('De1State', new Uint8Array([2, 0]), performance.now()));
		await drive(core.connectScale('Skale', []));
		core.setScaleButtons([
			{ model: 'Skale II', role: ScaleRole.Cup, button: 2, long: false, context: ButtonContext.Manual, action: ButtonAction.NextStep }
		]);
		await drive(run.arm(RECIPE.id));
		await drive(run.act(RunActionKind.Start));
		expect(run.view?.current).toBe('s_wait0001');

		await press();
		expect(run.view?.current).toBe('s_steam001');
		expect(fb.pill).toMatchObject({ title: 'Next step', tone: 'done' });
		// Saved by the app's own round, as a tap's change is.
		expect((app as unknown as { localRecipe: { holdsChanges: boolean } }).localRecipe.holdsChanges).toBe(false);

		await press();
		expect(run.view?.current).toBe('s_steam001');
		expect(fb.pill).toMatchObject({ title: 'Press Steam on the machine, or Skip on screen', tone: 'refused' });
		expect(app.localRecipeStopped).toBe(false);
	} finally {
		stop();
		app.dispose?.();
	}
});
