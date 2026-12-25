/**
 * The core's StoreSelection only persists (recipes-unified §3.6, Codex
 * review of #1057): it stores the prepared Shot step's profile key and the
 * recipe key, never activates the profile, so it can't come back to the core
 * as a pick. With a Skip queued behind it the run goes on to the next Shot
 * step on its own profile. Its own file: the local recipe session is one per
 * module load.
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

const shot = (id: string, profile: string) => ({ id, kind: 'shot', profile: { type: 'profile', id: profile, name: profile }, doseG: 18, yieldTarget: { mode: 'grams', value: 36 } });
const RECIPE = { v: 1, id: 'recipe:two-shots', name: 'Two shots', createdAt: 1, updatedAt: 1, steps: [
	{ id: 's_setup001', kind: 'instruction', body: 'Prepare the cups' },
	shot('s_shot0001', 'profile:first'),
	shot('s_shot0002', 'profile:second')
] };

test('StoreSelection stores the keys only, and a Skip queued behind it never ends the run', async () => {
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
	profiles.save({ ...blankProfile(), id: 'profile:first', name: 'First', dose: 18, yieldOut: 36 });
	profiles.save({ ...blankProfile(), id: 'profile:second', name: 'Second', dose: 18, yieldOut: 40 });
	const { getRecipeStore } = await import('./recipes.svelte');
	vi.spyOn(getRecipeStore(), 'docJson').mockImplementation((id) => (id === RECIPE.id ? JSON.stringify(RECIPE) : null));
	const { getBrewSelectionStore } = await import('./selection.svelte');

	const { createBootedApp } = await import('#lib/state/app-boot.svelte.js');
	const apps = await import('#lib/state/app.svelte.js');
	const app = await drive(
		createBootedApp(null, { enabled: true, history: () => bootHistoryDb(), recipes: apps.createLocalRecipeApp, facade: apps.createCremaApp })
	);
	explicitTicks(app);
	// As the app's boot wires it: an activation makes the profile the core's desired one.
	const activated = vi.fn((p: unknown) => void app.setDesiredProfile(p as never));
	profiles.onActivate = activated;
	const { RecipeRun } = await import('./recipe-run.svelte');
	let run!: InstanceType<typeof RecipeRun>;
	const stop = $effect.root(() => {
		run = new RecipeRun({ app: () => app, scaleConnected: () => false });
	});
	try {
		const core = (app as unknown as { core: import('#lib/core/index.js').CremaCore }).core;
		await drive(core.onNotification('De1State', new Uint8Array([2, 0]), performance.now()));
		profiles.setActive(null);
		activated.mockClear();
		expect(await drive(run.arm(RECIPE.id))).toBe(true);
		await drive(run.act(RunActionKind.Start));
		await drive(run.act(RunActionKind.Next));
		expect(run.current?.id).toBe('s_shot0001');
		const runId = run.view!.runId!;

		// The tick prepares the first Shot step (its StoreSelection), and a
		// Skip is queued right behind it; the next tick prepares the second.
		const tick = core.onTick(performance.now());
		const skip = app.localRecipeMachineStepAction({ runId, action: RunActionKind.Skip, stepId: 's_shot0001' });
		await drive(tick);
		expect(await drive(skip)).toBeNull();
		await drive(core.onTick(performance.now()));
		for (let i = 0; i < 50; i++) await vi.advanceTimersByTimeAsync(1);
		await drive(core.onTick(performance.now()));

		// Each StoreSelection stored its keys; none came back as a pick.
		expect(activated).not.toHaveBeenCalled();
		expect(profiles.activeId).toBe('profile:second');
		expect(getBrewSelectionStore().recipeId).toBe(RECIPE.id);
		expect(run.phase).toBe(RunPhase.Running);
		expect(run.current?.id).toBe('s_shot0002');
		expect(app.localRecipeStopped).toBe(false);

		// Ended, the recipe's values come off the profile: Brew reads its own
		// yield again, as the DE1 will pull it (#1396).
		const { getCremaUiState } = await import('#lib/state/ui-state.svelte.js');
		const shown = () => [app.resolvedCup?.yieldG?.value, getCremaUiState().current.stopTargets?.weightConfiguredG];
		const before = shown();

		// Its profile deleted: Brew shows none, never the one before, and the
		// recipe keeps its shot and stop target.
		profiles.delete('profile:second');
		expect(activated).toHaveBeenLastCalledWith(null);
		await drive(core.onTick(performance.now()));
		for (let i = 0; i < 50; i++) await vi.advanceTimersByTimeAsync(1);
		expect({ active: profiles.activeId, phase: run.phase, shown: shown() }).toEqual({ active: null, phase: RunPhase.Running, shown: before });
		await drive(run.act(RunActionKind.End));
		await drive(core.onTick(performance.now()));
		for (let i = 0; i < 50; i++) await vi.advanceTimersByTimeAsync(1);
		expect(run.phase).toBe(RunPhase.Ended);
		expect({ before, after: shown() }).toEqual({ before: [36, 36], after: [40, 40] });
	} finally {
		stop();
		app.dispose?.();
	}
});
