/**
 * A recipe's milk set before Start (#1494), on the real core: its row opens the
 * same sheet as once armed, Brew stays on the ready card, Start uses it, and
 * Reset, another pick and its Undo treat it as the rest of the cup. Its own
 * file: the local recipe session is one per module load.
 */
import { vi } from 'vitest';
vi.mock('#lib/shell/phone.svelte.js', () => ({ phoneLayout: { current: true } }));
const { bootHistoryDb } = vi.hoisted(() => ({ bootHistoryDb: vi.fn() }));
vi.mock('#lib/history-db/start.js', async (importOriginal) => ({
	...(await importOriginal<typeof import('#lib/history-db/start.js')>()),
	bootHistoryDb,
	stagedBootActive: () => false
}));

import { afterEach, beforeEach, expect, test } from 'vitest';
import { flushSync } from 'svelte';
import { pickBrewRecipe } from '#lib/brew/load-verdict.js';
import { getBrewSelectionStore } from '#lib/brew/selection.svelte.js';
import { getRecipeStore } from '#lib/brew/recipes.svelte.js';
import { getToasts } from '#lib/components/shared/toast.svelte.js';
import { RunPhase } from '#lib/core/crema-core.js';
import { FLAT_WHITE, steamBrew } from './recipe-steam-kit.js';

beforeEach(() => {
	vi.useFakeTimers();
	// jsdom has none.
	Element.prototype.animate = vi.fn((_: unknown, o: { duration: number }) => {
		const a = { cancel: vi.fn(), onfinish: null as (() => void) | null };
		setTimeout(() => a.onfinish?.(), o.duration);
		return a as unknown as Animation;
	}) as never;
});
afterEach(() => vi.useRealTimers());

test('milk set before Start waits on the ready card, and Start uses it', async () => {
	const { app, host, settle, tap, machine, steam, close } = await steamBrew(bootHistoryDb);
	const words = (e: Element | null | undefined) => e?.textContent?.replace(/\s+/g, ' ').trim();
	const q = (sel: string, on: ParentNode = host) => (flushSync(), on.querySelector<HTMLElement>(sel));
	const milkRow = () => (flushSync(), [...host.querySelectorAll<HTMLElement>('.ms-edit')].find((b) => /steam/i.test(b.getAttribute('aria-label') ?? '')));
	/** The Steam row's amount, when it is drawn as this cup's own. */
	const changed = () => words(milkRow()!.querySelector('.is-changed'));
	const sheet = () => q('.psheet', document);
	const click = async (name: string) => {
		const b = [...sheet()!.querySelectorAll<HTMLButtonElement>('button')].find((b) => (b.getAttribute('aria-label') ?? words(b)) === name);
		expect(b, name).toBeDefined();
		b!.click();
		await settle();
	};
	const open = async () => {
		milkRow()!.click();
		await settle();
		expect(words(sheet())).toContain('Steam milk');
	};
	const shut = async () => {
		await click('Close');
		await settle();
		expect(sheet()).toBeNull();
	};
	const resets = () => [...sheet()!.querySelectorAll('button')].find((b) => words(b) === 'Reset')!.getAttribute('aria-disabled') === 'false';
	/** The ready card, with nothing of a run that is over. */
	const ready = () => {
		expect(q('[data-testid="recipe-run-ready"]')).not.toBeNull();
		expect(q('[data-testid="recipe-run-done"]')).toBeNull();
		expect(q('.rr-actions')).toBeNull();
		expect(q('[data-testid="shot-dose"]')).not.toBeNull();
		expect(host.querySelector('.crema-bigbtn')?.textContent?.trim()).toBe('Start');
	};
	try {
		await settle();
		expect(app.localRecipeView?.runId).toBeUndefined();
		ready();
		await open();
		expect(words(sheet())).toContain('130 g');
		expect(resets()).toBe(false);
		await click('150 g');
		expect(app.localRecipeView?.phase).toBe(RunPhase.Ended);
		expect(app.cupView?.chip).toContain('150 g milk');
		expect(words(sheet())).toContain('150 g milk for this cup · Example flat white’s 130 g milk');
		expect(resets()).toBe(true);
		await shut();
		ready();
		expect(milkRow()!.getAttribute('aria-label')).toContain('150 g');
		expect(changed()).toBe('150 g');

		// Reset, in the sheet and on the chip's list.
		await open();
		await click('Reset');
		expect(app.cupView?.chip ?? null).toBeNull();
		expect(changed()).toBeUndefined();
		expect(resets()).toBe(false);
		// By time: what it steams for is what was set.
		await click('time');
		await click('Increase Steam time');
		const set = app.cupView!.chip!.match(/\d+ s/)![0];
		expect(words(sheet())).toContain(`${set} for this cup`);
		expect(words(q('.qcs-num', sheet()!))).toBe(set.split(' ')[0]);
		expect(changed()).toBe(set);
		await click('milk');
		await click('150 g');
		await shut();
		const chip = app.cupView!.chip!;
		expect(chip).toContain('150 g milk');
		await vi.advanceTimersByTimeAsync(300);
		q('.cup-chip')!.click();
		await settle();
		q('.cup-list button')!.click();
		await settle();
		expect(app.cupView?.chip ?? null).toBeNull();
		ready();
		await open();
		await click('150 g');
		await shut();

		// Seconds that equal the recipe's own, which the milk's time stands in for, are set all the same.
		const { steps: [shot, milk] } = FLAT_WHITE;
		getRecipeStore().putDoc({ ...FLAT_WHITE, steps: [shot, { ...milk, milkG: 200, steamS: 25 }] });
		await app.setSteamStep('', 's_steam001', null);
		await settle();
		await open();
		await click('time');
		expect(words(q('.qcs-num', sheet()!))).not.toBe('25');
		expect(resets()).toBe(false);
		await app.setSteamStep('', 's_steam001', { steamS: 25 });
		await settle();
		expect(words(q('.qcs-num', sheet()!))).toBe('25');
		expect(words(sheet())).toContain('25 s for this cup · Example flat white’s 200 g milk');
		expect(resets()).toBe(true);
		await click('Reset');
		await shut();
		getRecipeStore().putDoc(FLAT_WHITE);
		await settle();
		await open();
		await click('150 g');
		await shut();

		// Another pick clears it, and its Undo brings it back.
		getRecipeStore().putDoc({ ...FLAT_WHITE, id: 'recipe:other', name: 'Another example' });
		expect(pickBrewRecipe('recipe:other')).toBe(true);
		await settle();
		expect(app.cupView?.chip ?? null).toBeNull();
		expect(milkRow()!.getAttribute('aria-label')).toContain('130 g');
		getToasts().findLast((t) => t.action?.label === 'Undo' && /cleared$/.test(t.message))!.action!.run();
		await settle();
		expect(getBrewSelectionStore().recipeId).toBe(FLAT_WHITE.id);
		expect(app.cupView?.chip).toBe(chip);
		expect(milkRow()!.getAttribute('aria-label')).toContain('150 g');
		ready();

		// Start takes it: the Steam step is for 150 g.
		await tap();
		expect(app.localRecipeView?.phase).toBe(RunPhase.Armed);
		expect(app.cupView?.chip).toBe(chip);
		await machine(4, 5, 12_000);
		await machine(2, 0);
		expect(app.localRecipeView?.current).toBe('s_steam001');
		expect(steam.view?.step?.setMilkG).toBe(150);
	} finally {
		close();
	}
}, 30_000);
