/**
 * Start on a machine step (recipes-unified §3.7, R9, #808) on web: the
 * runner's main button is the step's Start, the core starts its Shot on the
 * step's frozen profile, and the core's StoreSelection is stored. Its own
 * file: the local recipe session is one per module load.
 */
import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { RunActionKind } from '#lib/core/crema-core.js';
import type { CremaCore } from '#lib/core/index.js';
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

test('Start on a Shot step is accepted on the step\'s profile', async () => {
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
	const { RecipeRun } = await import('./recipe-run.svelte');
	const core = (app as unknown as { core: CremaCore }).core;
	const outs: unknown[] = [];
	// The core's outputs as the app applies them (a private seam).
	const seam = app as unknown as { applyCoreOutput: (o: unknown, ...rest: unknown[]) => void };
	const apply = seam.applyCoreOutput.bind(app);
	vi.spyOn(seam, 'applyCoreOutput').mockImplementation((o, ...rest) => { outs.push(o); return apply(o, ...rest); });
	let run!: InstanceType<typeof RecipeRun>;
	const stop = $effect.root(() => {
		run = new RecipeRun({ app: () => app, weighScaleConnected: () => false });
	});
	try {
		await drive(core.onNotification('De1State', new Uint8Array([2, 0]), performance.now()));
		const toasts = (await import('#lib/components/shared/toast.svelte.js')).getToasts;
		const onShot = async () => {
			await drive(run.act(RunActionKind.Start));
			await drive(run.act(RunActionKind.Next));
			expect(run.current?.id).toBe('s_shot0001');
			expect(run.foot).toBe('startMachine');
		};

		// Armed with no frozen profile: the core refuses the Start, which
		// changes nothing and doesn't stop recipe input.
		await drive(app.armLocalRecipe(JSON.stringify(RECIPE), { cup: { scales: [] } }, {}, {}));
		await onShot();
		expect(await drive(run.startMachine())).toBe(false);
		expect(toasts().at(-1)?.message).toBe("This shot's profile wasn't saved with the recipe · Arm it again");
		expect(app.localRecipeStopped).toBe(false);
		expect(run.current?.id).toBe('s_shot0001');
		// A paused run takes no Start (the shell's half; the core checks too).
		await drive(run.act(RunActionKind.Pause));
		expect(await drive(run.startMachine())).toBe(false);
		expect(toasts().at(-1)?.message).toBe('Not on this step');
		await drive(run.act(RunActionKind.Resume));
		await drive(run.act(RunActionKind.End));

		// Armed through the runner, the step's profile frozen: Start is
		// accepted on it, and the core's StoreSelection is stored.
		profiles.setActive(null);
		expect(await drive(run.arm(RECIPE.id))).toBe(true);
		await onShot();
		outs.length = 0;
		expect(await drive(run.startMachine())).toBe(true);
		const events = outs.flatMap((o) => (o as { events?: { type: string; content?: { stored?: { activeProfileId?: string } } }[] }).events ?? []);
		expect(events.map((e) => e.type)).toContain('ShotStartProgress');
		expect(events.find((e) => e.type === 'StoreSelection')?.content?.stored?.activeProfileId).toBe('profile:example');
		expect(profiles.activeId).toBe('profile:example');
		// A shot is starting: the core refuses a second Start, and that is
		// only a message.
		expect(await drive(run.startMachine())).toBe(false);
		expect(toasts().at(-1)?.message).toBe('A shot is already starting');
		expect(app.localRecipeStopped).toBe(false);
		// The DE1 steaming: the core's own words.
		await drive(core.onNotification('De1State', new Uint8Array([5, 5]), performance.now()));
		expect(await drive(run.startMachine())).toBe(false);
		expect(toasts().at(-1)?.message).toBe('Finish steaming first');
		expect(app.localRecipeStopped).toBe(false);
	} finally {
		stop();
		app.dispose?.();
	}
});
