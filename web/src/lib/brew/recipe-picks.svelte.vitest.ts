/**
 * Picks while a recipe is armed or between its steps (recipes-unified §3.4,
 * #1226, X69), on the real core and store, as Android's `RecipePicks`: the
 * core ends the run a pick leaves, armed or between steps, and the pick is
 * made at once, with an Undo of the selection that arms nothing. Its own file: the local recipe session is one per module load.
 */
import { vi } from 'vitest';
const { bootHistoryDb } = vi.hoisted(() => ({ bootHistoryDb: vi.fn() }));
vi.mock('#lib/history-db/start.js', async (importOriginal) => ({
	...(await importOriginal<typeof import('#lib/history-db/start.js')>()),
	bootHistoryDb,
	stagedBootActive: () => false
}));

import { afterEach, beforeEach, expect, test } from 'vitest';
import { RunActionKind, RunPhase } from '#lib/core/crema-core.js';
import type { CremaCore } from '#lib/core/index.js';
import { recipeJournal } from '#lib/history-db/recipe-capture.js';
import { Env, openTab } from '#lib/history-db/test-kit.js';
import { freshStorage } from '#lib/history/idb-test-kit.js';
import { freshFile, memoryDetails, memoryDisk } from '#lib/history-source/sqlite-kit.js';
import { RECIPE_FIXTURE, bookoo, drive, explicitTicks, journalFile } from '#lib/state/local-recipe-kit.js';
import { getProfileStore } from '#lib/profiles/index.js';
import { blankProfile } from '#lib/profiles/model.js';
import { getRecipeStore } from '#lib/brew/recipes.svelte.js';
import { RecipeRun, runArmedOrLive, runLive } from '#lib/brew/recipe-run.svelte.js';
import { getBrewSelectionStore } from '#lib/brew/selection.svelte.js';
import { brewRecipe, loadProfile, pickBrewProfile, pickProfileForHub, pickBrewRecipe, pickDialIn, pickSavedRecipe } from '#lib/brew/load-verdict.js';
import { activateBean, selectBag } from '#lib/bean/activate.js';
import { applyDialInPlan } from '#lib/brew/dial-in-plan.js';
import { getBeanStore } from '#lib/bean/store.svelte.js';
import { blankBean } from '#lib/bean/model.js';
import { getBrewGrind } from '#lib/brew/grind-session.svelte.js';
import { dismissToast, getToasts } from '#lib/components/shared/toast.svelte.js';

/** A hand step, then a shot: between them, the shot step is current and not started. */
const EXAMPLE = RECIPE_FIXTURE;
/** The recipe picked instead. */
const OTHER = { ...RECIPE_FIXTURE, id: 'recipe:other', name: 'Other', steps: [
	{ id: 's_hand0001', kind: 'instruction', body: 'Prepare the cup' },
	{ id: 's_hand0002', kind: 'instruction', body: 'Serve' }
] };

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

