/**
 * The Undo of this cup's reset on a recipe with one shot (#1494), on the real
 * core: it puts the values back, or says why not. While the shot starts it
 * waits, offered again; after another edit, or once the shot began, it is gone. Its own file: the local recipe session is one per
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
import { getRecipeStore } from '#lib/brew/recipes.svelte.js';
import { getToasts } from '#lib/components/shared/toast.svelte.js';
import { drive } from '#lib/state/local-recipe-kit.js';
import { FLAT_WHITE, steamBrew } from './recipe-steam-kit.js';

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

test("a reset's Undo puts the whole of the recipe's cup back, or says why not", async () => {
	const { app, host, settle, tap, machine, close } = await steamBrew(bootHistoryDb);
	const shot = () => app.recipeReadyView(JSON.stringify(getRecipeStore().doc(FLAT_WHITE.id)))?.shot;
	const toasts = () => (flushSync(), getToasts());
	const click = async (name: string) => {
		flushSync();
		const b = [...host.querySelectorAll<HTMLButtonElement>('button')].find((x) => (x.getAttribute('aria-label') ?? x.textContent)?.trim() === name);
		expect(b, name).toBeDefined();
		b!.click();
		await settle();
	};
	const resetAll = async () => {
		await click(app.cupView!.chip!);
		await click('Reset all');
		expect(toasts().at(-1)!.message).toBe('This cup’s changes reset');
	};
	const undo = async () => {
		toasts().filter((t) => t.action?.label === 'Undo').at(-1)!.action!.run();
		await settle();
	};
	try {
		await settle();
		const own = shot()!;
		await drive(app.setCupValue(CupField.Dose, own.doseG + 1));
		await settle();
		await resetAll();
		expect(shot()).toMatchObject({ doseG: own.doseG, doseChanged: false });
		await undo();
		expect(shot()).toMatchObject({ doseG: own.doseG + 1, doseChanged: true });

		// One value reset, and another set since: the old one isn't set back over it.
		await click(app.cupView!.chip!);
		await click('Reset Dose');
		expect(shot()).toMatchObject({ doseG: own.doseG });
		const offered = toasts().filter((t) => t.action?.label === 'Undo').at(-1)!;
		expect(offered.message).toMatch(/^Dose .* reset$/);
		await drive(app.setCupValue(CupField.BrewTemp, 90));
		await settle();
		await undo();
		expect(toasts().at(-1)!.message).toBe('That has already moved on');
		expect(shot()).toMatchObject({ doseG: own.doseG, doseChanged: false });

		await drive(app.setCupValue(CupField.Dose, own.doseG + 1));
		await settle();
		await resetAll();
		await tap();
		await undo();
		const locked = 'The shot has started, so it can’t change now';
		expect(toasts().at(-2)!.message).toBe(locked);
		expect(toasts().at(-1)).toMatchObject({ message: 'This cup’s changes reset', action: { label: 'Undo' } });
		expect(app.cupView?.chip ?? null).toBeNull();
		await machine(4, 5, 2_000);
		await undo();
		expect(toasts().at(-1)!.message).toBe(locked);
		expect(shot()).toMatchObject({ doseG: own.doseG, doseChanged: false });
	} finally {
		close();
	}
}, 30_000);
