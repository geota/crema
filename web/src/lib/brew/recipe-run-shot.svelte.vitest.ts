/**
 * A Shot step's profile is frozen at arm (recipes-unified §3.5, R9): the
 * runner passes each Shot step's library profile, by step id, as Android's
 * R12 does; with none, R9's core refuses that step's Start. Its own file: the
 * local recipe session is one per module load.
 */
import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { RunPhase } from '#lib/core/crema-core.js';
import { recipeJournal } from '#lib/history-db/recipe-capture.js';
import { Env, openTab } from '#lib/history-db/test-kit.js';
import { freshStorage } from '#lib/history/idb-test-kit.js';
import { freshFile, memoryDetails, memoryDisk } from '#lib/history-source/sqlite-kit.js';
import { RECIPE_FIXTURE as RECIPE, drive, explicitTicks, journalFile } from '#lib/state/local-recipe-kit.js';

const { bootHistoryDb } = vi.hoisted(() => ({ bootHistoryDb: vi.fn() }));
vi.mock('#lib/history-db/start.js', async (importOriginal) => ({
	...(await importOriginal<typeof import('#lib/history-db/start.js')>()),
	bootHistoryDb,
	stagedBootActive: () => false
}));

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

test('a Shot step arms with its profile frozen from the library, and the core holds it (§3.5)', async () => {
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
	vi.spyOn(getRecipeStore(), 'docJson').mockImplementation((id) => (id === RECIPE.id ? JSON.stringify(RECIPE) : null));

	const { createBootedApp } = await import('#lib/state/app-boot.svelte.js');
	const apps = await import('#lib/state/app.svelte.js');
	const app = await drive(
		createBootedApp(null, { enabled: true, history: () => bootHistoryDb(), recipes: apps.createLocalRecipeApp, facade: apps.createCremaApp })
	);
	explicitTicks(app);
	const { RecipeRun, shotProfiles } = await import('./recipe-run.svelte');
	// A step whose profile isn't in the library gets none.
	expect(Object.keys(shotProfiles(JSON.stringify({ steps: [{ id: 's_x', kind: 'shot', profile: { type: 'profile', id: 'profile:gone' } }] })))).toEqual([]);
	const arm = vi.spyOn(app, 'armLocalRecipe');
	let run!: InstanceType<typeof RecipeRun>;
	const stop = $effect.root(() => {
		run = new RecipeRun({ app: () => app, weighScaleConnected: () => true });
	});
	try {
		expect(await drive(run.arm(RECIPE.id))).toBe(true);
		const frozen = arm.mock.calls[0][3] as Record<string, { id: string; name: string }>;
		expect(Object.keys(frozen)).toEqual(['s_shot0001']);
		expect(frozen.s_shot0001).toMatchObject({ id: 'profile:example', name: 'Example' });
		expect(run.phase).toBe(RunPhase.Armed);
		expect(app.localRecipeStopped).toBe(false);
		// The core holds the frozen body against its step: one that isn't the
		// profile the step names is refused, so the arm carries it.
		await expect(drive(app.armLocalRecipe(JSON.stringify(RECIPE), {}, {}, { s_shot0001: { ...frozen.s_shot0001, id: 'profile:other' } })))
			.rejects.toThrow("A Shot step's profile is not the one it names");
	} finally {
		stop();
		app.dispose?.();
	}
});
