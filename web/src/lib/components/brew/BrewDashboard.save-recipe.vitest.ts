/**
 * Brew's Save with a recipe armed (settings-layering §2.9, #1390), on the
 * real core: this cup's dials and milk go to the recipe's own steps, the cup
 * being made keeps them, and the next one is the recipe as saved. Its own
 * file: the local recipe session is one per module load.
 */
import { vi } from 'vitest';
vi.hoisted(() => vi.stubEnv('VITE_RECIPE_BOOT', '1'));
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
import { getRecipeStore } from '#lib/brew/recipes.svelte.js';
import { getToasts } from '#lib/components/shared/toast.svelte.js';
import { getProfileStore } from '#lib/profiles/index.js';
import { drive } from '#lib/state/local-recipe-kit.js';
import { FLAT_WHITE, steamBrew } from './recipe-steam-kit.js';

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

test('Save puts this cup on the recipe, and the next cup is made with it', async () => {
	const { app, host, steam, settle, text, tap, machine, close } = await steamBrew(bootHistoryDb);
	const buttons = (root: ParentNode = host) => (flushSync(), [...root.querySelectorAll<HTMLButtonElement>('button')]);
	const named = (name: string) => buttons().find((b) => (b.getAttribute('aria-label') ?? b.textContent)?.replace(/\s+/g, ' ').trim() === name);
	const click = async (name: string) => {
		const b = named(name);
		expect(b, name).toBeDefined();
		expect(b!.disabled, name).toBe(false);
		b!.click();
		await settle();
	};
	const undo = async () => {
		flushSync();
		const last = getToasts().at(-1)!;
		last.action!.run();
		await settle();
		return last.message;
	};
	const steps = () => (getRecipeStore().doc(FLAT_WHITE.id) as unknown as typeof FLAT_WHITE).steps as unknown as Record<string, unknown>[];
	const mine = JSON.stringify(getProfileStore().get('profile:example'));
	const dial = async (g: number) => {
		await drive(app.setCupValue(CupField.Yield, g));
		await settle();
	};
	try {
		// The shot is pulled with 40 g, and the milk set to 150 g.
		await tap();
		await dial(40);
		await machine(4, 5, 12_000);
		await click('150 g');
		expect(named('Save as new…')).toBeUndefined();
		expect(named('Save to profile instead…')).toBeDefined();
		await click('Save to Example flat white');
		expect(steps()[0].yieldTarget).toMatchObject({ value: 40 });
		expect(steps()[1].milkG).toBe(150);
		// This cup still has them, and nothing says they are only its own.
		expect(app.resolvedCup?.yieldG.value).toBe(40);
		expect(steam.view?.step?.setMilkG ?? null).toBeNull();
		expect(host.querySelector('.qsheet .cup-line')!.textContent).toContain('Example flat white’s 150 g milk');
		expect(app.cupView?.chip ?? null).toBeNull();
		expect(host.querySelector('.qsheet')!.textContent).not.toContain('Save to ');

		await machine(2, 0);
		await tap();
		await machine(5, 7, 30_000);
		await machine(2, 0);
		// Done: the next cup.
		expect(app.localRecipeView?.phase).toBe(RunPhase.Armed);
		expect(text()).not.toContain('for next cup');
		expect(app.resolvedCup?.yieldG.value).toBe(40);
		const milk = app.localRecipeView!.steps[1].detail;
		expect(milk).toMatchObject({ content: { milkG: 150 } });
		expect(JSON.stringify(getProfileStore().get('profile:example'))).toBe(mine);

		// Undo puts the recipe back, and the change is this cup's again.
		await dial(44);
		await click('Save to Example flat white');
		expect(steps()[0].yieldTarget).toMatchObject({ value: 44 });
		expect(await undo()).toBe('Saved to Example flat white');
		expect(steps()[0].yieldTarget).toMatchObject({ value: 40 });
		expect(app.resolvedCup?.yieldG.value).toBe(44);
		expect(app.cupView?.chip).toBe('This cup · 44 g');

		// Edited since the Save: the edit stands, and so does this cup.
		await click('Save to Example flat white');
		const store = getRecipeStore();
		store.putDoc({ ...store.doc(FLAT_WHITE.id)!, notes: 'Oat only' });
		await undo();
		expect(steps()[0].yieldTarget).toMatchObject({ value: 44 });
		expect(store.doc(FLAT_WHITE.id)!.notes).toBe('Oat only');
		expect(app.resolvedCup?.yieldG.value).toBe(44);

		// Asked for, the profile gets it and the recipe doesn't.
		await dial(48);
		await click('Save to profile instead…');
		expect(getProfileStore().get('profile:example')!.yieldOut).toBe(48);
		expect(steps()[0].yieldTarget).toMatchObject({ value: 44 });
	} finally {
		close();
	}
}, 30_000);
