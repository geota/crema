/**
 * Presses on a recipe's buttons as fingers and keys make them, on the real
 * core (recipe-brew-page.md §4): a start that takes Next's place waits for a
 * new press, whichever finger is down; End ignores Pause's double tap; Stop
 * never waits; the keyboard keeps its place. Then what follows the shot: the
 * preview asked for only when it can change, and the curve of a shot taken
 * out of the recipe gone.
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
import { MachineState, RunPhase } from '#lib/core/crema-core.js';
import { getBrewSelectionStore } from '#lib/brew/selection.svelte.js';
import { getRecipeStore } from '#lib/brew/recipes.svelte.js';
import { HistoryReads } from '#lib/history/reads.svelte.js';
import { finger } from '#lib/testing/pointers.js';
import { FLAT_WHITE, steamBrew } from './recipe-steam-kit.js';

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

const ICED = { ...FLAT_WHITE, id: 'recipe:iced', name: 'Example iced latte', steps: [
	{ id: 's_add00001', kind: 'add', label: 'Add ice', target: { mode: 'add', g: 100, on: 'cupScale' }, advance: 'auto' },
	FLAT_WHITE.steps[0],
	{ id: 's_serve001', kind: 'instruction', body: 'Serve' }
] };

test('fingers and keys on a recipe’s buttons, from Next to a shot taken out', async () => {
	const { app, core, host, settle, big, label, tap, machine, hold, close } = await steamBrew(bootHistoryDb);
	const started = vi.spyOn(app, 'localRecipeStartMachine');
	const asked = vi.spyOn(app, 'requestMachineState');
	const view = () => app.localRecipeView!;
	const [one, two] = [finger(1), finger(2)];
	const small = (name: string) => {
		flushSync();
		return [...host.querySelectorAll<HTMLButtonElement>('.rr-actions button')].find((b) => b.textContent?.trim() === name);
	};
	const wait = (ms: number) => vi.advanceTimersByTimeAsync(ms);
	try {
		getRecipeStore().putDoc(ICED);
		getBrewSelectionStore().pickRecipe(ICED.id);
		await hold(0, 1_000);
		await tap();
		expect(view()).toMatchObject({ phase: RunPhase.Running, current: 's_add00001' });

		// The runner's weights ask for no new preview, and no new History read.
		const previews = vi.spyOn(core, 'recipeShotPreview');
		const reads = vi.spyOn(HistoryReads.prototype, 'now');
		const at = view();
		await hold(20, 2_000);
		expect(view()).not.toBe(at);
		expect(previews).not.toHaveBeenCalled();
		expect(reads.mock.calls.filter(([q]) => q.key.startsWith('run'))).toEqual([]);

		// Pause, then the double tap's second on the End that took its place.
		one.tap(small('Pause')!);
		await wait(150);
		expect(view().phase).toBe(RunPhase.Paused);
		expect(small('Pause')).toBeUndefined();
		one.tap(small('End')!);
		await settle();
		expect(view().phase).toBe(RunPhase.Paused);

		// By keyboard: Resume waits for its answer without losing the focus.
		big().focus();
		big().dispatchEvent(new MouseEvent('click', { bubbles: true, detail: 0 }));
		flushSync();
		expect(big().disabled).toBe(false);
		await settle();
		expect(view().phase).toBe(RunPhase.Running);
		expect(document.activeElement).toBe(big());

		// A finger rests on Next while the ice reaches its weight and Start appears.
		expect(label()).toBe('Next');
		one.down(big());
		await hold(100.5, 2_500);
		expect(view().current).toBe('s_shot0001');
		expect(label()).toBe('Start');
		two.tap(big());
		await settle();
		expect(started, 'the first finger is still down').not.toHaveBeenCalled();
		one.lift();
		await wait(999);
		two.tap(big());
		await wait(0);
		expect(started, 'a moment early').not.toHaveBeenCalled();
		await wait(1);
		one.down(small('Skip')!);
		two.tap(big());
		await settle();
		expect(started).toHaveBeenCalledOnce();

		// Stop at once, with that other finger still down.
		expect(label()).toBe('Stop');
		two.tap(big());
		await settle();
		expect(asked.mock.calls).toEqual([[MachineState.Idle]]);
		one.lift();
		expect(label()).toBe('Start');

		// The shot, then "Don't count that shot": its curve goes with it.
		await tap();
		await machine(4, 5, 12_000);
		expect(label()).toBe('Stop');
		await machine(2, 0);
		await wait(5_000);
		expect(view().current).toBe('s_serve001');
		const curve = () => (flushSync(), host.querySelector('.crema-chart:not(.is-plan)'));
		expect(curve()).not.toBeNull();
		expect(app.shotRecipeRun).toBe(view().runId);
		one.tap(small('Don’t count that shot')!);
		await settle();
		await wait(1_000);
		expect(app.shotRecipeRun).toBeNull();
		expect(curve()).toBeNull();
	} finally {
		close();
	}
}, 30_000);
