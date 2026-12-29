/**
 * Quick Controls on a recipe with one shot before Start (X91), on the real
 * core, with another profile active: it shows the recipe's own numbers, its
 * edits are the recipe's cup's, and what would leave the recipe isn't offered.
 * Its own file: the local recipe session is one per module load.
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
import { getProfileStore } from '#lib/profiles/index.js';
import { blankProfile } from '#lib/profiles/model.js';
import { FLAT_WHITE, steamBrew } from './recipe-steam-kit.js';

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

test('the sheet shows and sets the recipe’s shot, not the active profile', async () => {
	const { app, host, settle, machine, close } = await steamBrew(bootHistoryDb);
	const words = (e: Element | null | undefined) => e?.textContent?.replace(/\s+/g, ' ').trim();
	const sheet = () => (flushSync(), host.querySelector<HTMLElement>('.qsheet')!);
	const isOpen = () => sheet().classList.contains('is-open');
	const quick = () => (flushSync(), host.querySelector<HTMLButtonElement>('.bh-actions [aria-label="Quick Controls"]'));
	const click = async (name: string, root: ParentNode = sheet()) => {
		flushSync();
		const b = [...root.querySelectorAll<HTMLButtonElement>('button')].find((x) => (x.getAttribute('aria-label') ?? words(x)) === name);
		expect(b, `${name} in ${[...root.querySelectorAll('button')].map((x) => x.getAttribute('aria-label') ?? words(x)).join(' | ')}`).toBeDefined();
		b!.click();
		await settle();
		await vi.advanceTimersByTimeAsync(300);
	};
	/** The value of the stepper called `name`. */
	const value = (name: string) => words(sheet().querySelector(`button[aria-label^="${name}: "]`));
	try {
		const profiles = getProfileStore();
		const seg = blankProfile().segments[0];
		const body = (over: object) => ({ ...blankProfile(), dose: 18, yieldOut: 36, segments: [
			{ ...seg, id: 'seg-pre', name: 'Pre-infusion', mode: 'flow' as const, target: 4, time: 8, temp: 92 },
			{ ...seg, id: 'seg-pour', name: 'Pour', mode: 'pressure' as const, target: 9, time: 20, temp: 92 }
		], ...over });
		profiles.save(body({ id: 'profile:example', name: 'Example' }));
		profiles.save({ ...body({ id: 'profile:active', name: 'Example active', dose: 14, yieldOut: 30, pinned: true }), segments: body({}).segments.map((s) => ({ ...s, temp: 86, time: 3 })) });
		profiles.setActive('profile:active');
		const active = JSON.stringify(profiles.get('profile:active'));
		const [shot] = FLAT_WHITE.steps;
		getRecipeStore().putDoc({ ...FLAT_WHITE, id: 'recipe:long', name: 'Example long', steps: [
			{ ...shot, doseG: 17, yieldTarget: { mode: 'grams', value: 34 }, tempOffsetC: 1 },
			{ id: 's_water001', kind: 'water', amount: { mode: 'timesShot', value: 3 }, tempC: 90 }
		] });
		getBrewSelectionStore().pickRecipe('recipe:long');
		await settle();

		// A recipe with a shot and no steam has the button, beside its own edit.
		expect(words(host.querySelector('.bh-actions'))).toContain('Edit recipe');
		quick()!.click();
		await settle();
		expect(isOpen()).toBe(true);
		expect(app.localRecipeView?.runId ?? null).toBeNull();
		expect(value('Dose')).toBe('17.0');
		expect(value('Yield')).toBe('34.0');
		expect(value('Brew temperature')).toBe('93.0');
		expect(sheet().querySelector('.is-overridden')).toBeNull();
		await click('pre-infuse');
		expect(value('Pre-infusion')).toBe('8');
		await click('temp', sheet().querySelectorAll('.qsheet-g-grid > div')[2]);

		// Nothing that leaves the recipe, or says other water than its own.
		expect(sheet().querySelector('.qfstrip')!.textContent).not.toContain('Example active');
		const cards = words(sheet().querySelector('.qsheet-g-grid'))!;
		expect(cards).toContain('Flush');
		expect(cards).not.toMatch(/Steam|water/i);
		expect(sheet().querySelector('.qcs-dot')).toBeNull();
		const follows = () => words(sheet().querySelector('[data-testid="shot-follows"]'));
		expect(follows()).toBe('As in the recipe Hot water 102 g · 136 g in the cup');

		// The recipe's cup, measured from the recipe's own temperature.
		await click('Increase Dose');
		await click('Increase Brew temperature');
		expect(sheet().textContent).toContain('+0.5 °C from recipe');
		expect(app.resolvedCup).toMatchObject({ dose: { value: 17.5 }, yieldG: { value: 35 }, brewTemp: { value: 93.5 } });
		expect(follows()).toBe('Yield follows: 35 g · 1:2 Keep 34 g Back to 17 g Hot water 105 g · 140 g in the cup');
		expect(app.cupIsRecipes()).toBe(true);
		await click("Reset brew temperature to the recipe's 93.0 °C");
		expect(app.resolvedCup?.brewTemp.value).toBe(93);

		// Limited water is said there.
		await app.setCupValue(CupField.Yield, 90);
		await settle();
		expect(follows()).toContain('3 × the shot is 270 g · limited to 250 g');

		// The profile has none of it.
		getBrewSelectionStore().clearRecipe();
		await settle();
		expect(app.resolvedCup).toMatchObject({ dose: { value: 14, from: 'profile' }, yieldG: { value: 30 } });
		expect(JSON.stringify(profiles.get('profile:active'))).toBe(active);
		expect(isOpen()).toBe(false);

		// Started on the DE1 itself, it closes and isn't offered. The page's own Start is under it.
		getBrewSelectionStore().pickRecipe('recipe:long');
		await settle();
		quick()!.click();
		await settle();
		expect(isOpen()).toBe(true);
		await machine(4, 5, 2_000);
		expect(quick()).toBeNull();
		expect(isOpen()).toBe(false);
	} finally {
		close();
	}
}, 30_000);
