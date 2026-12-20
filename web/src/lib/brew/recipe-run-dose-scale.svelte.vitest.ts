/**
 * A hand brew on the dose scale (#877) on the real local recipe app: only
 * Start starts it, its steps end on that scale and never on the brew scale,
 * and the core says when the scale drops and when it is back.
 */
import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { flushSync } from 'svelte';
import { DeviceRole, RunActionKind, RunPhase, RunScaleNoteKind } from '#lib/core/crema-core.js';
import type { CremaCore } from '#lib/core/index.js';
import { recipeJournal } from '#lib/history-db/recipe-capture.js';
import { Env, openTab } from '#lib/history-db/test-kit.js';
import { freshStorage } from '#lib/history/idb-test-kit.js';
import { freshFile, memoryDetails, memoryDisk } from '#lib/history-source/sqlite-kit.js';
import { advance, bookoo, drive, explicitTicks, journalFile } from '#lib/state/local-recipe-kit.js';
import { getRecipeStore } from './recipes.svelte';

const { bootHistoryDb } = vi.hoisted(() => ({ bootHistoryDb: vi.fn() }));
vi.mock('#lib/history-db/start.js', async (importOriginal) => ({
	...(await importOriginal<typeof import('#lib/history-db/start.js')>()),
	bootHistoryDb,
	stagedBootActive: () => false
}));

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

const pour = (id: string, g: number) => ({ id, kind: 'pour', target: { mode: 'total', g } });
const RECIPE = {
	v: 1,
	id: 'recipe:example-dose',
	name: 'Example pour-over',
	weighOn: 'doseScale',
	steps: [pour('s_pour0001', 50), pour('s_pour0002', 150)],
	createdAt: 1,
	updatedAt: 1
};

test('a recipe on the dose scale starts only on Start and follows that scale alone', async () => {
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
	const { RecipeRun, recipeWeighsOn } = await import('./recipe-run.svelte');
	expect(getRecipeStore().putDoc(RECIPE)).toBe(true);
	expect(recipeWeighsOn(RECIPE.id)).toBe(DeviceRole.DoseScale);
	expect(recipeWeighsOn('builtin:kasuya-4-6')).toBe(DeviceRole.CupScale);

	/** One scale reads `g` for half a second. */
	const weigh = async (source: 'ScaleWeight' | 'DoseScaleWeight', g: number) => {
		for (let i = 0; i < 5; i++) await drive(core.onNotification(source, bookoo(g), await advance(100)));
		flushSync();
	};
	const arm = vi.spyOn(app, 'armLocalRecipe');
	let run!: InstanceType<typeof RecipeRun>;
	const stop = $effect.root(() => {
		run = new RecipeRun({ app: () => app, scaleConnected: () => true, recipeId: () => RECIPE.id });
	});
	try {
		expect(await drive(core.connectScale('BOOKOO_SC', []))).toBeTruthy();
		expect(await drive(core.connectDoseScale('BOOKOO_SC', []))).toBeTruthy();
		await drive(run.arm(RECIPE.id));
		expect(arm.mock.calls[0][1]).toMatchObject({ cup: { scales: [DeviceRole.DoseScale] } });
		// Beans on the dose scale, then a pour on either: still armed.
		for (const g of [0, 15, 60]) await weigh('DoseScaleWeight', g);
		for (const g of [0, 60]) await weigh('ScaleWeight', g);
		expect(run.phase).toBe(RunPhase.Armed);

		await weigh('DoseScaleWeight', 0);
		await drive(run.act(RunActionKind.Start));
		expect(run.view?.weighsOn).toBe(DeviceRole.DoseScale);
		await weigh('ScaleWeight', 200);
		expect(run.view?.current, "the brew scale's weight ends nothing").toBe('s_pour0001');
		await weigh('DoseScaleWeight', 51);
		expect(run.view?.current).toBe('s_pour0002');
		await weigh('DoseScaleWeight', 96);
		expect(app.state.current.doseScale.weight).toBe(96);
		expect(app.state.current.doseScale.flow).not.toBeNull();

		await drive(core.disconnectDoseScale());
		await drive(core.onTick(await advance(250)));
		expect(run.view?.scaleNote).toMatchObject({ kind: RunScaleNoteKind.Lost, title: 'Dose scale lost at 96 g.' });
		await drive(core.connectDoseScale('BOOKOO_SC', []));
		await weigh('DoseScaleWeight', 100);
		expect(run.view?.scaleNote?.kind).toBe(RunScaleNoteKind.Back);
		await advance(5_000);
		await weigh('DoseScaleWeight', 101);
		expect(run.view?.scaleNote ?? null).toBeNull();
		expect(app.localRecipeStopped).toBe(false);
	} finally {
		stop();
		app.dispose?.();
	}
});
