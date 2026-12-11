/**
 * The pick gate on the recipe boot (§3.4): the core's verdict decides Brew's
 * picker lock and a library load there; the facade keeps its old rules.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { BrewPickLockReason, PickRefusal, PickTarget, RunActionKind, type PickRequest, type PickVerdict } from '#lib/core/crema-core.js';
import type { CremaApp } from '#lib/state/app.svelte.js';
import { createBootedApp, resetAppBootForTest } from '#lib/state/app-boot.svelte.js';
import { getProfileStore } from '#lib/profiles/index.js';
import { dismissToast, getToasts } from '#lib/components/shared/toast.svelte.js';
import { gateAnswer, recipeBootGate, recipeBootPickLock } from './pick-gate';
import { loadProfile } from './load-verdict';

const refused = (reason: PickRefusal, message: string): PickVerdict => ({ kind: 'refused', content: { reason, message } });
const allowed = (ended: boolean): PickVerdict => ({
	kind: 'allowed',
	content: { runEffect: ended ? { kind: 'ended', content: { partial: false } } : { kind: 'none' }, offerUndo: ended }
});

/** A recipe-boot app whose core answers `verdict`. */
async function bootRecipes(verdict: PickVerdict | null) {
	const pickVerdict = vi.fn((_: PickRequest) => verdict);
	const localRecipeHandAction = vi.fn(async () => {});
	const app = { pickVerdict, localRecipeHandAction, localRecipeView: { runId: 'run:1' } } as unknown as CremaApp;
	await createBootedApp(null, {
		enabled: true,
		history: async () => ({ client: {}, choice: { stage: 2 } }),
		recipes: async () => app,
		facade: async () => {
			throw new Error('not the facade');
		}
	});
	return { pickVerdict, localRecipeHandAction };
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

	it('refuses a library load with what to finish, and changes nothing', async () => {
		const { pickVerdict, localRecipeHandAction } = await bootRecipes(refused(PickRefusal.Water, 'Finish the hot water first'));
		expect(loadProfile(other)).toBe(false);
		expect(profiles.activeId).toBe(before);
		expect(getToasts().map((t) => t.message)).toEqual(['Finish the hot water first']);
		expect(pickVerdict.mock.calls[0][0]).toEqual({ target: PickTarget.LibraryLoad, id: other, origin: { kind: 'profilesLoad' } });
		expect(localRecipeHandAction).not.toHaveBeenCalled();
	});

	it('a load the gate allows goes ahead, and ends the armed run when the gate says so', async () => {
		const { localRecipeHandAction } = await bootRecipes(allowed(true));
		expect(loadProfile(other)).toBe(true);
		expect(profiles.activeId).toBe(other);
		expect(localRecipeHandAction).toHaveBeenCalledWith({ runId: 'run:1', action: RunActionKind.End });

		resetAppBootForTest();
		const quiet = await bootRecipes(allowed(false));
		expect(loadProfile(before)).toBe(true);
		expect(profiles.activeId).toBe(before);
		expect(quiet.localRecipeHandAction).not.toHaveBeenCalled();
	});

	it('a core that cannot answer refuses the load', async () => {
		await bootRecipes(null);
		expect(loadProfile(other)).toBe(false);
		expect(profiles.activeId).toBe(before);
	});
});
