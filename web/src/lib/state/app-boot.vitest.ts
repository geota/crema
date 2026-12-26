/** The boot selector (R10): the recipe app on the stage-2 history, else the old facade. */
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { CremaApp } from './app.svelte.js';
import { RecipesNotOpen } from './boot-admission.js';
import { appBoot, chooseAppBoot, createBootedApp, HISTORY_WAIT_MS, resetAppBootForTest, withinHistoryWait, type BootDeps, type HistoryBootChoice } from './app-boot.svelte.js';

const RECIPES = { name: 'recipes' } as unknown as CremaApp;
const FACADE = { name: 'facade' } as unknown as CremaApp;

function deps(
	history: HistoryBootChoice | null,
	enabled = true
): BootDeps & { recipes: ReturnType<typeof vi.fn>; facade: ReturnType<typeof vi.fn> } {
	return {
		enabled,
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
		expect(appBoot.held).toBe(false);
	});

	it('with the switch off, never boots the recipe app, even on stage 2', async () => {
		const d = deps(stage2, false);
		expect(await createBootedApp(null, d)).toBe(FACADE);
		expect(d.recipes).not.toHaveBeenCalled();
		expect(appBoot).toEqual({ kind: 'facade', held: true });
		expect(chooseAppBoot(stage2, false)).toBe('facade');
	});

	it.each([
		['stage 2, out of reach this time', { client: null, choice: { stage: 2, unavailable: 'scan:timeout' } }, true, true],
		['stage 1', { client: {}, choice: { stage: 1 } }, true, false],
		['no history store', null, true, false],
		['the switch off', stage2, false, false]
	] as const)('a facade\'s shots take in history.db only where it holds the bags (X70): %s', async (_, history, enabled, takes) => {
		const d = deps(history, enabled);
		await createBootedApp(null, d);
		expect(d.facade).toHaveBeenCalledWith(null, takes);
	});

	it('the build ships with the switch off', async () => {
		const { RECIPE_BOOT_ENABLED } = await import('./app-boot.svelte.js');
		expect(RECIPE_BOOT_ENABLED).toBe(false);
	});

	it('starts without recipes when the history does not open in time, and once only', async () => {
		vi.useFakeTimers();
		try {
			let opens!: (open: boolean) => void;
			const d = { ...deps(stage2), open: () => new Promise<boolean>((r) => { opens = r; }), without: vi.fn() };
			const boot = createBootedApp(null, d);
			await vi.advanceTimersByTimeAsync(HISTORY_WAIT_MS - 1);
			expect(d.facade).not.toHaveBeenCalled();
			await vi.advanceTimersByTimeAsync(1);
			expect(await boot).toBe(FACADE);
			expect(d.without).toHaveBeenCalledOnce();
			opens(true);
			await vi.advanceTimersByTimeAsync(60_000);
			expect(d.recipes, 'opened late: no second app').not.toHaveBeenCalled();
			expect(d.facade).toHaveBeenCalledExactlyOnceWith(null, true);
		} finally { vi.useRealTimers(); }
	});

	it('waits once in all: what the search took is gone from the opening', async () => {
		vi.useFakeTimers();
		try {
			const search = withinHistoryWait(new Promise<string>((r) => setTimeout(() => r('found'), HISTORY_WAIT_MS - 1_000)), 'late');
			await vi.advanceTimersByTimeAsync(HISTORY_WAIT_MS - 1_000);
			expect(await search).toBe('found');
			const d = { ...deps(stage2), open: () => new Promise<boolean>(() => {}) };
			const boot = createBootedApp(null, d);
			await vi.advanceTimersByTimeAsync(999);
			expect(d.facade).not.toHaveBeenCalled();
			await vi.advanceTimersByTimeAsync(1);
			expect(await boot).toBe(FACADE);
		} finally { vi.useRealTimers(); }
	});

	it.each([[true], [false]])('a history not known in time takes where the page expected it: %s', async (hasHistory) => {
		const d = { ...deps(null), history: () => new Promise<null>(() => {}), open: async () => false };
		expect(await createBootedApp(null, d, hasHistory)).toBe(FACADE);
		expect(d.facade).toHaveBeenCalledWith(null, hasHistory);
	});

	it('starts without recipes when recipe recovery fails', async () => {
		const d = { ...deps(stage2), open: async () => true, without: vi.fn() };
		d.recipes.mockRejectedValueOnce(new RecipesNotOpen(new Error('Another local writer is active')));
		vi.spyOn(console, 'error').mockImplementationOnce(() => {});
		expect(await createBootedApp(null, d)).toBe(FACADE);
		expect(d.without).toHaveBeenCalledOnce();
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
		expect(chooseAppBoot({ client: {}, choice: { stage: 2, unavailable: 'x' } }, true)).toBe('facade');
		expect(chooseAppBoot(stage2, true)).toBe('recipes');
	});
});
