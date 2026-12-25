/**
 * The pick gate on the recipe boot (§3.4): the core's verdict decides Brew's
 * picker lock and a library load there; the facade keeps its old rules.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { BrewPickLockReason, PickRefusal, PickTarget, RunPhase, StepGroup, type PickRequest, type PickVerdict } from '#lib/core/crema-core.js';
import type { CremaApp } from '#lib/state/app.svelte.js';
import { createBootedApp, resetAppBootForTest } from '#lib/state/app-boot.svelte.js';
import { getProfileStore } from '#lib/profiles/index.js';
import { dismissToast, getToasts } from '#lib/components/shared/toast.svelte.js';
import { gateAnswer, recipeBootGate, recipeBootPickLock, recipeFlowRunning } from './pick-gate';
import { brewRecipe, loadProfile, loadSaved, mayBrewRecipe, SaveOrigin } from './load-verdict';
import { getBrewSelectionStore } from './selection.svelte.js';

const refused = (reason: PickRefusal, message: string): PickVerdict => ({ kind: 'refused', content: { reason, message } });
const allowed = (ended: boolean): PickVerdict => ({
	kind: 'allowed',
	content: { runEffect: ended ? { kind: 'ended', content: { partial: false } } : { kind: 'none' }, offerUndo: ended }
});

/** A recipe-boot app whose core answers `verdict`. */
async function bootRecipes(verdict: PickVerdict | null, flowRunning?: boolean) {
	const pickVerdict = vi.fn((_: PickRequest) => verdict);
	/** The core's `commit_pick`: an allowed pick has ended the run before `make`. */
	const commitPick = vi.fn((_: PickRequest, make: () => void) => {
		if (verdict?.kind === 'allowed') {
			if (verdict.content.runEffect.kind === 'ended') app.localRecipeView = null;
			make();
		}
		return verdict;
	});
	// A run between its steps, on a hand step.
	const localRecipeView = { runId: 'run:1', recipeId: 'recipe:run', recipeName: 'Example', phase: RunPhase.Running, current: 's_hand', steps: [{ id: 's_hand', group: StepGroup.Hand }], flowRunning };
	const app = { pickVerdict, commitPick, resolveBagSelection: () => null, localRecipeView: localRecipeView as typeof localRecipeView | null };
	await createBootedApp(null, {
		enabled: true,
		history: async () => ({ client: {}, choice: { stage: 2 } }),
		recipes: async () => app as unknown as CremaApp,
		facade: async () => {
			throw new Error('not the facade');
		}
	});
	return { pickVerdict, commitPick, app };
}

const profiles = getProfileStore();
let before: string;
let other: string;

beforeEach(async () => {
	resetAppBootForTest();
	await profiles.ensureLoaded();
	[before, other] = profiles.all.filter((p) => p.source === 'builtin').map((p) => p.id);
	profiles.setActive(before);
});
afterEach(() => {
	resetAppBootForTest();
	for (const t of getToasts()) dismissToast(t.id);
});

describe('gateAnswer', () => {
	it('reads a refusal, an allowed pick that ends the run, one that does not, and no answer as a refusal', () => {
		expect(gateAnswer(refused(PickRefusal.Steam, 'Finish steaming first'))).toEqual({
			allowed: false,
			message: 'Finish steaming first',
			refusal: PickRefusal.Steam,
			endsRun: false
		});
		expect(gateAnswer(allowed(true))).toMatchObject({ allowed: true, endsRun: true });
		expect(gateAnswer(allowed(false))).toMatchObject({ allowed: true, endsRun: false });
		expect(gateAnswer(null)).toMatchObject({ allowed: false, endsRun: false, message: "Couldn't check what's running" });
	});
});

describe('on the facade', () => {
	it('answers nothing, so the old rules decide', async () => {
		await createBootedApp(null, {
			enabled: false,
			history: async () => null,
			recipes: async () => {
				throw new Error('not the recipe app');
			},
			facade: async () => ({}) as CremaApp
		});
		expect(recipeBootGate({ target: PickTarget.Recipe, id: 'r', origin: { kind: 'picker' } })).toBeUndefined();
		expect(recipeBootPickLock()).toBeUndefined();
		expect(recipeFlowRunning()).toBe(false);
	});
});

