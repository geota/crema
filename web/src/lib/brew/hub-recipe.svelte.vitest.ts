/**
 * A home automation hub's recipe pick (#865), on the real core and store, as
 * Android's `HubRecipePickTest`: it arms, shows the recipe on Brew with an
 * Undo, and starts nothing. Its own file: the local recipe session is one
 * per module load.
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
import { HeadlessSource, RunActionKind, RunPhase, type RecipeRunView } from '#lib/core/crema-core.js';
import type { CremaCore } from '#lib/core/index.js';
import { recipeJournal } from '#lib/history-db/recipe-capture.js';
import { Env, openTab } from '#lib/history-db/test-kit.js';
import { freshStorage } from '#lib/history/idb-test-kit.js';
import { freshFile, memoryDetails, memoryDisk } from '#lib/history-source/sqlite-kit.js';
import { RECIPE_FIXTURE, bookoo, drive, explicitTicks, journalFile } from '#lib/state/local-recipe-kit.js';
import { getProfileStore } from '#lib/profiles/index.js';
import { blankProfile } from '#lib/profiles/model.js';
import { getRecipeStore } from '#lib/brew/recipes.svelte.js';
import { getBrewSelectionStore } from '#lib/brew/selection.svelte.js';
import { armRecipeForHub, armedOver, canUndoHubRecipe, undoHubRecipe } from '#lib/brew/hub-recipe.svelte.js';
import { pickBrewRecipe } from '#lib/brew/load-verdict.js';
import { setGrinderApplySink } from '#lib/grinder/apply.js';

/** A hand step, then a shot. */
const EXAMPLE = { ...RECIPE_FIXTURE, pinRank: 0 };
const OTHER = { ...RECIPE_FIXTURE, id: 'recipe:other', name: 'Other', pinRank: 1 };

/** A shot alone, on another profile than Brew's. */
const SHOT = { ...RECIPE_FIXTURE, id: 'recipe:shot', name: 'Shot', steps: RECIPE_FIXTURE.steps.filter((s) => s.kind === 'shot') };

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

