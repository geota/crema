/**
 * A recipe's Steam step on Brew (#856), on the real core: the milk poured
 * after the shot sets its time, the foot's Start steam starts it, the steam
 * ticks it off, and Top up stays with the cup.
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
import { NO_DOSE_SCALE, NO_VESSEL } from '#lib/state/ui-state.svelte.js';
import { RunPhase, ScaleRole, VesselSource } from '#lib/core/crema-core.js';
import { drive } from '#lib/state/local-recipe-kit.js';
import { JUG_G, steamBrew } from './recipe-steam-kit.js';

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

test('a flat white: the milk sets the steam time, Start steam starts it, Top up follows', async () => {
	const { app, core, beans, host, steam, settle, text, big, label, tap, machine, hold, close } = await steamBrew(bootHistoryDb);
	/** The recipe's Start of a machine step, and Top up's own start. */
	const started = vi.spyOn(app, 'localRecipeStartMachine');
	const view = () => app.localRecipeView!;
	try {
		await tap();
		await machine(4, 5, 12_000);
		expect(label()).toBe('Stop');
		await machine(2, 0);
		expect(view().current).toBe('s_steam001');
		// Never chained: the steam waits for its own press.
		expect(started).toHaveBeenCalledOnce();
		expect(label()).toBe('Start steam');
		expect(big().classList.contains('running')).toBe(false);

		// The jug on the dose scale: the tile is that scale's, till it's moved over.
		const { vessels, doseScale } = app.state.current;
		const jug = { ...NO_VESSEL, containerId: beans.containers[0].id, source: VesselSource.Recognised };
		app.state.patch({ doseScale: { ...NO_DOSE_SCALE, state: 'ready', weight: 322, net: 96 }, vessels: { ...vessels, [ScaleRole.Dose]: jug } });
		expect(text()).toContain('DOSE Small jug · milk 96.0 g');
		app.state.patch({ doseScale, vessels });
		expect(text()).not.toContain('DOSE Small jug');

		await hold(0, 1_500);
		await hold(JUG_G, 1_500);
		expect(text()).toContain('Add milk to the jug 0 g of 130 g milk');
		await hold(JUG_G + 128, 3_000);
		expect(text()).toContain('Wand in the milk, then start steam 28 s for 128 g milk');
		const seconds = steam.view?.step?.time.seconds;
		expect(seconds).toBe(28);

		await vi.advanceTimersByTimeAsync(1_000);
		await tap();
		expect(started).toHaveBeenCalledTimes(2);
		expect(started.mock.lastCall?.[0]).toMatchObject({ stepId: 's_steam001' });
		expect(await drive(started.mock.results[1].value)).toBeNull();
		await machine(5, 7, 28_000);
		expect(label()).toBe('Stop');
		expect(text()).toContain('128 g milk in Small jug');
		await machine(2, 0);
		// The last step: the run is done, its card says what was steamed.
		expect(view().phase).not.toBe(RunPhase.Running);
		expect(host.querySelector('[data-testid="recipe-run-done"]')?.textContent).toContain('128 g milk');
		expect(text()).toMatch(/Steam 2[89] s ?128 g/);
		// Hot water, then a shot, begun meanwhile: Start steam would end them.
		const offered = () => (flushSync(), [...host.querySelectorAll('button')].some((b) => b.textContent?.trim() === 'Top up 5 s'));
		expect(offered()).toBe(true);
		await machine(6, 5);
		expect(offered()).toBe(false);
		await machine(2, 0);
		expect(offered()).toBe(true);
		app.state.patch({ shotInProgress: true });
		expect(offered()).toBe(false);
		app.state.patch({ shotInProgress: false });
		expect(offered()).toBe(true);
		const topUp = [...host.querySelectorAll('button')].find((b) => b.textContent?.trim() === 'Top up 5 s')!;
		const toppedUp = vi.spyOn(core, 'steamTopUp');
		topUp.click();
		await settle();
		expect(toppedUp).toHaveBeenCalledOnce();
		expect(started).toHaveBeenCalledTimes(2);
	} finally {
		close();
	}
}, 20_000);