describe('on the recipe boot', () => {
	it("locks every picker row while something is being made, with the core's message", async () => {
		const { pickVerdict } = await bootRecipes(refused(PickRefusal.Shot, 'Finish the current shot first'));
		expect(recipeBootPickLock()).toEqual({
			reason: BrewPickLockReason.Shot,
			recipesLocked: true,
			note: 'Finish the current shot first'
		});
		expect(pickVerdict.mock.calls[0][0]).toMatchObject({ target: PickTarget.Recipe, origin: { kind: 'picker' } });
	});

	it('names the brew when the hand clock holds it, and locks nothing otherwise', async () => {
		await bootRecipes(refused(PickRefusal.Brew, 'Finish the current brew first'));
		expect(recipeBootPickLock()?.reason).toBe(BrewPickLockReason.GuidedBrew);
		resetAppBootForTest();
		await bootRecipes(allowed(true));
		expect(recipeBootPickLock()).toBeNull();
	});

	it("reads a running flow from the core's view, not from a refused pick", async () => {
		// A start still waiting for the group head: every pick is refused, nothing flows.
		const { pickVerdict } = await bootRecipes(refused(PickRefusal.Water, 'Finish the hot water first'));
		expect(recipeBootPickLock()).not.toBeNull();
		pickVerdict.mockClear();
		expect(recipeFlowRunning()).toBe(false);
		expect(pickVerdict).not.toHaveBeenCalled();
		resetAppBootForTest();
		await bootRecipes(refused(PickRefusal.Water, 'Finish the hot water first'), true);
		expect(recipeFlowRunning()).toBe(true);
	});

	it('refuses a library load with what to finish, and changes nothing', async () => {
		const { commitPick } = await bootRecipes(refused(PickRefusal.Water, 'Finish the hot water first'));
		expect(loadProfile(other)).toBe(false);
		expect(profiles.activeId).toBe(before);
		expect(getToasts().map((t) => t.message)).toEqual(['Finish the hot water first']);
		expect(commitPick.mock.calls[0][0]).toEqual({ target: PickTarget.LibraryLoad, id: other, origin: { kind: 'profilesLoad' } });
	});

	it('a load the core allows is made at once, with Undo only when it ended a recipe', async () => {
		await bootRecipes(allowed(true));
		expect(loadProfile(other)).toBe(true);
		expect(profiles.activeId).toBe(other);
		expect(getToasts().map((t) => [t.message, t.action?.label])).toEqual([['Ended “Example”', 'Undo']]);
		dismissToast(getToasts()[0].id);

		resetAppBootForTest();
		await bootRecipes(allowed(false));
		expect(loadProfile(before)).toBe(true);
		expect(profiles.activeId).toBe(before);
		expect(getToasts()).toEqual([]);
	});

	it("an End the core refuses keeps everything, and says the core's message", async () => {
		const { commitPick } = await bootRecipes(allowed(true));
		commitPick.mockImplementation((() => ({ refused: 'This recipe can\'t end now' })) as never);
		expect(loadProfile(other)).toBe(false);
		expect(profiles.activeId).toBe(before);
		expect(getToasts().map((t) => t.message)).toEqual(["This recipe can't end now"]);
	});

	it('a save loads what it wrote as a pick; refused, it offers Load now with what to finish', async () => {
		const { commitPick } = await bootRecipes(refused(PickRefusal.Steam, 'Finish steaming first'));
		expect(loadSaved(other, 'Copy', SaveOrigin.Brew)).toEqual({ load: false, offerLoadNow: true, note: 'Finish steaming first' });
		expect(profiles.activeId).toBe(before);
		expect(getToasts(), 'the save says it, in its own message').toEqual([]);
		expect(commitPick.mock.calls[0][0]).toEqual({ target: PickTarget.LibraryLoad, id: other, origin: { kind: 'saveAsNew' } });
		// An edit of the profile in use, and a library save, pick nothing.
		loadSaved(before, 'Same', SaveOrigin.Brew);
		expect(loadSaved(other, 'Copy', SaveOrigin.Library)).toMatchObject({ load: false, offerLoadNow: true });
		expect(commitPick).toHaveBeenCalledOnce();

		resetAppBootForTest();
		await bootRecipes(allowed(true));
		expect(loadSaved(other, 'Copy', SaveOrigin.QuickControls)).toMatchObject({ load: true });
		expect(profiles.activeId).toBe(other);
	});

	it('a core that cannot answer refuses the load', async () => {
		await bootRecipes(null);
		expect(loadProfile(other)).toBe(false);
		expect(profiles.activeId).toBe(before);
	});
});

