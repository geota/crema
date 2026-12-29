/**
 * A recipe's dose, yield and milk changed from Brew for one cup (#1494,
 * designs/recipe-this-cup), on the real core: the line over the steps, Quick
 * Controls and the milk's sheet, a start they lock at, and the Done card's Save. Its own
 * file: the local recipe session is one per module load.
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
import { CupField, RunPhase } from '#lib/core/crema-core.js';
import { DOUBLE_TAP_MS, START_HOLD_MS } from '#lib/brew/press-guard.js';
import { getRecipeStore } from '#lib/brew/recipes.svelte.js';
import { getBrewSelectionStore } from '#lib/brew/selection.svelte.js';
import { getToasts } from '#lib/components/shared/toast.svelte.js';
import { drive } from '#lib/state/local-recipe-kit.js';
import { finger } from '#lib/testing/pointers.js';
import { FLAT_WHITE, steamBrew } from './recipe-steam-kit.js';

// jsdom has no Web Animations: the sheet's slide takes its time and ends.
Element.prototype.animate = vi.fn((_frames: unknown, options: { duration?: number }) => {
	const run = { cancel: vi.fn(), finish: vi.fn(), onfinish: null as (() => void) | null };
	setTimeout(() => run.onfinish?.(), options.duration ?? 0);
	return run as unknown as Animation;
}) as unknown as typeof Element.prototype.animate;

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

test('dose, yield and milk change for this cup, until the shot starts', async () => {
	const { app, core, host, settle, big, label, tap, machine, hold, close } = await steamBrew(bootHistoryDb);
	const words = (e: Element | null | undefined) => e?.textContent?.replace(/\s+/g, ' ').trim();
	const q = (sel: string) => (flushSync(), host.querySelector<HTMLElement>(sel));
	/** The shot's line; its changed numbers. */
	const card = () => words(q('[data-testid="shot-line"]'));
	const changed = () => (flushSync(), [...host.querySelectorAll('[data-testid="shot-line"] .is-changed')].map(words));
	const quick = () => (flushSync(), host.querySelector<HTMLElement>('.qsheet.is-open'));
	/** The sheet's line under the dose. */
	const follows = () => words(quick()!.querySelector('[data-testid="shot-follows"]'));
	const named = (name: string, root: ParentNode = document) =>
		(flushSync(), [...root.querySelectorAll<HTMLButtonElement>('button')].find((b) => (b.getAttribute('aria-label') ?? words(b)) === name));
	const click = async (name: string, root: ParentNode = document) => {
		const b = named(name, root);
		expect(b, `${name} in ${[...root.querySelectorAll('button')].map((x) => x.getAttribute('aria-label') ?? words(x)).join(' | ')}`).toBeDefined();
		b!.click();
		await settle();
		await vi.advanceTimersByTimeAsync(DOUBLE_TAP_MS);
	};
	/** The step rows, with those that open an editor. */
	const rows = () => (flushSync(), [...host.querySelectorAll('.ms-step')].map((r) => `${words(r)}${r.querySelector('.ms-edit') ? ' ✎' : ''}${r.querySelector('.is-changed') ? ' *' : ''}`));
	const sheet = () => (flushSync(), [...document.querySelectorAll<HTMLElement>('[role="dialog"]')].find((d) => /Steam milk/.test(d.textContent ?? '')));
	const doc = () => (getRecipeStore().doc(FLAT_WHITE.id) as unknown as typeof FLAT_WHITE).steps;
	const opened = vi.spyOn(core, 'recipeEditorOpened');
	const opens = () => opened.mock.calls.splice(0).length;
	const weigh = async (g: number) => {
		await hold(0, 2_000);
		await hold(g, 4_000);
		expect(core.doseFollow().cupOfferG).toBeCloseTo(g, 1);
		await drive(app.useCupWeightAsDose());
		await settle();
	};
	try {
		await settle();
		expect(card()).toBe('18 g → 36 g · 1:2');
		expect(changed()).toEqual([]);
		expect(rows()).toEqual(['Shot Example 36 g ✎', 'Steam Oat 130 g ✎']);
		// Over the steps, in their card; no dose card of its own.
		expect(q('.ms [data-testid="shot-line"]')).not.toBeNull();
		expect(q('.crema-target')).toBeNull();
		opens();

		// The line opens Quick Controls on the recipe's own dose.
		await click('Change shot dose, 18 grams');
		expect(opens()).toBe(1);
		expect(quick()).not.toBeNull();
		expect(follows()).toBe('As in the recipe');
		// Under the dose: Keep holds through another dose, Scale lets go.
		await click('Increase Dose', quick()!);
		await click('Increase Dose', quick()!);
		expect(card()).toBe('19 g → 38 g · 1:2');
		expect(changed()).toEqual(['19 g', '38 g', '1:2']);
		expect(follows()).toBe('Yield follows: 38 g · 1:2 Keep 36 g Back to 18 g');
		expect(rows()[0]).toBe('Shot Example 38 g ✎ *');
		// The chip is in the recipe's header, in its last line's place: no row of its own.
		expect(words(q('.bh-header .cup-chip'))).toBe('This cup · 19 g · 38 g');
		expect(q('.cup-chip-row')).toBeNull();
		await click('Keep 36 g', quick()!);
		await click('Increase Dose', quick()!);
		expect(card()).toBe('19.5 g → 36 g · 1:1.8');
		expect(changed()).toEqual(['19.5 g']);
		await click('Scale to 39 g', quick()!);
		expect(card()).toBe('19.5 g → 39 g · 1:2');
		// A double tap on Keep takes no part of what comes in its place.
		finger().tap(named('Keep 36 g', quick()!)!);
		await settle();
		expect(card()).toBe('19.5 g → 36 g · 1:1.8');
		finger().tap(named('Scale to 39 g', quick()!)!);
		await settle();
		expect(card()).toBe('19.5 g → 36 g · 1:1.8');
		await vi.advanceTimersByTimeAsync(DOUBLE_TAP_MS);
		await click('Back to 18 g', quick()!);
		expect(card()).toBe('18 g → 36 g · 1:2');

		// A weigh that comes late: the yield stays the recipe's, and it is no change of the person's.
		await weigh(18.4);
		expect(card()).toBe('18.4 g → 36 g · 1:2 Weighed');
		expect(changed()).toEqual([]);
		expect(follows()).toMatch(/^Weighed · Yield stays 36 g/);
		await click('Increase Dose', quick()!);
		expect(card()).not.toContain('Weighed');
		await weigh(18);
		// Closed, the focus is on what opened it.
		await click('Close', quick()!);
		expect(quick()).toBeNull();
		expect(document.activeElement).toBe(q('[data-testid="shot-line"]'));

		// The shot's row opens it too, on the dose, and Start under it takes no
		// part of the tap that closes it, nor of a double tap.
		opens();
		q('.ms-edit')!.click();
		await settle();
		expect(opens()).toBe(1);
		expect(named('Increase Dose', quick()!)).toBeDefined();
		// The way the yield is held alone is a change too: 1:x, still 36 g.
		await click('1:x', quick()!);
		expect(app.cupView?.chip).toBe('This cup · 1:2');
		await click('Reset', quick()!);
		expect(app.cupView?.chip ?? null).toBeNull();
		await click('Increase Yield', quick()!);
		expect(rows()[0]).toBe('Shot Example 36.5 g ✎ *');
		// The milk too, before Start; Reset puts all of it back.
		await click('150 g', quick()!);
		expect(rows()[1]).toMatch(/150 g ✎ \*$/);
		await click('Reset', quick()!);
		expect(rows()).toEqual(['Shot Example 36 g ✎', 'Steam Oat 130 g ✎']);
		await click('Increase Yield', quick()!);
		const start = big();
		expect(label()).toBe('Start');
		const id = app.localRecipeView?.runId ?? null;
		named('Close', quick()!)!.click();
		flushSync();
		finger().tap(start);
		await vi.advanceTimersByTimeAsync(START_HOLD_MS - 100);
		finger().tap(start);
		await settle();
		expect(app.localRecipeView?.runId ?? null).toBe(id);
		expect(quick()).toBeNull();

		// The same tap on the backdrop, over the page's own Hot water.
		const asked = vi.spyOn(app, 'requestMachineState').mockResolvedValue(undefined as never);
		const water = () => named('Start Hot water', host)!;
		for (const wait of [270, START_HOLD_MS - 300]) {
			await vi.advanceTimersByTimeAsync(START_HOLD_MS);
			q('.ms-edit')!.click();
			await settle();
			finger().tap(q('.qsheet-scrim')!);
			await vi.advanceTimersByTimeAsync(wait);
			finger().tap(water());
			expect(asked).not.toHaveBeenCalled();
		}
		// The focus is on the row that opened it.
		expect(document.activeElement).toBe(q('.ms-edit'));
		await vi.advanceTimersByTimeAsync(START_HOLD_MS);
		finger().tap(water());
		expect(asked).toHaveBeenCalledOnce();
		asked.mockRestore();
		await settle();

		// Start: made with the changes. A change while it starts is refused,
		// in words.
		await click('Change shot dose, 18 grams');
		await click('Increase Dose', quick()!);
		const made = app.recipeReadyView(JSON.stringify(getRecipeStore().doc(FLAT_WHITE.id)))!.shot!.doseG;
		expect(made).toBeGreaterThan(18);
		await click('Close', quick()!);
		await tap();
		expect(app.state.current.shotStarting).toBe(true);
		expect(await app.setRecipeShot({ recipeId: FLAT_WHITE.id, stepId: 's_shot0001', field: CupField.Dose, value: 21 })).toBe('The shot has started, so it can’t change now');
		await machine(4, 5, 12_000);
		expect(q('[data-testid="shot-line"]')).toBeNull();
		expect(host.querySelector('.ms-edit')).toBeNull();
		const locked = app.localRecipeView!.shot!;
		expect(locked).toMatchObject({ open: false, doseG: made });
		expect(locked.lockedLine).toBeTruthy();
		expect(words(host)).toContain(locked.lockedLine);
		await machine(2, 0);
		// On the step page, the milk to come can still change.
		expect(words(q('[data-testid="shot-dose-locked"]'))).toBe(locked.lockedLine);
		expect(rows().map((r) => r.includes('✎'))).toEqual([false, true]);
		// The milk's row, with Quick Controls' own stepper.
		opens();
		q('.ms-edit')!.click();
		await settle();
		expect(opens()).toBe(1);
		expect(sheet()?.textContent).toContain('Steam milk');
		// This cup's milk and time only: nothing there is kept.
		expect([...sheet()!.querySelectorAll('.qsplit button')].map(words)).toEqual(['milk', 'time']);
		const saved = JSON.stringify(localStorage);
		await click('Increase Milk', sheet()!);
		await click('time', sheet()!);
		await click('milk', sheet()!);
		expect(JSON.stringify(localStorage)).toBe(saved);
		expect(rows()[1]).toMatch(/ ✎ \*$/);
		await click('Close', sheet()!);

		// Quick Controls edits them too.
		await click('Quick Controls');
		expect(opens()).toBe(1);
		await click('Close', q('.qsheet')!);

		await tap();
		await machine(5, 7, 30_000);
		expect(host.querySelector('.ms-edit')).toBeNull();
		await machine(2, 0);

		// Done: what was changed, and Save on its card.
		expect(app.localRecipeView?.phase).toBe(RunPhase.Armed);
		const back = q('[data-testid="recipe-done-back"]')!;
		expect(words(back)).toMatch(/^Back to 18 g → 36 g.* for next cup Save$/);
		expect(host.textContent!.split('for next cup')).toHaveLength(2);
		// The line is there while the core has that cup: past its card, which fades after a minute.
		const kept = () => app.recipeDoneSave(getRecipeStore().doc(FLAT_WHITE.id)) !== null;
		expect(kept()).toBe(true);
		await vi.advanceTimersByTimeAsync(61_000);
		await app.refreshCup();
		expect(kept()).toBe(true);
		expect(words(q('[data-testid="recipe-done-back"]'))).toBe(words(back));
		// The core has let go of it since the line was drawn: said, and nothing saved.
		const gone = vi.spyOn(app, 'recipeDoneSave').mockReturnValue(null);
		await click('Save', back);
		expect(getToasts().at(-1)?.message).toBe('That cup can’t be saved any more');
		expect(doc()[0].doseG).toBe(18);
		gone.mockRestore();
		await click('Save', q('[data-testid="recipe-done-back"]')!);
		expect(doc()).toMatchObject([{ doseG: made }, { milkG: 135 }]);
		expect(getToasts().at(-1)?.message).toBe('Saved to Example flat white');
		// Nothing is left to go back to, the milk included.
		expect(q('[data-testid="recipe-run-done"]')!.textContent).not.toContain('Back to');
		expect(kept()).toBe(false);

		// Another pick takes the old card with it.
		getRecipeStore().putDoc({ ...FLAT_WHITE, id: 'recipe:other', name: 'Another example' });
		getBrewSelectionStore().pickRecipe('recipe:other');
		await settle();
		expect(q('[data-testid="recipe-run-done"]')).toBeNull();
		expect(card()).toBe('18 g → 36 g · 1:2');
	} finally {
		close();
	}
}, 30_000);
