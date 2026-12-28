/**
 * A recipe's dose, yield and milk changed on its own card for one cup (#1494,
 * designs/recipe-this-cup), on the real core: the dose stepper and its line,
 * the rows' sheets, a start they lock at, and the Done card's Save. Its own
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

test('dose, yield and milk change on the card for this cup, until the shot starts', async () => {
	const { app, core, host, settle, big, label, tap, machine, hold, close } = await steamBrew(bootHistoryDb);
	const words = (e: Element | null | undefined) => e?.textContent?.replace(/\s+/g, ' ').trim();
	const q = (sel: string) => (flushSync(), host.querySelector<HTMLElement>(sel));
	const card = () => words(q('[data-testid="shot-dose"]'));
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
	const sheet = () => (flushSync(), [...document.querySelectorAll<HTMLElement>('[role="dialog"]')].find((d) => /Shot yield|Steam milk/.test(d.textContent ?? '')));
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
		expect(card()).toBe('Dose 18.0 g → 36 g 1:2');
		// The milk is set on a run, as in Quick Controls: none is armed yet.
		expect(rows()).toEqual(['Shot Example 36 g ✎', 'Steam Oat 130 g']);
		opens();

		// The line under the dose: Keep holds through another dose, Scale lets go.
		await click('Increase Dose');
		expect(opens()).toBe(1);
		await click('Increase Dose');
		expect(card()).toMatch(/^Dose Typed 19\.0 g → 38 g 1:2 /);
		expect(q('.bd-result')!.classList).toContain('is-changed');
		expect(rows()[0]).toBe('Shot Example 38 g ✎ *');
		await click('Keep 36 g');
		await click('Increase Dose');
		expect(card()).toMatch(/^Dose Typed 19\.5 g → 36 g 1:1\.8/);
		expect(q('.bd-result')!.classList).not.toContain('is-changed');
		await click('Scale to 39 g');
		expect(card()).toContain('→ 39 g 1:2');
		await click('Back to 18 g');
		expect(card()).toBe('Dose 18.0 g → 36 g 1:2');

		// A weigh that comes late: the yield stays the recipe's.
		await weigh(18.4);
		expect(card()).toMatch(/^Dose Weighed 18\.4 g → 36 g/);
		await click('Increase Dose');
		expect(card()).toContain('Typed');
		await weigh(18);

		// The shot's row opens its yield, and Start under it takes no part of
		// the tap that closes it, nor of a double tap.
		opens();
		q('.ms-edit')!.click();
		await settle();
		expect(opens()).toBe(1);
		expect(sheet()?.textContent).toContain('Shot yield');
		await click('Increase Yield', sheet()!);
		expect(rows()[0]).toBe('Shot Example 36.5 g ✎ *');
		await click('Reset', sheet()!);
		expect(rows()[0]).toBe('Shot Example 36 g ✎');
		await click('Increase Yield', sheet()!);
		const start = big();
		expect(label()).toBe('Start');
		const id = app.localRecipeView?.runId ?? null;
		named('Close', sheet()!)!.click();
		flushSync();
		finger().tap(start);
		await vi.advanceTimersByTimeAsync(START_HOLD_MS - 100);
		finger().tap(start);
		await settle();
		expect(app.localRecipeView?.runId ?? null).toBe(id);
		expect(sheet()).toBeUndefined();

		// Start: made with the changes. A change while it starts is refused, in words.
		await click('Increase Dose');
		const made = app.recipeReadyView(JSON.stringify(getRecipeStore().doc(FLAT_WHITE.id)))!.shot!.doseG;
		expect(made).toBeGreaterThan(18);
		await tap();
		expect(app.state.current.shotStarting).toBe(true);
		expect(await app.setRecipeShot({ recipeId: FLAT_WHITE.id, stepId: 's_shot0001', field: CupField.Dose, value: 21 })).toBe('The shot has started, so it can’t change now');
		await machine(4, 5, 12_000);
		expect(q('[data-testid="shot-dose"]')).toBeNull();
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
		await click('Increase Milk', sheet()!);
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
		await click('Save', back);
		expect(doc()[0].doseG).toBe(made);
		expect(q('[data-testid="recipe-done-back"]')).toBeNull();
		expect(getToasts().at(-1)?.message).toBe('Saved to Example flat white');
	} finally {
		close();
	}
}, 30_000);
