/**
 * The Done line's Save (#1494), on the real core: it writes what the cup was
 * made with, and its Undo puts the recipe and the line back. Then another pick
 * and its Undo, with the armed cup's milk. Its own file: the local recipe session is one per
 * module load.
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
import { pickBrewRecipe } from '#lib/brew/load-verdict.js';
import { getRecipeStore } from '#lib/brew/recipes.svelte.js';
import { getBrewSelectionStore } from '#lib/brew/selection.svelte.js';
import { getToasts } from '#lib/components/shared/toast.svelte.js';
import { drive } from '#lib/state/local-recipe-kit.js';
import { FLAT_WHITE, steamBrew } from './recipe-steam-kit.js';

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

test("Done's Save writes the cup that was made, and a pick's Undo brings back the whole next one", async () => {
	const { app, host, settle, tap, machine, close } = await steamBrew(bootHistoryDb);
	const shot = () => (getRecipeStore().doc(FLAT_WHITE.id) as unknown as typeof FLAT_WHITE).steps[0];
	const line = () => app.cupView?.lines[0]?.text;
	const says = 'Back to 18 g \u2192 36 g for next cup';
	try {
		await drive(app.setCupValue(CupField.Dose, 20));
		await settle();
		await tap();
		await machine(4, 5, 12_000);
		await machine(2, 0);
		await tap();
		await machine(5, 7, 30_000);
		await machine(2, 0);
		expect(line()).toBe(says);

		flushSync();
		host.querySelector<HTMLButtonElement>('[data-testid="recipe-run-done"] [aria-label="Close"]')!.click();
		flushSync();
		const save = [...host.querySelectorAll<HTMLButtonElement>('button')].find((b) => b.textContent?.trim() === 'Save' && b.parentElement?.textContent?.includes(says));
		expect(save).toBeDefined();
		save!.click();
		await settle();
		expect(shot()).toMatchObject({ doseG: 20, yieldTarget: { mode: 'grams', value: 40 } });
		expect(app.resolvedCup?.dose.value).toBe(20);
		expect(line()).toBeUndefined();

		flushSync();
		const saved = getToasts().at(-1)!;
		expect(saved.message).toBe('Saved to Example flat white');
		saved.action!.run();
		await settle();
		expect(shot()).toMatchObject({ doseG: 18, yieldTarget: { mode: 'grams', value: 36 } });
		expect(app.resolvedCup?.dose.value).toBe(18);
		expect(line()).toBe(says);

		// The armed next cup: another pick ends its values and its milk, and
		// both come back with either message's Undo.
		await drive(app.setCupValue(CupField.Dose, 19));
		expect(await drive(app.setSteamStep(app.localRecipeView!.runId!, 's_steam001', { milkG: 150 }))).toBeNull();
		await settle();
		const chip = app.cupView!.chip!;
		expect(chip).toContain('150 g milk');
		getRecipeStore().putDoc({ ...FLAT_WHITE, id: 'recipe:other', name: 'Another example' });
		expect(pickBrewRecipe('recipe:other')).toBe(true);
		await settle();
		expect(app.cupView?.chip ?? null).toBeNull();
		flushSync();
		const undo = (says: RegExp) => getToasts().findLast((t) => t.action?.label === 'Undo' && says.test(t.message))!;
		expect(undo(/cleared$/).message).toContain('150 g milk');
		undo(/^Picked /).action!.run();
		await settle();
		expect(getBrewSelectionStore().recipeId).toBe(FLAT_WHITE.id);
		expect(app.cupView?.chip).toBe(chip);
		flushSync();
		expect(getToasts().some((t) => / cleared$/.test(t.message))).toBe(false);

		// It is only picked now, with no run to leave: the cup's own message.
		expect(pickBrewRecipe('recipe:other')).toBe(true);
		await settle();
		expect(app.cupView?.chip ?? null).toBeNull();
		flushSync();
		undo(/cleared$/).action!.run();
		await settle();
		expect(getBrewSelectionStore().recipeId).toBe(FLAT_WHITE.id);
		expect(app.cupView?.chip).toBe(chip);

		// Still only picked: Save writes the milk that waits with the dose, and
		// its Undo brings back both.
		const steps = () => (getRecipeStore().doc(FLAT_WHITE.id) as unknown as typeof FLAT_WHITE).steps;
		const milk = () => steps().find((s) => s.id === 's_steam001');
		const press = (name: string) => {
			flushSync();
			const b = [...host.querySelectorAll<HTMLButtonElement>('.cup-chip-wrap button')].find((b) => b.textContent?.trim() === name && !b.disabled);
			expect(b, name).toBeDefined();
			b!.click();
		};
		press(chip);
		press('Save to Example flat white');
		await settle();
		expect(shot()).toMatchObject({ doseG: 19 });
		expect(milk()).toMatchObject({ milkG: 150 });
		expect(app.cupView?.chip ?? null).toBeNull();
		flushSync();
		getToasts().at(-1)!.action!.run();
		await settle();
		expect(shot()).toMatchObject({ doseG: 18 });
		expect(milk()).not.toMatchObject({ milkG: 150 });
		expect(app.cupView?.chip).toBe(chip);
	} finally {
		close();
	}
}, 30_000);
