/**
 * This cup's dose and yield for a recipe with one shot (#1494), on the real
 * core: set before Start they are the recipe's, a shot that started keeps
 * them, and another pick ends them with Undo. Its own file: the local recipe
 * session is one per module load.
 */
import { vi } from 'vitest';
vi.mock('#lib/shell/phone.svelte.js', () => ({ phoneLayout: { current: false } }));
const { bootHistoryDb } = vi.hoisted(() => ({ bootHistoryDb: vi.fn() }));
vi.mock('#lib/history-db/start.js', async (importOriginal) => ({
	...(await importOriginal<typeof import('#lib/history-db/start.js')>()),
	bootHistoryDb,
	stagedBootActive: () => false
}));

import { afterEach, beforeEach, expect, test } from 'vitest';
import { flushSync } from 'svelte';
import { CupField } from '#lib/core/crema-core.js';
import { getRecipeStore } from '#lib/brew/recipes.svelte.js';
import { getBrewSelectionStore } from '#lib/brew/selection.svelte.js';
import { getToasts } from '#lib/components/shared/toast.svelte.js';
import { drive } from '#lib/state/local-recipe-kit.js';
import { FLAT_WHITE, steamBrew } from './recipe-steam-kit.js';

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

test("a recipe's dose is this cup's before Start, and stays as the shot started", async () => {
	const { app, host, settle, tap, machine, close } = await steamBrew(bootHistoryDb);
	const shot = () => app.recipeReadyView(JSON.stringify(getRecipeStore().doc(FLAT_WHITE.id)))?.shot;
	const messages = () => (flushSync(), getToasts().map((t) => t.message));
	const click = async (name: string) => {
		flushSync();
		const b = [...host.querySelectorAll<HTMLButtonElement>('button')].find((x) => (x.getAttribute('aria-label') ?? x.textContent)?.trim() === name);
		expect(b, name).toBeDefined();
		b!.click();
		await settle();
	};
	try {
		await settle();
		const own = shot()!;
		expect(own.open).toBe(true);
		await drive(app.setCupValue(CupField.Dose, own.doseG + 1));
		await settle();
		expect(shot()).toMatchObject({ doseG: own.doseG + 1, doseChanged: true });
		// The page's own numbers, before Start (#1495).
		flushSync();
		expect(host.querySelector('[data-testid="shot-dose"] .qcs-num')?.textContent?.trim()).toBe((own.doseG + 1).toFixed(1));

		// Another pick ends it, and its Undo picks the recipe again with it.
		getBrewSelectionStore().clearRecipe();
		await settle();
		expect(app.cupView?.chip ?? null).toBeNull();
		flushSync();
		getToasts().at(-1)!.action!.run();
		await settle();
		expect(shot()).toMatchObject({ doseG: own.doseG + 1 });

		await tap();
		await machine(4, 5, 2_000);
		const chip = app.cupView!.chip!;
		expect(await drive(app.setCupValue(CupField.Dose, own.doseG + 2))).toBe(false);
		await settle();
		const locked = 'The shot has started, so it can’t change now';
		expect(messages().filter((m) => m === locked)).toHaveLength(1);
		await click(chip);
		await click('Reset all');
		expect(messages()).not.toContain('This cup’s changes reset');
		expect(app.cupView?.chip).toBe(chip);
	} finally {
		close();
	}
}, 30_000);
