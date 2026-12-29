/**
 * A built-in recipe's dose for one cup on a phone (#1494), on the real core:
 * the Done card's Save asks a name for a copy,
 * and a recipe with two shots, or a hand brew, has no such editors. Its own
 * file: the local recipe session is one per module load.
 */
import { vi } from 'vitest';
vi.mock('#lib/shell/phone.svelte.js', () => ({ phoneLayout: { current: true } }));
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
import { phoneBarConfig } from '#lib/shell/phone-bar.svelte.js';
import { getProfileStore } from '#lib/profiles/index.js';
import { RunActionKind, RunPhase } from '#lib/core/crema-core.js';
import { drive } from '#lib/state/local-recipe-kit.js';
import { getRecipeStore } from '#lib/brew/recipes.svelte.js';
import { getBrewSelectionStore } from '#lib/brew/selection.svelte.js';
import { FLAT_WHITE, steamBrew } from './recipe-steam-kit.js';

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

// jsdom has no Web Animations: the sheet's slide takes its time and ends.
Element.prototype.animate = vi.fn((_frames: unknown, options: { duration?: number }) => {
	const run = { cancel: vi.fn(), finish: vi.fn(), onfinish: null as (() => void) | null };
	setTimeout(() => run.onfinish?.(), options.duration ?? 0);
	return run as unknown as Animation;
}) as unknown as typeof Element.prototype.animate;

const ESPRESSO = 'builtin:drink-espresso';

test('on a phone, a built-in made with another dose saves as a copy with a name', async () => {
	const { app, host, settle, tap, machine, close } = await steamBrew(bootHistoryDb);
	const words = (e: Element | null | undefined) => e?.textContent?.replace(/\s+/g, ' ').trim();
	const q = (sel: string) => (flushSync(), host.querySelector<HTMLElement>(sel));
	const barActions = () => (flushSync(), (phoneBarConfig()?.actions ?? []).map((a) => (typeof a === 'string' ? a : a.id)));
	const pick = async (id: string) => {
		getBrewSelectionStore().pickRecipe(id);
		await settle();
	};
	const store = getRecipeStore();
	const shotOf = (id: string) => (store.doc(id) as unknown as typeof FLAT_WHITE).steps.find((s) => s.kind === 'shot') as { doseG?: number };
	const V60 = 'builtin:hoffmann-1-cup-v60';
	try {
		// Two shots, or a hand brew: no editor of a shot.
		store.putDoc({ ...FLAT_WHITE, id: 'recipe:two', name: 'Two shots', steps: [FLAT_WHITE.steps[0], { ...FLAT_WHITE.steps[0], id: 's_shot0002' }] });
		for (const id of ['recipe:two', V60]) {
			await pick(id);
			expect(q('[data-testid="recipe-run-ready"]'), id).not.toBeNull();
			expect(q('[data-testid="shot-line"]'), id).toBeNull();
			expect(barActions(), id).not.toContain('quick');
			expect(q('.ms-edit'), id).toBeNull();
		}

		// A recipe that only steams keeps its milk in Quick Controls (#1494 is for one shot).
		store.putDoc({ ...FLAT_WHITE, id: 'recipe:steam', name: 'Only milk', steps: [{ id: 's_prep0001', kind: 'instruction', body: 'Fill the jug' }, FLAT_WHITE.steps[1]] });
		await pick('recipe:steam');
		await tap();
		expect(app.localRecipeView?.phase).toBe(RunPhase.Running);
		expect(q('.ms-step')).not.toBeNull();
		expect(q('.ms-edit')).toBeNull();
		await drive(app.localRecipeHandAction({ runId: app.localRecipeView!.runId!, action: RunActionKind.End }));
		await settle();

		// A hand brew with a shot has its dose row, and the shot its line: the chip is on the row, once.
		const v60 = store.doc(V60) as unknown as typeof FLAT_WHITE;
		store.putDoc({ ...v60, id: 'recipe:mixed', name: 'Example pour and shot', steps: [...v60.steps, FLAT_WHITE.steps[0]] });
		await pick('recipe:mixed');
		q('[data-testid="brew-dose"] [aria-label^="Increase"]')!.click();
		await settle();
		expect(app.cupView?.chip).toBeTruthy();
		expect(q('[data-testid="shot-line"]')).not.toBeNull();
		expect([...host.querySelectorAll('.cup-chip')].map((c) => c.closest('[data-testid]')?.getAttribute('data-testid'))).toEqual(['brew-dose']);

		getProfileStore().setActive('profile:example');
		await pick(ESPRESSO);
		// It pulls the profile on Brew.
		const own = shotOf(ESPRESSO);
		const line = () => words(q('[data-testid="shot-line"]'));
		const card = line();
		// It is where the shot's numbers were, not beside them.
		expect(q('.pready-target')).toBeNull();
		// A recipe of a shot alone has Quick Controls, and its line opens them.
		expect(barActions()).toContain('quick');
		q('[data-testid="shot-line"]')!.click();
		await settle();
		const sheet = () => (flushSync(), document.querySelector<HTMLElement>('.psheet'))!;
		expect(words(sheet())).toContain('Quick Controls For this cup only.');
		// No steam of its own to set, and no yield dot.
		expect(sheet().textContent).not.toContain('Steam');
		expect(sheet().querySelector('.qcs-dot')).toBeNull();
		sheet().querySelector<HTMLButtonElement>('[aria-label="Increase Dose"]')!.click();
		await settle();
		expect(line()).not.toBe(card);
		expect(words(sheet())).toMatch(/Yield follows: .* Keep .* Back to /);
		sheet().querySelector<HTMLButtonElement>('[aria-label="Close"]')!.click();
		await settle();
		// The chip is over the card, once.
		expect([...host.querySelectorAll('.cup-chip')].map((c) => c.closest('.pready') !== null)).toEqual([false]);
		await tap();
		await machine(4, 5, 12_000);
		expect(q('[data-testid="shot-dose-locked"]')?.textContent).toBeTruthy();
		expect(barActions()).not.toContain('quick');
		await machine(2, 0);

		const back = q('[data-testid="recipe-done-back"]')!;
		promptDialog.mockResolvedValue('Example big espresso');
		back.querySelector('button')!.click();
		await settle();
		expect(promptDialog.mock.calls[0][0]).toMatchObject({ message: 'Recipe name:' });
		const copy = getBrewSelectionStore().recipeId!;
		expect(copy).not.toBe(ESPRESSO);
		expect(store.doc(copy)?.name).toBe('Example big espresso');
		expect(shotOf(copy).doseG).toBeGreaterThan(17);
		expect(shotOf(ESPRESSO)).toEqual(own);
		// Its card stays, though the copy is picked now.
		expect(q('[data-testid="recipe-run-done"]')).not.toBeNull();
		expect(q('[data-testid="recipe-done-back"]')).toBeNull();
	} finally {
		close();
	}
}, 30_000);
