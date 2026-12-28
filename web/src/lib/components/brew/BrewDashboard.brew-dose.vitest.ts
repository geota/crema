/**
 * A dose typed for a hand brew recipe on Brew (#1215, designs/brew-dose), on
 * the real core: the pours follow it, "Keep" keeps the recipe's water, Save on
 * a built-in makes a copy, and picking another recipe can be undone. Its own
 * file: the local recipe session is one per module load.
 */
import { vi } from 'vitest';
vi.mock('#lib/shell/phone.svelte.js', () => ({ phoneLayout: { current: false } }));
const { bootHistoryDb, promptDialog } = vi.hoisted(() => ({ bootHistoryDb: vi.fn(), promptDialog: vi.fn() }));
vi.mock('#lib/history-db/start.js', async (importOriginal) => ({
	...(await importOriginal<typeof import('#lib/history-db/start.js')>()),
	bootHistoryDb,
	stagedBootActive: () => false
}));
vi.mock('#lib/components/shared/confirm-dialog.svelte.js', async (importOriginal) => ({
	...(await importOriginal<typeof import('#lib/components/shared/confirm-dialog.svelte.js')>()),
	promptDialog
}));

import { afterEach, beforeEach, expect, test } from 'vitest';
import { flushSync } from 'svelte';
import { RunPhase } from '#lib/core/crema-core.js';
import { DOUBLE_TAP_MS } from '#lib/brew/press-guard.js';
import { getRecipeStore } from '#lib/brew/recipes.svelte.js';
import { getBrewSelectionStore } from '#lib/brew/selection.svelte.js';
import { getToasts } from '#lib/components/shared/toast.svelte.js';
import { FLAT_WHITE, steamBrew } from './recipe-steam-kit.js';

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

const V60 = 'builtin:hoffmann-1-cup-v60';

test('a typed dose scales the pours, and Save on a built-in makes your own copy', async () => {
	const { app, host, settle, tap, close } = await steamBrew(bootHistoryDb);
	const card = () => (flushSync(), host.querySelector('[data-testid="brew-dose"]')?.textContent?.replace(/\s+/g, ' ').trim());
	const named = (name: string) =>
		(flushSync(), [...host.querySelectorAll<HTMLButtonElement>('button')].find((b) => (b.getAttribute('aria-label') ?? b.textContent)?.replace(/\s+/g, ' ').trim() === name));
	const click = async (name: string) => {
		const b = named(name);
		expect(b, name).toBeDefined();
		b!.click();
		await settle();
	};
	const pick = async (id: string) => {
		getBrewSelectionStore().pickRecipe(id);
		await settle();
	};
	const chip = async () => {
		expect(app.cupView?.chip).toBeTruthy();
		await click(app.cupView!.chip!);
	};
	const store = getRecipeStore();
	const water = (id: string) => (store.doc(id) as unknown as { brew: { doseG: number; water: { value: number } } }).brew;
	try {
		await pick(V60);
		const own = water(V60);
		expect([own.doseG, own.water.value]).toEqual([15, 250]);
		expect(card()).toBe('Dose 15.0 g');

		expect(await app.setBrewDose(V60, 20)).toBeNull();
		await settle();
		expect(card()).toContain('Typed');
		expect(card()).toContain('333 g');
		await click('Keep 250 g');
		expect(card()).toContain('Scale to 333 g');
		// Not a double tap on Keep.
		await vi.advanceTimersByTimeAsync(DOUBLE_TAP_MS);
		await click('Scale to 333 g');

		// With a shot too, its header has no words of its own: the line is there, for the chip.
		const v60 = store.doc(V60) as unknown as typeof FLAT_WHITE;
		store.putDoc({ ...v60, id: 'recipe:mixed', name: 'Example pour and shot', steps: [...v60.steps, FLAT_WHITE.steps[0]] });
		await pick('recipe:mixed');
		const line = () => (flushSync(), host.querySelector('.bh-block-profile .bh-meta'));
		expect(line()?.textContent).toBe('\u00a0');
		await app.setBrewDose('recipe:mixed', 20);
		await settle();
		expect(host.querySelectorAll('.cup-chip')).toHaveLength(1);
		expect(host.querySelector('.bh-header .cup-chip')).not.toBeNull();
		expect(line()).not.toBeNull();
		await pick(V60);
		expect(await app.setBrewDose(V60, 20)).toBeNull();
		await settle();

		// Another recipe: the dose ends with the pick, and Undo brings both back.
		await pick(FLAT_WHITE.id);
		expect(app.cupView?.brewItem ?? null).toBeNull();
		getToasts().at(-1)!.action!.run();
		await settle();
		expect(getBrewSelectionStore().runnerRecipe?.id).toBe(V60);
		expect(card()).toContain('333 g');

		// ↺ and its Undo.
		await chip();
		await click(`Reset ${app.cupView!.brewItem!.label}`);
		expect(card()).toBe('Dose 15.0 g');
		getToasts().at(-1)!.action!.run();
		await settle();
		expect(card()).toContain('333 g');

		// Save asks for a name; the built-in stays as it was.
		const toasts = getToasts().length;
		promptDialog.mockResolvedValue('Example big V60');
		await chip();
		await click([...host.querySelectorAll('.cup-actions button')].at(-1)!.textContent!.trim());
		const copy = store.all.find((r) => r.name === 'Example big V60')!;
		expect(promptDialog.mock.calls[0][0]).toMatchObject({ message: 'Recipe name:' });
		expect(water(copy.id)).toMatchObject({ doseG: 20, water: { value: 333 } });
		expect(water(V60)).toEqual(own);
		expect(getBrewSelectionStore().runnerRecipe?.id).toBe(copy.id);
		expect(card()).toBe('Dose 20.0 g');
		expect(app.cupView?.brewItem ?? null).toBeNull();
		expect(getToasts().slice(toasts).map((t) => t.message)).toEqual(['Saved “Example big V60”']);

		// Begun, the dose stays: the core says why, and input goes on.
		await app.setBrewDose(copy.id, 22);
		await tap();
		if (app.localRecipeView?.phase === RunPhase.Armed) await tap();
		expect(app.localRecipeView?.phase).toBe(RunPhase.Running);
		expect(card()).toBeUndefined();
		expect(host.querySelector('[data-testid="brew-dose-locked"]')?.textContent).toBe('Coffee 22 g · typed for this cup');
		expect(await app.setBrewDose(copy.id, 25)).toBeTruthy();
		await settle();
		expect(app.localRecipeView?.phase).toBe(RunPhase.Running);
		expect(app.localRecipeView?.brewDose?.g).toBe(22);
	} finally {
		close();
	}
}, 30_000);