describe('bag and grinder picks on the recipe boot', () => {
	async function beans() {
		const { getBeanStore } = await import('#lib/bean/store.svelte.js');
		const { blankBean } = await import('#lib/bean/model.js');
		const { activateBean, selectGrinder } = await import('#lib/bean/activate.js');
		const library = getBeanStore();
		library.upsertBean({ ...blankBean('bean-a'), name: 'Sample A', linkedProfileId: before });
		library.upsertBean({ ...blankBean('bean-b'), name: 'Sample B', linkedProfileId: other });
		library.setActiveBean('bean-a');
		return { library, activateBean, selectGrinder };
	}

	it('a refused bag pick changes nothing and says what to finish', async () => {
		const { library, activateBean } = await beans();
		const { commitPick } = await bootRecipes(refused(PickRefusal.Shot, 'Finish the current shot first'));
		await activateBean('bean-b', { kind: 'beansSetActive' });
		expect(library.activeBeanId).toBe('bean-a');
		expect(getToasts().map((t) => t.message)).toContain('Finish the current shot first');
		expect(commitPick.mock.calls[0][0]).toEqual({
			target: PickTarget.Bag,
			id: 'bean-b',
			origin: { kind: 'beansSetActive' },
			bagChangesProfile: true
		});
	});

	it('an allowed bag pick goes ahead with its profile, and its Undo puts both back unless a profile was picked since', async () => {
		const { library, activateBean } = await beans();
		const { app } = await bootRecipes(allowed(true));
		const undo = () => {
			const offered = getToasts().find((t) => t.message === 'Ended “Example”')!;
			offered.action!.run();
			dismissToast(offered.id);
		};
		const run = app.localRecipeView;
		await activateBean('bean-b');
		expect([library.activeBeanId, profiles.activeId]).toEqual(['bean-b', other]);
		undo();
		expect([library.activeBeanId, profiles.activeId]).toEqual(['bean-a', before]);

		app.localRecipeView = run;
		await activateBean('bean-b');
		const newer = profiles.all.find((p) => p.id !== before && p.id !== other)!.id;
		profiles.setActive(newer);
		undo();
		expect([library.activeBeanId, profiles.activeId]).toEqual(['bean-a', newer]);
	});

	it('re-picking the bag in use asks nothing', async () => {
		const { activateBean } = await beans();
		const { commitPick } = await bootRecipes(refused(PickRefusal.Shot, 'Finish the current shot first'));
		await activateBean('bean-a');
		expect(commitPick).not.toHaveBeenCalled();
	});

	it('a refused grinder pick changes nothing', async () => {
		const { library, selectGrinder } = await beans();
		const before = library.activeGrinderId;
		const { commitPick } = await bootRecipes(refused(PickRefusal.Brew, 'Finish the current brew first'));
		await selectGrinder('grinder:new');
		expect(library.activeGrinderId).toBe(before);
		expect(commitPick.mock.calls[0][0]).toMatchObject({ target: PickTarget.Grinder, id: 'grinder:new' });
	});
});

describe("History's Make again (§4.6)", () => {
	const origin = { kind: 'makeAgain' } as const;
	const selection = getBrewSelectionStore();
	beforeEach(() => selection.pickRecipe('recipe:before'));

	it('asks the gate as Make again and only picks', async () => {
		const { commitPick } = await bootRecipes(allowed(false));
		expect(mayBrewRecipe('recipe:again', origin)).toBe(true);
		expect(selection.recipeId, 'asking picks nothing').toBe('recipe:before');
		expect(brewRecipe('recipe:again', origin)).toBe(true);
		expect(commitPick).toHaveBeenCalledOnce();
		expect(commitPick.mock.calls[0][0]).toEqual({ target: PickTarget.Recipe, id: 'recipe:again', origin });
		expect(selection.recipeId).toBe('recipe:again');
	});

	it('says what to finish and picks nothing while something is being made', async () => {
		await bootRecipes(refused(PickRefusal.Steam, 'Finish steaming first'));
		expect(mayBrewRecipe('recipe:again', origin)).toBe(false);
		expect(brewRecipe('recipe:again', origin)).toBe(false);
		expect(selection.recipeId).toBe('recipe:before');
		expect(getToasts()[0]?.message).toBe('Finish steaming first');
	});
});