test('a pick ends the run it leaves, armed or between steps, with an Undo that only selects', async () => {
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
		createBootedApp(null, { history: () => bootHistoryDb(), recipes: apps.createLocalRecipeApp, facade: apps.createCremaApp })
	);
	explicitTicks(app);
	const core = (app as unknown as { core: CremaCore }).core;
	const recipes = getRecipeStore();
	recipes.putDoc(EXAMPLE);
	recipes.putDoc(OTHER);
	const selection = getBrewSelectionStore();
	profiles.setActive('profile:example');

	let run!: RecipeRun;
	const stop = $effect.root(() => {
		run = new RecipeRun({ app: () => app, scaleConnected: () => true, recipeId: () => selection.recipeId });
	});
	const settle = (ms = 500) => drive(new Promise<void>((r) => setTimeout(r, ms)));
	const view = () => app.localRecipeView;
	const told = () => getToasts().filter((t) => !t.message.startsWith('Scale battery'));
	const clearToasts = () => getToasts().forEach((t) => dismissToast(t.id));
	const undo = () => {
		const t = told().find((t) => t.action?.label === 'Undo');
		expect(t, 'an Undo is offered').toBeDefined();
		t!.action!.run();
	};
	/** `EXAMPLE` picked and started, its hand step done: the shot step is next. */
	const betweenSteps = async () => {
		// Whatever an earlier case left running ends first, as the runner's End does.
		if (runLive(view())) await drive(run.act(RunActionKind.End));
		selection.pickRecipe(EXAMPLE.id);
		expect(await drive(run.armAndStart(EXAMPLE.id))).toBe(true);
		expect(await drive(app.localRecipeHandAction({ runId: view()!.runId!, action: RunActionKind.Next, stepId: 's_setup001' }))).toBeNull();
		await settle();
		expect(view()?.current).toBe('s_shot0001');
		expect(view()?.phase).toBe(RunPhase.Running);
		clearToasts();
	};
	try {
		app.state.patch({ de1State: 'ready' });
		await drive(core.connectScale('BOOKOO_SC', []));
		await drive(core.onNotification('De1State', new Uint8Array([2, 0]), performance.now()));
		await settle();

		// Armed, to start on the first pour: a pick away disarms it, with Undo,
		// and no later pour counts for it.
		selection.pickRecipe(EXAMPLE.id);
		expect(await drive(run.arm(EXAMPLE.id, true))).toBe(true);
		expect(view()?.phase).toBe(RunPhase.Armed);
		expect(brewRecipe(OTHER.id)).toBe(true);
		expect(selection.recipeId, 'picked at once').toBe(OTHER.id);
		expect(runArmedOrLive(view()), 'the run is over at once').toBe(false);
		await settle();
		expect(selection.recipeId).toBe(OTHER.id);
		expect(told().map((t) => t.message)).toEqual([`Picked “${OTHER.name}”`]);
		for (let i = 0; i < 4; i++) {
			await vi.advanceTimersByTimeAsync(250);
			await drive(core.onNotification('ScaleWeight', bookoo(20 + i), performance.now()));
		}
		await settle();
		expect(runArmedOrLive(view()), 'the pour started nothing').toBe(false);
		undo();
		await settle();
		expect(selection.recipeId).toBe(EXAMPLE.id);
		expect(runArmedOrLive(view()), 'Undo only selects').toBe(false);
		clearToasts();

		// Undo after a newer run was armed changes nothing, and that run stays.
		expect(await drive(run.arm(EXAMPLE.id, true))).toBe(true);
		pickBrewRecipe(OTHER.id);
		expect(await drive(run.arm(OTHER.id, true))).toBe(true);
		undo();
		expect(selection.recipeId).toBe(OTHER.id);
		expect(view()).toMatchObject({ recipeId: OTHER.id, phase: RunPhase.Armed });
		clearToasts();

		// The recipe already armed is picked again, as its editor's Save does: it stays.
		pickSavedRecipe(OTHER.id);
		expect(view()).toMatchObject({ recipeId: OTHER.id, phase: RunPhase.Armed });
		expect(told()).toEqual([]);
		// Another one saved in the editor is a pick.
		pickSavedRecipe(EXAMPLE.id);
		expect(runArmedOrLive(view())).toBe(false);
		expect(told().map((t) => t.message)).toEqual([`Picked “${EXAMPLE.name}”`]);
		clearToasts();

		// A Save's copy, asked for before the drink started: the drink goes on.
		await betweenSteps();
		const drinkRun = view()?.runId;
		let why = '';
		expect(pickSavedRecipe(OTHER.id, (message) => (why = message), true)).toBe(false);
		expect(why).toBe('This drink goes on as it was');
		expect(selection.recipeId).toBe(EXAMPLE.id);
		expect(view()).toMatchObject({ runId: drinkRun, phase: RunPhase.Running });
		await drive(run.act(RunActionKind.End));
		await settle();
		clearToasts();

		// A home automation hub's pick (#1322): an armed recipe is left, Brew
		// shows the profile, and nobody is offered an Undo.
		selection.pickRecipe(EXAMPLE.id);
		expect(await drive(run.arm(EXAMPLE.id, true))).toBe(true);
		expect(pickProfileForHub('profile:gone')).toBe('That profile is gone');
		expect(view()?.phase).toBe(RunPhase.Armed);
		expect(pickProfileForHub('profile:other')).toBeNull();
		expect([selection.recipeId, profiles.activeId]).toEqual([null, 'profile:other']);
		expect(runArmedOrLive(view())).toBe(false);
		expect(told()).toEqual([]);
		await settle();
		// Between steps it is refused, and nothing changes.
		await betweenSteps();
		const live = view()!.runId;
		const active = profiles.activeId;
		expect(pickProfileForHub('profile:example')).toBe('Finish the current brew first');
		expect([selection.recipeId, profiles.activeId, view()?.runId]).toEqual([EXAMPLE.id, active, live]);
		expect(told()).toEqual([]);
		await drive(run.act(RunActionKind.End));
		await settle();
		clearToasts();

		// The profile the armed step holds already, picked: the recipe is left all the same.
		profiles.setActive('profile:example');
		expect(await drive(run.arm(EXAMPLE.id, true))).toBe(true);
		expect(pickBrewProfile('profile:example')).toBe(true);
		expect(runArmedOrLive(view())).toBe(false);
		expect(selection.recipeId).toBeNull();
		clearToasts();

		// A bag linked to another profile, over an armed recipe that names its
		// own (#1307): the bag and its grind apply, the recipe stays as it was.
		selection.pickRecipe(EXAMPLE.id);
		profiles.setActive('profile:example');
		expect(await drive(run.arm(EXAMPLE.id, true))).toBe(true);
		await settle();
		const beans = getBeanStore();
		const grinder = beans.addGrinder('Example grinder')!;
		beans.setActiveGrinder(grinder.id);
		beans.upsertBean({
			...blankBean('bean:linked'),
			name: 'Example bag',
			linkedProfileId: 'profile:other',
			grinds: [{ grinderId: grinder.id, grinderName: grinder.name, grind: '14', starred: true }]
		});
		clearToasts();
		const armedRun = view()!.runId;
		await drive(activateBean('bean:linked'));
		await settle();
		expect([beans.activeBeanId, getBrewGrind().value]).toEqual(['bean:linked', '14']);
		expect([selection.recipeId, profiles.activeId]).toEqual([EXAMPLE.id, 'profile:example']);
		expect(view()).toMatchObject({ runId: armedRun, phase: RunPhase.Armed });
		expect(told().map((t) => t.message).sort()).toEqual([
			'Example bag: Example grinder at 14',
			'Recipe keeps its profile \u2014 \u201cOther profile\u201d not loaded'
		]);
		// With no recipe armed, the same pick loads it.
		pickBrewRecipe(OTHER.id);
		beans.setActiveBean(null);
		await drive(activateBean('bean:linked'));
		expect(profiles.activeId).toBe('profile:other');
		profiles.setActive('profile:example');
		clearToasts();

		selection.pickRecipe(OTHER.id);
		expect(await drive(run.armAndStart(OTHER.id))).toBe(true);
		expect(view()?.recipeId).toBe(OTHER.id);
		expect(view()?.phase).toBe(RunPhase.Running);
		expect(await drive(app.localRecipeHandAction({ runId: view()!.runId!, action: RunActionKind.End }))).toBeNull();
		clearToasts();

		// A library load between steps: the core's gate says it ends the run.
		// It is ended on its shot step (not through the hand entry, which the
		// core refuses there), the profile loads, and Undo puts it back.
		await betweenSteps();
		const profileBefore = profiles.activeId;
		expect(profileBefore).not.toBe('profile:other');
		expect(loadProfile('profile:other')).toBe(true);
		await settle();
		expect(told().map((t) => t.message)).not.toContain('This is not an active hand step');
		expect(runLive(view()), 'the run ended').toBe(false);
		expect(profiles.activeId).toBe('profile:other');
		expect(told().map((t) => t.message)).toEqual([`Ended “${EXAMPLE.name}”`]);
		undo();
		await settle();
		expect(profiles.activeId).toBe(profileBefore);
		expect(selection.recipeId, 'the recipe stays').toBe(EXAMPLE.id);
		expect(runLive(view()), 'Undo starts nothing').toBe(false);
		clearToasts();

		// Brew's picker between steps: the same, and Undo picks the recipe back.
		await betweenSteps();
		pickBrewRecipe(OTHER.id);
		await settle();
		expect(runLive(view()), 'the run ended').toBe(false);
		expect(selection.recipeId).toBe(OTHER.id);
		expect(told().map((t) => t.message)).toEqual([`Ended “${EXAMPLE.name}”`]);
		undo();
		await settle();
		expect(selection.recipeId).toBe(EXAMPLE.id);
		clearToasts();

		// A profile in Brew's picker between steps: Espresso, and Undo puts the recipe and profile back.
		await betweenSteps();
		const profileThen = profiles.activeId;
		expect(pickBrewProfile('profile:other')).toBe(true);
		await settle();
		expect(runLive(view()), 'the run ended').toBe(false);
		expect([selection.recipeId, profiles.activeId]).toEqual([null, 'profile:other']);
		expect(told().map((t) => t.message)).toEqual([`Ended “${EXAMPLE.name}”`]);
		undo();
		await settle();
		expect([selection.recipeId, profiles.activeId]).toEqual([EXAMPLE.id, profileThen]);
		clearToasts();

		// "Start from this shot" is one pick for its whole plan, made before
		// any part of it. The rest follows at once.
		await betweenSteps();
		const plan = { apply: true, beanId: 'bean:any', profileId: 'profile:other', overrides: {}, notices: [], message: '' };
		expect(pickDialIn(plan)).toBe(true);
		expect(runLive(view())).toBe(false);
		expect([selection.recipeId, profiles.activeId]).toEqual([null, 'profile:other']);

		// Allowed, the plan is made whole: the machine starting steam while the
		// recipe it left is saved doesn't refuse the bag after the profile.
		getBeanStore().upsertBean({ ...blankBean('bean:shot'), name: 'Shot bag' });
		await betweenSteps();
		const whole = { ...plan, beanId: 'bean:shot' };
		expect(pickDialIn(whole)).toBe(true);
		await core.onNotification('De1State', new Uint8Array([5, 0]), performance.now());
		await drive(applyDialInPlan(whole, {
			activateBean: selectBag,
			activateGrinder: () => {},
			loadProfile: (id) => selection.pickProfile(id),
			settle: async () => {},
			setGrind: () => {},
			setOverride: () => {},
			notify: () => {}
		}));
		expect([getBeanStore().activeBeanId, profiles.activeId]).toEqual(['bean:shot', 'profile:other']);
		await drive(core.onNotification('De1State', new Uint8Array([2, 0]), performance.now()));

		// Refused while water runs, armed or not: nothing changes.
		await settle();
		selection.pickRecipe(EXAMPLE.id);
		expect(await drive(run.arm(EXAMPLE.id, true))).toBe(true);
		await settle();
		clearToasts();
		await drive(core.onNotification('De1State', new Uint8Array([6, 5]), performance.now()));
		const held = [selection.recipeId, profiles.activeId, view()?.runId];
		expect(pickBrewRecipe(OTHER.id)).toBe(false);
		expect(pickBrewProfile('profile:other')).toBe(false);
		expect(pickDialIn(plan)).toBe(false);
		expect([selection.recipeId, profiles.activeId, view()?.runId]).toEqual(held);
		expect(told().length).toBeGreaterThan(0);
		expect(new Set(told().map((t) => t.message))).toEqual(new Set(['Finish the hot water first']));
	} finally {
		stop();
		app.dispose();
	}
});
