/**
 * A recipe's Shot step on Brew (#856, X56), on the real core: the espresso
 * page with the recipe's steps while the shot starts and runs, on a wide
 * screen and on a phone, and the finished curve on the wide step page after
 * it. Its own file: the local recipe session is one per module load.
 */
import { vi } from 'vitest';
const { bootHistoryDb, phone } = vi.hoisted(() => ({ bootHistoryDb: vi.fn(), phone: { current: false } }));
vi.mock('#lib/shell/phone.svelte.js', () => ({ phoneLayout: phone }));
vi.mock('#lib/history-db/start.js', async (importOriginal) => ({
	...(await importOriginal<typeof import('#lib/history-db/start.js')>()),
	bootHistoryDb,
	stagedBootActive: () => false
}));

import '#lib/testing/dom-stubs.js';
import { afterEach, beforeEach, expect, test } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import WithAppContext from '#lib/testing/WithAppContext.svelte';
import BrewDashboard from './BrewDashboard.svelte';
import { RunActionKind, RunPhase, StepStatus } from '#lib/core/crema-core.js';
import type { CremaCore } from '#lib/core/index.js';
import { recipeJournal } from '#lib/history-db/recipe-capture.js';
import { Env, openTab } from '#lib/history-db/test-kit.js';
import { freshStorage } from '#lib/history/idb-test-kit.js';
import { freshFile, memoryDetails, memoryDisk } from '#lib/history-source/sqlite-kit.js';
import { RECIPE_FIXTURE, SAMPLE, drive, explicitTicks, journalFile } from '#lib/state/local-recipe-kit.js';
import { ghcInfoReply } from '#lib/testing/mmr-replies.js';
import { getProfileStore } from '#lib/profiles/index.js';
import { blankProfile } from '#lib/profiles/model.js';
import { getRecipeStore } from '#lib/brew/recipes.svelte.js';
import { getBrewSelectionStore } from '#lib/brew/selection.svelte.js';

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

const [setup, shot] = RECIPE_FIXTURE.steps;
const RECIPE = { ...RECIPE_FIXTURE, id: 'recipe:shot', steps: [
	setup,
	shot,
	{ id: 's_water001', kind: 'water', amount: { mode: 'grams', value: 120 } },
	{ id: 's_serve001', kind: 'instruction', body: 'Serve' }
] };

