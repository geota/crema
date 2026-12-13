/** The boot selector (R10): the recipe app on the stage-2 history, else the old facade. */
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { CremaApp } from './app.svelte.js';
import { appBoot, chooseAppBoot, createBootedApp, resetAppBootForTest, type BootDeps, type HistoryBootChoice } from './app-boot.svelte.js';

const RECIPES = { name: 'recipes' } as unknown as CremaApp;
const FACADE = { name: 'facade' } as unknown as CremaApp;

function deps(history: HistoryBootChoice | null): BootDeps & { recipes: ReturnType<typeof vi.fn>; facade: ReturnType<typeof vi.fn> } {
	return {
		history: async () => history,
		recipes: vi.fn(async () => RECIPES),
		facade: vi.fn(async () => FACADE)
	};
}
const stage2 = { client: {}, choice: { stage: 2 } };

beforeEach(() => resetAppBootForTest());

describe('the boot selector', () => {
	it('boots the recipe app on the stage-2 history authority', async () => {
		const d = deps(stage2);
		expect(await createBootedApp(null, d)).toBe(RECIPES);
		expect(d.facade).not.toHaveBeenCalled();
		expect(appBoot.kind).toBe('recipes');
	});

	it.each([
		['a browser that cannot run the store', null],
		['stage 1 (the flip has not run, or failed)', { client: {}, choice: { stage: 1 } }],
		['stage 2, unavailable this boot', { client: null, choice: { stage: 2, unavailable: 'scan:timeout' } }],
		['stage 2 with no client', { client: null, choice: { stage: 2 } }]
	] as const)('boots the old facade otherwise: %s', async (_, history) => {
		const d = deps(history);
		expect(await createBootedApp(null, d)).toBe(FACADE);
		expect(d.recipes).not.toHaveBeenCalled();
		expect(appBoot.kind).toBe('facade');
	});

	it('a recipe boot that fails is the boot failing, never a facade around it', async () => {
		const d = deps(stage2);
		d.recipes.mockRejectedValueOnce(new Error('journal needs recovery'));
		await expect(createBootedApp(null, d)).rejects.toThrow('journal needs recovery');
		expect(d.facade).not.toHaveBeenCalled();
		expect(appBoot.kind).toBeNull();
	});

	it('reads an unavailable stage 2 as the facade even with a client', () => {
		expect(chooseAppBoot({ client: {}, choice: { stage: 2, unavailable: 'x' } })).toBe('facade');
	});
});
