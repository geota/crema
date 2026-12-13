/**
 * A recipe picked to make now is armed (the pre-flip check, #1060's
 * screens; recipes-unified §5.1 Make it now, §5.2 "a recipe row arms it"):
 * one pick and Brew shows the cup's steps with Start now, not a second
 * "Start brew". The core's gate still decides: while a cup is being made
 * the pick is refused with what to finish, and nothing is queued.
 */
import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { flushSync } from 'svelte';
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

test('Make it now arms the recipe once; while a cup is made the pick is refused', async () => {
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

	const { createBootedApp, appBoot, bootedRecipeView } = await import('#lib/state/app-boot.svelte.js');
	const apps = await import('#lib/state/app.svelte.js');
	// The switch is off in the build; this drives the recipe boot it gates.
	const app = await drive(
		createBootedApp(null, { enabled: true, history: () => bootHistoryDb(), recipes: apps.createLocalRecipeApp, facade: apps.createCremaApp })
	);
	explicitTicks(app);
	expect(appBoot.kind).toBe('recipes');
	expect(app.localRecipesEnabled).toBe(true);

	const { RecipeRun } = await import('./recipe-run.svelte');
	const { makeRecipeNow, takePendingArm } = await import('./pick-gate');
	const { getBrewSelectionStore } = await import('./selection.svelte');
	const { toast } = await import('#lib/components/shared/toast.svelte.js');
	const selection = getBrewSelectionStore();
	let run!: InstanceType<typeof RecipeRun>;
	const stop = $effect.root(() => {
		run = new RecipeRun({ app: () => app, weighScaleConnected: () => true });
	});
	const pending = () => takePendingArm({ live: run.live, busy: run.busy, armed: run.view });
	try {
		const id = 'builtin:kasuya-4-6';
		expect(makeRecipeNow(id)).toBe(true);
		expect(selection.recipe?.id).toBe(id);
		// Brew takes it once and arms it: the next tap is Start now.
		expect(pending()).toBe(id);
		expect(pending()).toBeNull();
		expect(await drive(run.arm(id))).toBe(true);
		flushSync();
		expect(run.phase).toBe(RunPhase.Armed);
		// The same recipe, already the armed cup, isn't armed again.
		expect(makeRecipeNow(id)).toBe(true);
		expect(pending()).toBeNull();

		await drive(run.act(RunActionKind.Start));
		expect(run.live).toBe(true);
		// A cup in the making: refused with what to finish, nothing queued.
		const info = vi.spyOn(toast, 'info');
		expect(makeRecipeNow(id)).toBe(false);
		expect(info).toHaveBeenCalledWith('Finish the current brew first');
		expect(selection.armRequest).toBeNull();
	} finally {
		stop();
		app.dispose?.();
	}
});
