/**
 * Recipes only the recipe boot's runner brews (a machine step, a tea, mixed
 * steps; Android #1066) on web: Brew's selection takes them, its pickers
 * list them with their steps (never a bare "Steps"), and the foot's one
 * Start arms one and starts its machine first step through the core's gate
 * (R9). The facade's guided brew can't run them, so there they aren't
 * offered. Its own file: the local recipe session is one per module load.
 */
import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { flushSync } from 'svelte';
import { BrewMode } from '#lib/core/crema-core.js';
import type { CremaCore } from '#lib/core/index.js';
import { recipeJournal } from '#lib/history-db/recipe-capture.js';
import { Env, openTab } from '#lib/history-db/test-kit.js';
import { freshStorage } from '#lib/history/idb-test-kit.js';
import { freshFile, memoryDetails, memoryDisk } from '#lib/history-source/sqlite-kit.js';
import { RECIPE_FIXTURE, drive, explicitTicks, journalFile } from '#lib/state/local-recipe-kit.js';

const { bootHistoryDb } = vi.hoisted(() => ({ bootHistoryDb: vi.fn() }));
vi.mock('#lib/history-db/start.js', async (importOriginal) => ({
	...(await importOriginal<typeof import('#lib/history-db/start.js')>()),
	bootHistoryDb,
	stagedBootActive: () => false
}));

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

/** A machine-first recipe of mixed steps, no method: one only the runner brews. */
const DOC = { ...RECIPE_FIXTURE, id: 'recipe:example-americano', name: 'Example Americano', steps: [RECIPE_FIXTURE.steps[1]] };

test('a machine-step recipe is picked, listed and started with one Start through the core', async () => {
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

	const { getProfileStore } = await import('#lib/profiles/index.js');
	const { blankProfile } = await import('#lib/profiles/model.js');
	const profiles = getProfileStore();
	await drive(profiles.ensureLoaded());
	profiles.save({ ...blankProfile(), id: 'profile:example', name: 'Example', dose: 18, yieldOut: 36 });
	const { getRecipeStore } = await import('./recipes.svelte');
	expect(getRecipeStore().putDoc(DOC)).toBe(true);

	const { createBootedApp, appBoot } = await import('#lib/state/app-boot.svelte.js');
	const apps = await import('#lib/state/app.svelte.js');
	const app = await drive(
		createBootedApp(null, { enabled: true, history: () => bootHistoryDb(), recipes: apps.createLocalRecipeApp, facade: apps.createCremaApp })
	);
	explicitTicks(app);
	expect(appBoot.kind).toBe('recipes');
	const { RecipeRun, docPickerRow, docRecipeLine } = await import('./recipe-run.svelte');
	const { getBrewSelectionStore } = await import('./selection.svelte');
	const selection = getBrewSelectionStore();
	const core = (app as unknown as { core: CremaCore }).core;
	const outs: unknown[] = [];
	const seam = app as unknown as { applyCoreOutput: (o: unknown, ...rest: unknown[]) => void };
	const apply = seam.applyCoreOutput.bind(app);
	vi.spyOn(seam, 'applyCoreOutput').mockImplementation((o, ...rest) => { outs.push(o); return apply(o, ...rest); });
	let run!: InstanceType<typeof RecipeRun>;
	const stop = $effect.root(() => {
		run = new RecipeRun({ app: () => app, weighScaleConnected: () => false, recipeId: () => selection.runnerRecipe?.id ?? null });
	});
	try {
		// Listed, with its steps for a line: no method, and never "Steps".
		const doc = selection.runnableDocRecipes.find((r) => r.id === DOC.id)!;
		expect(doc).toEqual({ id: DOC.id, name: 'Example Americano', method: null });
		expect(docRecipeLine(doc)).not.toBe('');
		expect(docRecipeLine(doc)).not.toContain('Steps');
		// As Brew's pickers draw it: a cup's mark, its steps for a line.
		expect(docPickerRow(doc)).toMatchObject({ id: DOC.id, name: 'Example Americano', method: 'espresso', line: docRecipeLine(doc) });

		// Picked: Brew turns to Manual with it as the runner's recipe.
		selection.pickRecipe(DOC.id);
		flushSync();
		expect(selection.mode).toBe(BrewMode.Manual);
		expect(selection.recipe).toBeNull();
		expect(selection.runnerRecipe).toEqual(doc);
		expect(run.foot).toBe('arm');

		// One Start: armed, and its Shot started by the core.
		await drive(core.onNotification('De1State', new Uint8Array([2, 0]), performance.now()));
		outs.length = 0;
		expect(await drive(run.armAndStart(DOC.id))).toBe(true);
		const events = outs.flatMap((o) => (o as { events?: { type: string }[] }).events ?? []);
		expect(events.map((e) => e.type)).toContain('ShotStartProgress');
		expect(run.current?.id).toBe('s_shot0001');

		// The facade can't run it: not offered, not live.
		appBoot.kind = 'facade';
		flushSync();
		expect(selection.runnableDocRecipes).toEqual([]);
		expect(selection.mode).toBe(BrewMode.Espresso);
		appBoot.kind = 'recipes';
	} finally {
		stop();
		app.dispose?.();
	}
});