test('a hub arms a recipe, with an Undo that only selects, and starts nothing', async () => {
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
	profiles.save({ ...blankProfile(), id: 'profile:example', name: 'Example', dose: 18, yieldOut: 36 });
	profiles.save({ ...blankProfile(), id: 'profile:other', name: 'Other profile', dose: 18, yieldOut: 40 });
	const { createBootedApp } = await import('#lib/state/app-boot.svelte.js');
	const apps = await import('#lib/state/app.svelte.js');
	const app = await drive(
		createBootedApp(null, { enabled: true, history: () => bootHistoryDb(), recipes: apps.createLocalRecipeApp, facade: apps.createCremaApp })
	);
	explicitTicks(app);
	const core = (app as unknown as { core: CremaCore }).core;
	const recipes = getRecipeStore();
	recipes.putDoc(EXAMPLE);
	recipes.putDoc(OTHER);
	recipes.putDoc(SHOT);
	const selection = getBrewSelectionStore();
	profiles.setActive('profile:example');

	const settle = (ms = 500) => drive(new Promise<void>((r) => setTimeout(r, ms)));
	const view = () => app.localRecipeView;
	const shown = () => [selection.recipeId, profiles.activeId, view()?.runId, view()?.phase];
	const on = () => null;
	const hub = (id: string, refusal: () => string | null = on) => drive(armRecipeForHub(id, refusal));
	const asked: [string, unknown][] = [];
	setGrinderApplySink({ bag: () => {}, recipe: (id, origin) => void asked.push([id, origin]) });
	try {
		app.state.patch({ de1State: 'ready', scaleState: 'ready' });
		await drive(core.connectScale('BOOKOO_SC', []));
		await drive(core.onNotification('De1State', new Uint8Array([2, 0]), performance.now()));
		await settle();
		expect(recipes.hubMenu.map((r) => r.id)).toEqual([EXAMPLE.id, OTHER.id]);
		expect(app.recipeStatus()?.name ?? null).toBeNull();

		// Commands off, or gone off while the arm waited: nothing changes.
		const before = shown();
		expect(await hub(EXAMPLE.id, () => 'Commands are off in Crema')).toBe('Commands are off in Crema');
		expect(await hub('recipe:gone')).toBe("This recipe can't run here.");
		expect(shown()).toEqual(before);

		// Armed, on Brew, and no pour on the scale starts it.
		expect(await hub(EXAMPLE.id)).toBeNull();
		expect(view()).toMatchObject({ recipeId: EXAMPLE.id, phase: RunPhase.Armed, armedBy: HeadlessSource.Mqtt });
		expect(selection.recipeId).toBe(EXAMPLE.id);
		expect(armedOver(view())).toBe('Armed over MQTT');
		expect(app.recipeStatus()?.name).toBe(EXAMPLE.name);
		// Submitted as nobody's pick: the core sets no grinder for it.
		expect(asked).toEqual([[EXAMPLE.id, { kind: 'headless', content: HeadlessSource.Mqtt }]]);
		for (let i = 0; i < 4; i++) {
			await vi.advanceTimersByTimeAsync(250);
			await drive(core.onNotification('ScaleWeight', bookoo(20 + i), performance.now()));
		}
		await settle();
		expect(view()?.phase, 'the pour started nothing').toBe(RunPhase.Armed);

		// Another over it, then Undo: the recipe before it, and nothing armed.
		expect(await hub(OTHER.id)).toBeNull();
		expect(view()?.recipeId).toBe(OTHER.id);
		undoHubRecipe();
		await settle();
		expect(selection.recipeId).toBe(EXAMPLE.id);
		expect(view()?.phase === RunPhase.Armed, 'Undo arms nothing').toBe(false);

		// Its shot's profile was stored once prepared: Undo puts mine back.
		profiles.setActive('profile:other');
		selection.clearRecipe();
		await settle();
		expect(await hub(SHOT.id)).toBeNull();
		await drive(core.onTick(performance.now()));
		await settle();
		expect([selection.recipeId, profiles.activeId]).toEqual([SHOT.id, 'profile:example']);
		undoHubRecipe();
		await settle();
		expect([selection.recipeId, profiles.activeId]).toEqual([null, 'profile:other']);
		expect(canUndoHubRecipe(view())).toBe(false);

		// The same recipe picked here since: that pick stands.
		expect(await hub(SHOT.id)).toBeNull();
		await drive(core.onTick(performance.now()));
		await settle();
		expect(pickBrewRecipe(SHOT.id)).toBe(true);
		await settle();
		const picked = shown();
		expect([picked[0], picked[3]]).toEqual([SHOT.id, RunPhase.Armed]);
		expect(canUndoHubRecipe(view())).toBe(false);
		undoHubRecipe();
		expect(shown()).toEqual(picked);

		// Started: no Undo, and a hub's next pick is refused.
		expect(await hub(OTHER.id)).toBeNull();
		expect(canUndoHubRecipe(view())).toBe(true);
		expect(await drive(app.localRecipeHandAction({ runId: view()!.runId!, action: RunActionKind.Start }))).toBeNull();
		const started = shown();
		expect(started[3]).toBe(RunPhase.Running);
		expect(armedOver(view())).toBeNull();
		undoHubRecipe();
		expect(await hub(EXAMPLE.id)).toBe('Finish the current brew first');
		expect(shown()).toEqual(started);
	} finally {
		setGrinderApplySink(null);
		app.dispose?.();
	}
});

test('the card names where the arm came from only while the recipe is armed', () => {
	const run = (phase: RunPhase, armedBy?: HeadlessSource) => ({ runId: 'run:1', phase, armedBy }) as RecipeRunView;
	expect(armedOver(run(RunPhase.Armed, HeadlessSource.Mqtt))).toBe('Armed over MQTT');
	expect(armedOver(run(RunPhase.Armed))).toBeNull();
	expect(armedOver(run(RunPhase.Running, HeadlessSource.Mqtt))).toBeNull();
	// An arm of another page, or before a reload, has no Undo here.
	expect(canUndoHubRecipe(run(RunPhase.Armed, HeadlessSource.Mqtt))).toBe(false);
});
