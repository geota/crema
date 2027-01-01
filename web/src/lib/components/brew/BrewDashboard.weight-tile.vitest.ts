/**
 * Brew's weight tile is one tile for a profile and a recipe
 * (planning/specs/shared-brew-tiles.md), on the real page of both layouts and
 * the real core: each tare a tap on it sends, and none of the brew scale's in
 * a live recipe. Its own file: the local recipe session is one per module load.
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
import { flushSync } from 'svelte';
import { ScaleManager } from '#lib/ble/index.js';
import { getBrewSelectionStore } from '#lib/brew/selection.svelte.js';
import { getRecipeStore } from '#lib/brew/recipes.svelte.js';
import { dismissToast, getToasts } from '#lib/components/shared/toast.svelte.js';
import { DoseFollowStatus, RunActionKind, type DoseFollowView } from '#lib/core/crema-core.js';
import { NO_DOSE_SCALE } from '#lib/state/ui-state.svelte.js';
import { drive } from '#lib/state/local-recipe-kit.js';
import { FLAT_WHITE, steamBrew } from './recipe-steam-kit.js';

// Each one ends at once, so a closed sheet leaves the page.
Element.prototype.animate = vi.fn(() => {
	const animation = { cancel: vi.fn(), finish: vi.fn(), onfinish: null as (() => void) | null };
	queueMicrotask(() => animation.onfinish?.());
	return animation as unknown as Animation;
});

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

const RECIPE = { ...FLAT_WHITE, id: 'recipe:hand-first', name: 'Example cup', steps: [{ id: 's_hand0001', kind: 'add', label: 'Add water', target: { mode: 'add', g: 50, on: 'cupScale' } }, ...FLAT_WHITE.steps] };
const STEAM = { ...FLAT_WHITE, id: 'recipe:steam-only', name: 'Example milk', steps: FLAT_WHITE.steps.slice(1) };
const BY_HAND = { ...FLAT_WHITE, id: 'recipe:by-hand', name: 'Example pour-over', weighOn: 'doseScale', steps: [{ id: 's_pour0001', kind: 'pour', target: { mode: 'total', g: 250 } }] };
const SHIFT = 'Can’t tare mid-brew · the targets would shift';

test('a tap on the dose tile tares the dose scale in a recipe too, and a live recipe never tares the brew scale', async () => {
	/** Every tare written to a scale: a Bookoo's is opcode 1, or 7 with its timer. */
	const wrote: string[] = [];
	vi.spyOn(ScaleManager.prototype, 'writeScale').mockImplementation(async function (this: { role: string }, data: Uint8Array) {
		if (data[2] === 1 || data[2] === 7) wrote.push(this.role);
	});
	const { app, core, host, settle, label, tap, machine, remount, close } = await steamBrew(bootHistoryDb);
	const view = () => app.localRecipeView!;
	const q = (sel: string) => [...host.querySelectorAll<HTMLElement>(sel)];
	const squash = (el?: Element | null) => el?.textContent?.replace(/\s+/g, ' ').trim() ?? '';
	const tile = () => (phone.current ? q('.pmstat-scale')[0] : q('.crema-readout').find((r) => /^(WEIGHT|DOSE|CUP|MILK)/.test(squash(r))));
	const face = () => tile()!.querySelector<HTMLElement>('button.pmstat, div.pmstat') ?? tile()!;
	const tares = () => wrote.splice(0);
	const click = async (el: HTMLElement) => {
		el.click();
		await settle();
		flushSync();
	};
	const fire = (type: string) => face().dispatchEvent(new MouseEvent(type, { button: 0, bubbles: true, cancelable: true }));
	const hold = () => {
		fire('contextmenu');
		flushSync();
	};
	/** A finger held on the tile, with a reading on each scale every 100 ms. */
	const pressLong = async () => {
		fire('pointerdown');
		for (let i = 1; i <= 7; i++) {
			const { doseScale } = app.state.current;
			app.state.patch({ scaleWeight: i, doseScale: { ...doseScale, weight: 18 + i } });
			flushSync();
			await vi.advanceTimersByTimeAsync(100);
		}
		fire('pointerup');
		fire('click');
		await settle();
		flushSync();
	};
	const tareNow = () => q('.vmenu-row').find((b) => squash(b) === 'Tare now') as HTMLButtonElement | undefined;
	const layouts = [false, true];
	const on = (isPhone: boolean) => {
		phone.current = isPhone;
		remount();
	};
	const dose = async (up: boolean) => {
		if (up) await drive(core.connectDoseScale('BOOKOO_SC', []));
		else await drive(core.disconnectDoseScale());
		app.state.patch({ doseScale: up ? { ...NO_DOSE_SCALE, state: 'ready', weight: 18 } : NO_DOSE_SCALE });
		await vi.advanceTimersByTimeAsync(1_000);
		flushSync();
	};
	try {
		getRecipeStore().putDoc(RECIPE);
		await dose(true);
		for (const isPhone of layouts) {
			for (const recipe of [false, true]) {
				if (recipe) getBrewSelectionStore().pickRecipe(RECIPE.id);
				else getBrewSelectionStore().pickProfile('profile:example');
				on(isPhone);
				expect(squash(tile())).toMatch(/^dose/i);
				tares();
				await click(face());
				expect(tares()).toEqual(['dose']);
				hold();
				await click(tareNow()!);
				expect(tares(), 'the picker').toEqual(['dose']);
				on(isPhone);
				await pressLong();
				expect(tares(), 'a hold').toEqual([]);
				expect(tareNow(), 'a hold opens the picker').toBeDefined();
			}
		}
		// The ready card's dose row reads what the tile reads: net of the cup.
		getRecipeStore().putDoc(BY_HAND);
		getBrewSelectionStore().pickRecipe(BY_HAND.id);
		const { doseScale } = app.state.current;
		app.state.patch({ doseScale: { ...doseScale, weight: 60.9, net: 18.3, follow: { status: DoseFollowStatus.Waiting, liveG: 18.3 } as DoseFollowView } });
		for (const isPhone of layouts) {
			on(isPhone);
			expect(squash(q('[data-testid="recipe-ready-dose"]')[0])).toBe('Dose scale 18.3 g Tare');
			expect(tile(), 'not its weight twice').toBeUndefined();
		}
		// A recipe with no shot has no yield to show.
		getRecipeStore().putDoc(STEAM);
		getBrewSelectionStore().pickRecipe(STEAM.id);
		await dose(false);
		on(false);
		expect(squash(tile())).not.toContain('target');
		getBrewSelectionStore().pickRecipe(RECIPE.id);
		/** One tare of the brew scale by a tap, one by the picker, none by the hold that opens it. */
		const taresTheBrewScale = async (at: string) => {
			for (const isPhone of layouts) {
				on(isPhone);
				expect(squash(tile()), at).toMatch(/^(scale|cup)/i);
				tares();
				await click(face());
				expect(tares(), at).toEqual(['cup']);
				await pressLong();
				expect(tares(), `${at}, a hold`).toEqual([]);
				await click(tareNow()!);
				expect(tares(), `${at}, the picker`).toEqual(['cup']);
			}
		};
		await taresTheBrewScale('before Start');
		// Hot water pours: the tare goes to the core, which refuses it and says so.
		await machine(6, 5);
		getToasts().forEach((t) => dismissToast(t.id));
		on(false);
		await click(face());
		expect(tares()).toEqual([]);
		expect(getToasts().map((t) => t.message).join()).toContain('hot water is pouring');
		await machine(2, 0);

		// A live run: every tile, chip and hold, in each state it goes through.
		const brewTare = vi.spyOn(app, 'tareScale');
		const tapsSay = async (at: string, why: string) => {
			for (const isPhone of layouts) {
				on(isPhone);
				getToasts().forEach((t) => dismissToast(t.id));
				for (const el of q('.crema-readout, .pmstat, .vchip')) el.click();
				if (tile()) hold();
				expect(tareNow(), `${at}: no picker`).toBeUndefined();
				await settle();
				expect(brewTare, at).not.toHaveBeenCalled();
				// The phone's page of a shot, from its start, has no tile to tap.
				const drawn = !isPhone || !/^the shot( starts)?$/.test(at);
				expect(tile() !== undefined, `${at}: the tile`).toBe(drawn);
				if (drawn) expect(getToasts().map((t) => t.message).join(), at).toContain(why);
			}
		};
		on(false);
		await tap();
		expect(view().current).toBe('s_hand0001');
		// It adds 50 g to what is there: no total to show beside the scale's weight.
		expect(squash(tile())).not.toMatch(/target|50/);
		await tapsSay('a hand step', SHIFT);
		await drive(app.localRecipeRunnerAction({ runId: view().runId!, action: RunActionKind.Pause, stepId: 's_hand0001' }));
		await tapsSay('paused', SHIFT);
		on(false);
		await tap();
		expect(label()).not.toBe('Resume');
		await tap();
		await settle();
		expect(view().current).toBe('s_shot0001');
		await tapsSay('the shot waits', 'the recipe uses this scale');
		on(false);
		await tap();
		await tapsSay('the shot starts', 'the shot is about to start');
		await machine(4, 5, 12_000);
		await tapsSay('the shot', 'a shot is running');
		await machine(2, 0);
		expect(view().current).toBe('s_steam001');
		on(false);
		expect(squash(tile())).toContain('target 130.0 g');
		await tapsSay('the steam waits', 'the recipe uses this scale');
		expect(label()).toBe('Start steam');
		brewTare.mockRestore();
		await drive(app.localRecipeRunnerAction({ runId: view().runId!, action: RunActionKind.Skip, stepId: 's_steam001' }));
		await settle();
		on(false);
		expect(q('[data-testid="recipe-run-done"]')).toHaveLength(1);
		await taresTheBrewScale('after Done');
	} finally {
		close();
	}
}, 40_000);