test("a recipe's shot shows on the espresso page with the recipe's steps, then its curve on the step page", async () => {
	journalFile();
	const disk = memoryDisk();
	const env = new Env({ engine: (ctx) => disk.engine(ctx), onKill: (ctx) => disk.kill(ctx), recipeJournal: () => recipeJournal.read() });
	const file = freshFile();
	await drive(disk.plant(file));
	const expectFile = { role: 'authority' as const, file, generation: 0 };
	const target = { pool: 'db' as const, generation: 0, file, role: 'authority' as const, create: false, journal: 'truncate' as const };
	const tab = openTab(env, { stage: 2, expect: expectFile, target });
	await drive(tab.client.read('writeSeq'));
	Object.defineProperty(navigator, 'locks', { configurable: true, value: env.locks.forCtx(tab.ctx) });
	freshStorage({ stage2: async () => ({ client: tab.client, details: memoryDetails(), storage: localStorage }) });
	bootHistoryDb.mockResolvedValue({ client: tab.client, choice: { stage: 2, target, expect: expectFile } });

	const profiles = getProfileStore();
	await drive(profiles.ensureLoaded());
	profiles.save({ ...blankProfile(), id: 'profile:example', name: 'Example', dose: 18, yieldOut: 45 });
	const { createBootedApp } = await import('#lib/state/app-boot.svelte.js');
	const apps = await import('#lib/state/app.svelte.js');
	const app = await drive(
		createBootedApp(null, { history: () => bootHistoryDb(), recipes: apps.createLocalRecipeApp, facade: apps.createCremaApp })
	);
	explicitTicks(app);
	const core = (app as unknown as { core: CremaCore }).core;
	getRecipeStore().putDoc(RECIPE);
	getBrewSelectionStore().pickRecipe(RECIPE.id);
	const host = document.body.appendChild(document.createElement('div'));
	let page: ReturnType<typeof mount> | null = null;
	/** Brew on a wide screen or a phone, as it stands now. */
	const show = (onPhone: boolean) => {
		if (page) unmount(page);
		phone.current = onPhone;
		page = mount(WithAppContext, {
			target: host,
			props: { app, component: BrewDashboard, props: { get ui() { return app.state.current; } } }
		});
		flushSync();
	};
	const settle = async () => {
		await drive(new Promise<void>((r) => setTimeout(r, 200)));
		flushSync();
	};
	/** The shot's own curve: before it a wide page draws the planned one. */
	const CURVE = '.crema-chart:not(.is-plan)';
	const q = (sel: string) => host.querySelector(sel);
	const text = (sel: string) => q(sel)?.textContent?.replace(/\s+/g, ' ').trim() ?? '';
	const big = () => q('.crema-bigbtn') as HTMLButtonElement;
	const tap = async () => {
		flushSync();
		// A start that took another button's place takes a press after 1 s.
		await vi.advanceTimersByTimeAsync(1_000);
		big().dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }));
		big().dispatchEvent(new MouseEvent('click', { bubbles: true, detail: 1 }));
		await settle();
	};
	const machine = async (state: number, sub: number) => {
		await drive(core.onNotification('De1State', new Uint8Array([state, sub]), performance.now()));
		await settle();
	};
	const pour = async (n: number) => {
		for (let i = 0; i < n; i++) {
			await vi.advanceTimersByTimeAsync(250);
			await drive(core.onNotification('De1ShotSample', SAMPLE, performance.now()));
		}
		await settle();
	};
	const view = () => app.localRecipeView!;
	const steps = () => [...host.querySelectorAll('[data-testid="recipe-shot-steps"] li')].map((li) => li.textContent?.replace(/\s+/g, ' ').trim());
	/** The step page: its card, and no espresso readouts. */
	const stepPage = () => q('[data-testid="recipe-runner"]') !== null && q('[data-testid="recipe-shot-steps"]') === null;
	try {
		app.state.patch({ de1State: 'ready' });
		await drive(core.onNotification('De1MmrRead', ghcInfoReply(0), performance.now()));
		await machine(2, 0);
		show(false);

		// A recipe with no Shot step keeps its step page while a shot begun at
		// the group head runs, with no run armed and (below) in a run.
		const water = { ...RECIPE, id: 'recipe:no-shot', steps: [setup, RECIPE.steps[2]] };
		getRecipeStore().putDoc(water);
		getBrewSelectionStore().pickRecipe(water.id);
		const noShotPage = () => {
			expect(text('.crema-bigbtn')).toBe('Stop');
			expect(stepPage()).toBe(true);
			expect(q(CURVE)).toBeNull();
		};
		await machine(4, 5);
		await pour(2);
		expect(app.localRecipeView?.runId ?? null).toBeNull();
		noShotPage();
		await machine(2, 0);
		getBrewSelectionStore().pickRecipe(RECIPE.id);
		await settle();

		// A shot begun at the group head with the recipe selected and no run
		// armed: the same page, with none of the recipe's steps current.
		expect(app.localRecipeView?.runId ?? null).toBeNull();
		expect(stepPage()).toBe(true);
		await machine(4, 5);
		await pour(8);
		for (const onPhone of [true, false]) {
			show(onPhone);
			expect(app.localRecipeView?.runId ?? null).toBeNull();
			expect(stepPage()).toBe(false);
			expect(steps()).toEqual(['Prepare the cup', 'Shot Example 36 g', 'Hot water 120 g', 'Serve']);
			expect(q('[data-testid="recipe-shot-steps"] [aria-current]')).toBeNull();
			expect(text('[data-testid="recipe-shot-steps"]')).not.toContain('Now');
			expect(q(CURVE)).not.toBeNull();
			expect(text('.crema-bigbtn')).toBe('Stop');
		}
		await machine(2, 0);
		expect(stepPage()).toBe(true);
		expect(q(CURVE)).toBeNull();

		await tap();
		expect(view().current).toBe('s_setup001');
		// A hand step keeps the step page, with no chart before the shot.
		expect(stepPage()).toBe(true);
		expect(q(CURVE)).toBeNull();
		await drive(app.localRecipeHandAction({ runId: view().runId!, action: RunActionKind.Next, stepId: 's_setup001' }));
		await settle();
		expect(view().current).toBe('s_shot0001');
		// Waiting for its Start, the Shot step is on the step page too.
		expect(stepPage()).toBe(true);
		expect(text('[data-testid="recipe-lead"]')).toContain('Start the shot 18 → 36 g');
		expect(q('.is-plan')).not.toBeNull();

		// Starting: the espresso page at once, Stop on the foot.
		const tare = vi.spyOn(app, 'tareScale');
		await tap();
		expect(app.state.current.shotStarting).toBe(true);
		const shotPage = () => {
			expect(q('[data-testid="recipe-runner"]')).toBeNull();
			expect(steps()).toEqual(['Done Prepare the cup', 'Shot Example Now 36 g', 'Hot water 120 g', 'Serve']);
			expect(q(CURVE)).not.toBeNull();
			expect(text('.crema-bigbtn')).toBe('Stop');
			expect(q('[data-testid="recipe-lead"]')).toBeNull();
		};
		shotPage();
		// A tap on the weight tile doesn't tare, as on the step page.
		app.state.patch({ scaleState: 'ready' });
		flushSync();
		for (const tile of host.querySelectorAll<HTMLElement>('.crema-readout')) tile.click();
		expect(tare).not.toHaveBeenCalled();
		app.state.patch({ scaleState: 'idle' });
		show(true);
		shotPage();
		show(false);
		await machine(4, 5);
		await pour(8);
		shotPage();
		expect(app.state.current.shotTelemetry.length).toBeGreaterThan(0);
		expect(text('.crema-timer-step')).toBe('Extraction');
		expect(q('.crema-phase')).toBeNull();
		expect([...host.querySelectorAll('.crema-readout')]).toHaveLength(4);
		// The step's own targets, not the profile's 45 g.
		expect(text('.crema-dash-targets')).toContain('target 1:2');
		expect(text('.crema-readouts')).toContain('target 36.0 g');

		// The same moment on a phone: its timer, its tiles, the steps, the chart.
		show(true);
		expect(q('.ptimer')).not.toBeNull();
		expect(text('.ptimer-yield')).toContain('/ 36.0 g');
		shotPage();
		const order = ['.ptimer', '.pbrew-chips', '[data-testid="recipe-shot-steps"]', '.crema-chart'].map((s) => q(s)!);
		for (let i = 1; i < order.length; i++) {
			expect(order[i - 1].compareDocumentPosition(order[i]) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
		}

		// Over before its step is done (stopped after 2 s here; a shot that
		// waits for the cup to settle too): the step page again, with the curve
		// under the step card on a wide screen, and none on a phone.
		const curve = () => stepPage() && q('.crema-dash-chartcol .crema-chart:not(.is-plan)') !== null;
		show(false);
		await machine(2, 0);
		expect(view().steps[1].status).toBe(StepStatus.Current);
		expect(curve()).toBe(true);
		show(true);
		expect(stepPage()).toBe(true);
		expect(q(CURVE)).toBeNull();

		// A whole shot: its step is done, and a page opened since has its curve.
		await machine(4, 5);
		await pour(48);
		shotPage();
		await machine(2, 0);
		expect(view().steps[1].status).toBe(StepStatus.Done);
		expect(stepPage()).toBe(true);
		expect(q(CURVE)).toBeNull();
		show(false);
		expect(curve()).toBe(true);

		// It stays through the other steps: hot water on its own page.
		expect(view().current).toBe('s_water001');
		await machine(6, 5);
		expect(stepPage()).toBe(true);
		expect(text('.crema-bigbtn')).toBe('Stop');
		expect(q(CURVE)).not.toBeNull();
		await machine(2, 0);
		expect(view().current).toBe('s_serve001');
		expect(q(CURVE)).not.toBeNull();

		// The recipe ends: its curve stays on the Done page, till the next cup.
		const last = view().runId;
		await drive(app.localRecipeHandAction({ runId: view().runId!, action: RunActionKind.Next, stepId: 's_serve001' }));
		await settle();
		expect(q('[data-testid="recipe-run-done"]')).not.toBeNull();
		expect(q(CURVE)).not.toBeNull();

		// The same recipe again, its shot stopped before the machine pours: the
		// samples are still the last run's, so there is no curve.
		await tap();
		expect(q(CURVE)).toBeNull();
		await drive(app.localRecipeHandAction({ runId: view().runId!, action: RunActionKind.Next, stepId: 's_setup001' }));
		await settle();
		expect(view()).toMatchObject({ phase: RunPhase.Running, current: 's_shot0001' });
		expect(view().runId).not.toBe(last);
		await tap();
		shotPage();
		await drive(app.stopShot());
		await settle();
		expect(app.state.current.shotStarting).toBe(false);
		expect(app.state.current.shotTelemetry.length).toBeGreaterThan(0);
		expect(stepPage()).toBe(true);
		expect(q(CURVE)).toBeNull();
		// Poured after all, it has its own.
		await tap();
		await machine(4, 5);
		await pour(8);
		await machine(2, 0);
		expect(curve()).toBe(true);
		await drive(app.localRecipeMachineStepAction({ runId: view().runId!, action: RunActionKind.End }));
		await settle();

		// In a run, a recipe with no Shot step keeps its step page too.
		getBrewSelectionStore().pickRecipe(water.id);
		await settle();
		await tap();
		expect(view()).toMatchObject({ recipeId: water.id, current: 's_setup001' });
		await machine(4, 5);
		await pour(2);
		noShotPage();
	} finally {
		if (page) unmount(page);
		host.remove();
		app.dispose?.();
	}
});
