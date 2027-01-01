/**
 * A recipe made only by hand has Brew's weight tile before Start too
 * (planning/specs/shared-brew-tiles.md), on both layouts and the real core:
 * with the last cup on the scale its note asks for a tare, a tap sends it, and
 * the next pour starts the run. With both scales up the tile then shows the
 * one the note means.
 * Its own file: the local recipe session is one per module load.
 */
import { vi } from 'vitest';
const { bootHistoryDb, phone } = vi.hoisted(() => ({ bootHistoryDb: vi.fn(), phone: { current: false } }));
vi.mock('#lib/shell/phone.svelte.js', () => ({ phoneLayout: phone }));
vi.mock('#lib/history-db/start.js', async (importOriginal) => ({
	...(await importOriginal<typeof import('#lib/history-db/start.js')>()),
	bootHistoryDb,
	stagedBootActive: () => false
}));

import { afterEach, beforeEach, expect, test } from 'vitest';
import { ScaleManager } from '#lib/ble/index.js';
import { getBrewSelectionStore } from '#lib/brew/selection.svelte.js';
import { getRecipeStore } from '#lib/brew/recipes.svelte.js';
import { NO_DOSE_SCALE } from '#lib/state/ui-state.svelte.js';
import { RunActionKind } from '#lib/core/crema-core.js';
import { drive } from '#lib/state/local-recipe-kit.js';
import { FLAT_WHITE, steamBrew } from './recipe-steam-kit.js';

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

const POUR_OVER = { ...FLAT_WHITE, id: 'recipe:by-hand', name: 'Example pour-over', steps: [{ id: 's_pour0001', kind: 'pour', target: { mode: 'total', g: 250 } }] };

test("a hand recipe's tile tares the brew scale before the pour that starts it", async () => {
	const wrote: string[] = [];
	vi.spyOn(ScaleManager.prototype, 'writeScale').mockImplementation(async function (this: { role: string }, data: Uint8Array) {
		if (data[2] === 1 || data[2] === 7) wrote.push(this.role);
	});
	const { app, core, host, settle, text, tap, hold, remount, close } = await steamBrew(bootHistoryDb);
	const layouts = [false, true];
	const on = (isPhone: boolean) => {
		phone.current = isPhone;
		remount();
	};
	const tile = () =>
		phone.current
			? host.querySelector<HTMLElement>('.pmstat-scale button.pmstat')
			: [...host.querySelectorAll<HTMLElement>('.crema-readout')].find((r) => /^\s*(WEIGHT|CUP|DOSE)/.test(r.textContent ?? ''));
	const shownScale = () => tile()?.textContent?.trim() ?? '';
	/** Close the Done card, back on each time the page opens. */
	const shut = async () => {
		host.querySelector<HTMLButtonElement>('[data-testid="recipe-run-done"] [aria-label="Close"]')!.click();
		await settle();
	};
	try {
		getRecipeStore().putDoc(POUR_OVER);
		getBrewSelectionStore().pickRecipe(POUR_OVER.id);
		await settle();
		/** On both layouts: one tap, one tare of the brew scale. */
		const tares = async (at: string) => {
			for (const isPhone of layouts) {
				on(isPhone);
				wrote.length = 0;
				tile()!.click();
				await settle();
				expect(wrote, at).toEqual(['cup']);
			}
		};
		await tares('before Start');
		await tap();
		expect(app.localRecipeView?.phase).toBe('running');
		await hold(200, 1_500);
		const { runId, current } = app.localRecipeView!;
		await drive(app.localRecipeRunnerAction({ runId: runId!, action: RunActionKind.Skip, stepId: current! }));
		await settle();
		on(false);
		await tares('after Done');
		// The last cup still stands on the scale.
		for (const isPhone of layouts) {
			on(isPhone);
			await shut();
			expect(text()).toContain('Lift the cup or tare to start on the pour');
		}
		await tares('the next cup');
		// With a dose scale up too, the tile is still the one the note means.
		await drive(core.connectDoseScale('BOOKOO_SC', []));
		app.state.patch({ doseScale: { ...NO_DOSE_SCALE, state: 'ready', weight: 18 } });
		await vi.advanceTimersByTimeAsync(1_000);
		for (const isPhone of layouts) {
			on(isPhone);
			expect(shownScale(), 'the Done card').toMatch(/^dose/i);
			await shut();
			expect(shownScale(), 'the note').toMatch(/^(weight|scale)/i);
			wrote.length = 0;
			tile()!.click();
			await settle();
			expect(wrote, 'the note').toEqual(['cup']);
		}
		await hold(200, 1_500);
		expect(app.localRecipeView?.phase, 'the cup left standing').toBe('armed');
		// Before Start with no scale: no tile.
		await drive(core.disconnectDoseScale());
		app.state.patch({ doseScale: NO_DOSE_SCALE });
		app.state.patch({ scaleState: 'idle' });
		for (const isPhone of layouts) {
			on(isPhone);
			await shut();
			expect(tile() ?? null).toBeNull();
		}
		app.state.patch({ scaleState: 'ready' });
		// The scale reads what a tare leaves, then the pour.
		await hold(0, 1_500);
		expect(app.localRecipeView?.phase).toBe('armed');
		await hold(20, 1_500);
		expect(app.localRecipeView?.phase).toBe('running');
	} finally {
		close();
	}
}, 40_000);
