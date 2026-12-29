/**
 * A recipe's Steam step set for this cup from the Steam card (#1207), on the
 * real core: the milk or the time is this cup's, the person's own steam time
 * is never written, and a run the core changes by itself after a scale
 * reading is stored and shown without a tap.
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
import { RunActionKind } from '#lib/core/crema-core.js';
import type { CaptureCheckpoint } from '#lib/history-db/recipe-capture.js';
import type { RecipeCaptureCoordinator } from '#lib/history/recipe-capture.js';
import { getSettingsStore } from '#lib/settings/index.js';
import { drive, saved } from '#lib/state/local-recipe-kit.js';
import { JUG_G, steamBrew } from './recipe-steam-kit.js';

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

test('the Steam card sets this cup, and a weigh after it is stored with no tap', async () => {
	const { app, core, host, tab, steam, settle, text, label, tap, machine, hold, close } = await steamBrew(bootHistoryDb);
	const { localRecipe: recipe } = app as unknown as { localRecipe: RecipeCaptureCoordinator };
	const own = vi.spyOn(core, 'setSteamTime');
	const ownS = getSettingsStore().current.qcSteamTimeS;
	const card = () => (flushSync(), host.querySelector<HTMLElement>('.qsheet .cup-line')!.parentElement!);
	const click = async (name: string) => {
		flushSync();
		[...card().querySelectorAll('button')].find((b) => (b.getAttribute('aria-label') ?? b.textContent)?.trim() === name)!.click();
		await settle();
	};
	const line = () => card().querySelector('.cup-line')!.textContent?.trim();
	const quick = () => (flushSync(), host.querySelector<HTMLButtonElement>('[aria-label="Quick Controls"]'));
	const sheetOpen = () => (flushSync(), host.querySelector('.qsheet.is-open') !== null);
	/** What a restart would find of the step. */
	const stored = async () => {
		await saved(app);
		const { sessionJson } = await drive(tab.client.once<CaptureCheckpoint>('recipeCaptureCheckpoint'));
		return (JSON.parse(sessionJson) as { run: { run: { steps: { steamInput?: unknown }[] } } }).run.run.steps[1].steamInput;
	};
	try {
		await tap();
		await machine(4, 5, 12_000);
		// Beside "Edit recipe" while the Steam step is to come. Set while the shot runs.
		expect(host.querySelector('.bh-actions')!.textContent).toContain('Edit recipe');
		quick()!.click();
		expect(sheetOpen()).toBe(true);
		expect(line()).toBe('Example flat white’s 130 g milk · 28 s');
		expect(card().querySelector('.is-overridden')).toBeNull();
		await click('Increase Milk');
		expect(line()).toBe('135 g milk for this cup · Example flat white’s 130 g milk');
		expect(card().querySelector('.is-overridden')).not.toBeNull();
		await click('150 g');
		expect(steam.view?.step?.setMilkG).toBe(150);
		await machine(2, 0);
		expect(label()).toBe('Start steam');
		await hold(0, 1_500);
		await hold(JUG_G, 1_500);
		expect(text()).toContain('Add milk to the jug 0 g of 150 g milk');

		// Only scale readings from here: the weigh is stored and shown.
		expect(await stored()).toMatchObject({ set: { cup: { milkG: 150 } }, weigh: null });
		const taps = vi.spyOn(recipe, 'action');
		const checkpoints = vi.spyOn(recipe, 'checkpoint');
		await hold(JUG_G + 142, 3_000);
		expect(text()).toContain('31 s for 142 g milk');
		expect(await stored()).toMatchObject({ set: { cup: { milkG: 150 } }, weigh: { milkG: 142 }, weighedSince: true });
		expect(taps).not.toHaveBeenCalled();
		expect(checkpoints).not.toHaveBeenCalled();

		// Seconds, then ↺: the weigh gives the time again.
		await click('time');
		await click('20 s');
		expect(line()).toBe('20 s for this cup · Example flat white’s 130 g milk');
		expect(text()).toContain('20 s the time set for this cup');
		await click('Back to Example flat white’s 130 g milk');
		expect(steam.view?.step).toMatchObject({ milkG: 142, time: { seconds: 31 } });
		expect(line()).toBe('142 g milk · 31 s');

		// Quick Controls' Reset takes it off too.
		await click('30 s');
		expect(steam.view?.step?.setS).toBe(30);
		[...host.querySelectorAll<HTMLButtonElement>('.qsheet-cta')].find((b) => b.textContent?.trim() === 'Reset')!.click();
		await settle();
		expect(line()).toBe('142 g milk · 31 s');

		// Done: the next cup has the recipe's milk.
		await click('milk');
		await click('200 g');
		await tap();
		await machine(5, 7, 28_000);
		await machine(2, 0);
		expect(text()).toContain('Back to 130 g milk for next cup');
		expect(steam.view?.step?.setMilkG ?? null).toBeNull();
		expect(own).not.toHaveBeenCalled();
		expect(getSettingsStore().current.qcSteamTimeS).toBe(ownS);

		// Ended, then picked for the next cup.
		const { runId } = app.localRecipeView!;
		await tap();
		await machine(4, 5, 12_000);
		// The next shot closed the sheet that was open on it.
		expect(sheetOpen()).toBe(false);
		await machine(2, 0);
		quick()!.click();
		await settle();
		expect(line()).toBe('Example flat white’s 130 g milk · 28 s');
		expect(sheetOpen()).toBe(true);
		expect(await drive(app.localRecipeRunnerAction({ runId: runId!, action: RunActionKind.End }))).toBeNull();
		await settle();
		flushSync();
		// The recipe is still picked: its next cup's shot and milk.
		expect(line()).toBe('Example flat white’s 130 g milk · 28 s');
		expect(sheetOpen()).toBe(true);
		expect(quick()).not.toBeNull();
		[...host.querySelectorAll<HTMLButtonElement>('.qsheet-cta')].find((b) => b.textContent?.trim() === 'Close')!.click();
		await settle();
		// The button stays for the milk to come.
		await tap();
		await machine(4, 5, 1_000);
		expect(quick()).not.toBeNull();
		expect(sheetOpen()).toBe(false);
	} finally {
		close();
	}
}, 30_000);
