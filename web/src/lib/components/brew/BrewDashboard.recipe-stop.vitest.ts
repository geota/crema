/**
 * Stop during a recipe: Brew's big button stops whatever flows, as Brew's
 * own Stop, which the recipe hides. Each flow on the real core, the
 * press rule both ways, and Stop while the runner is busy or has stopped.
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

import '#lib/testing/dom-stubs.js';
import { afterEach, beforeEach, expect, test } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { finger } from '#lib/testing/pointers.js';
import WithAppContext from '#lib/testing/WithAppContext.svelte';
import BrewDashboard from './BrewDashboard.svelte';
import { MachineState, RunActionKind, RunPhase } from '#lib/core/crema-core.js';
import type { CremaCore } from '#lib/core/index.js';
import { recipeJournal } from '#lib/history-db/recipe-capture.js';
import { Env, openTab } from '#lib/history-db/test-kit.js';
import { freshStorage } from '#lib/history/idb-test-kit.js';
import { freshFile, memoryDetails, memoryDisk } from '#lib/history-source/sqlite-kit.js';
import { RECIPE_FIXTURE, drive, explicitTicks, journalFile } from '#lib/state/local-recipe-kit.js';
import { ghcInfoReply } from '#lib/testing/mmr-replies.js';
import { getProfileStore } from '#lib/profiles/index.js';
import { blankProfile } from '#lib/profiles/model.js';
import { getRecipeStore } from '#lib/brew/recipes.svelte.js';
import { getBrewSelectionStore } from '#lib/brew/selection.svelte.js';
import { getSteamMilkStore } from '#lib/steam/store.svelte.js';

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

/** Steam's puffing substate. */
const PUFFING = 20;

const [setup, shot] = RECIPE_FIXTURE.steps;
const RECIPE = { ...RECIPE_FIXTURE, id: 'recipe:stop', steps: [
	setup,
	shot,
	{ id: 's_water001', kind: 'water', amount: { mode: 'grams', value: 120 } },
	{ id: 's_serve001', kind: 'instruction', body: 'Serve' }
] };

test("during a recipe the big button stops each flow, and a press never crosses over", async () => {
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
	profiles.save({ ...blankProfile(), id: 'profile:example', name: 'Example', dose: 18, yieldOut: 36 });
	const { createBootedApp } = await import('#lib/state/app-boot.svelte.js');
	const apps = await import('#lib/state/app.svelte.js');
	const app = await drive(
		createBootedApp(null, { history: () => bootHistoryDb(), recipes: apps.createLocalRecipeApp, facade: apps.createCremaApp })
	);
	explicitTicks(app);
	const core = (app as unknown as { core: CremaCore }).core;
	getRecipeStore().putDoc(RECIPE);
	getBrewSelectionStore().pickRecipe(RECIPE.id);
	/** What was asked of the machine outside the core's own recipe start. */
	const asked = vi.spyOn(app, 'requestMachineState');

	const host = document.body.appendChild(document.createElement('div'));
	const page = mount(WithAppContext, {
		target: host,
		props: { app, component: BrewDashboard, props: { get ui() { return app.state.current; } } }
	});
	const big = () => {
		flushSync();
		return host.querySelector<HTMLButtonElement>('.crema-bigbtn')!;
	};
	const label = () => big().textContent?.trim();
	const settle = () => drive(new Promise<void>((r) => setTimeout(r, 200)));
	const { down, up: lift } = finger(1);
	const up = async (b: HTMLElement) => {
		lift(b);
		await settle();
	};
	const tap = async () => {
		flushSync();
		// A start that took another button's place takes a press after 1 s.
		await vi.advanceTimersByTimeAsync(1_000);
		// Another finger than `down`'s, which may still be on the glass.
		finger(2).tap(big());
		await settle();
	};
	const machine = async (state: number, sub: number) => {
		await drive(core.onNotification('De1State', new Uint8Array([state, sub]), performance.now()));
		await settle();
	};
	const view = () => app.localRecipeView!;
	const act = async (action: RunActionKind) => {
		await drive(app.localRecipeHandAction({ runId: view().runId!, action, ...(action === RunActionKind.Next ? { stepId: view().current! } : {}) }));
		await settle();
	};
	/** Past the hand step to the shot. */
	const toShot = async () => {
		await act(RunActionKind.Next);
		expect(view().current).toBe('s_shot0001');
		expect(label()).toBe('Start');
	};
	try {
		app.state.patch({ de1State: 'ready' });
		await drive(core.onNotification('De1MmrRead', ghcInfoReply(0), performance.now()));
		await machine(2, 0);
		// The recipe only picked, with no run: a shot begun at the machine.
		expect(app.localRecipeView?.runId ?? null).toBeNull();
		expect(label()).toBe('Start');
		await machine(4, 5);
		expect(label()).toBe('Stop');
		expect(big().disabled).toBe(false);
		await tap();
		expect(asked.mock.calls).toEqual([[MachineState.Idle]]);
		expect(app.localRecipeView?.runId ?? null).toBeNull();
		await machine(2, 0);
		expect(label()).toBe('Start');
		asked.mockClear();
		// On a hand step, a steam begun at the machine: Stop, then Next again.
		await tap();
		expect(view().current).toBe('s_setup001');
		expect(label()).toBe('Next');
		const next = big();
		down(next);
		await machine(5, 5);
		expect(label()).toBe('Stop');
		await up(next);
		expect(asked).not.toHaveBeenCalled();
		expect(view()).toMatchObject({ phase: RunPhase.Running, current: 's_setup001' });
		await tap();
		expect(asked.mock.calls).toEqual([[MachineState.Idle]]);
		expect(view().phase).toBe(RunPhase.Running);
		await machine(2, 0);
		expect(label()).toBe('Next');
		asked.mockClear();
		await toShot();

		// Shot: a press begun on Start, the shot starting before its release,
		// was on another button: nothing is stopped.
		const start = big();
		down(start);
		await tap();
		expect(app.state.current.shotStarting).toBe(true);
		expect(label()).toBe('Stop');
		await up(start);
		expect(asked).not.toHaveBeenCalled();
		// Stop while it starts cancels the start, as Brew's does.
		expect(big().classList.contains('running')).toBe(true);
		await tap();
		expect(asked.mock.calls).toEqual([[MachineState.Idle]]);
		expect(app.state.current.shotStarting).toBe(false);
		expect(label()).toBe('Start');
		expect(view()).toMatchObject({ phase: RunPhase.Running, current: 's_shot0001' });

		// The reverse: a press begun on Stop, the start given up before its
		// release, doesn't start again.
		await tap();
		const starting = big();
		down(starting);
		await drive(app.stopShot());
		await settle();
		expect(label()).toBe('Start');
		await up(starting);
		expect(app.state.current.shotStarting).toBe(false);
		expect(label()).toBe('Start');

		// Pouring: Stop again. A press begun on it, the shot ending before its
		// release, starts and ends nothing.
		asked.mockClear();
		await machine(4, 5);
		expect(label()).toBe('Stop');
		const stop = big();
		down(stop);
		await machine(2, 0);
		const after = { label: label(), current: view().current };
		expect(after).toEqual({ label: 'Mark done', current: 's_shot0001' });
		await up(stop);
		expect(asked).not.toHaveBeenCalled();
		expect({ label: label(), current: view().current }).toEqual(after);
		expect(view().phase).toBe(RunPhase.Running);

		// A flush and a steam begun at the machine, on the same step.
		for (const [state, sub] of [[15, 5], [5, 5]]) {
			asked.mockClear();
			await machine(state, sub);
			expect(label(), `state ${state}`).toBe('Stop');
			await tap();
			expect(asked.mock.calls, `state ${state}`).toEqual([[MachineState.Idle]]);
			await machine(2, 0);
			expect(label(), `after ${state}`).toBe('Mark done');
		}

		// A steam: a press begun on Stop, the wand puffing before its release,
		// purges nothing; Purge is its own button.
		asked.mockClear();
		await machine(5, 5);
		const steamStop = big();
		down(steamStop);
		await machine(5, PUFFING);
		expect(label()).toBe('Purge');
		await up(steamStop);
		expect(asked).not.toHaveBeenCalled();
		await tap();
		expect(asked.mock.calls).toEqual([[MachineState.Idle]]);
		await machine(2, 0);

		// With a Group Head Controller an app stop isn't known to end steam:
		// there is no big button, and End stays among the small ones.
		await drive(core.onNotification('De1MmrRead', ghcInfoReply(3), performance.now()));
		await machine(5, 5);
		expect(getSteamMilkStore().view?.running?.appStop).toBe(false);
		expect(big()).toBeNull();
		expect([...host.querySelectorAll('.rr-actions button')].map((b) => b.textContent?.trim())).toEqual(['End']);
		await machine(2, 0);
		await drive(core.onNotification('De1MmrRead', ghcInfoReply(0), performance.now()));

		// Hot water, started from the step: asked for but not begun, there is
		// nothing to stop yet (Brew's card shows none either). The runner is
		// still busy with that start when it pours: Stop answers all the same.
		await drive(app.localRecipeRunnerAction({ runId: view().runId!, action: RunActionKind.MarkDone, stepId: 's_shot0001' }));
		await settle();
		expect(view().current).toBe('s_water001');
		asked.mockClear();
		let release!: () => void;
		const held = new Promise<void>((r) => (release = r));
		const startMachine = app.localRecipeStartMachine.bind(app);
		const startMachineSpy = vi.spyOn(app, 'localRecipeStartMachine').mockImplementation(async (a) => {
			const refused = await startMachine(a);
			await held;
			return refused;
		});
		await tap();
		expect(label()).toBe('Start');
		expect(big().getAttribute('aria-disabled')).toBe('true');
		// Asked for, whatever the runner is busy with: dimmed until it begins.
		release();
		await settle();
		expect(view().starting).toBe('water');
		expect(label()).toBe('Start');
		expect(big().getAttribute('aria-disabled')).toBe('true');
		await tap();
		expect(startMachineSpy).toHaveBeenCalledTimes(1);
		await machine(6, 5);
		expect(label()).toBe('Stop');
		expect(big().disabled).toBe(false);
		await tap();
		expect(asked.mock.calls).toEqual([[MachineState.Idle]]);
		await settle();

		// The link back but not all read yet: the water's Stop answers, as
		// Brew's phone banner; a shot's is greyed, as Brew's button.
		expect(label()).toBe('Stop');
		app.state.patch({ de1State: 'subscribing' });
		expect(big().disabled).toBe(false);
		app.state.patch({ shotStarting: true });
		expect(label()).toBe('Stop');
		expect(big().disabled).toBe(true);
		app.state.patch({ shotStarting: false, de1State: 'ready' });
		// Recipe input stopped (a capture waits to be saved): Stop still answers.
		const stopped = vi.spyOn(app, 'localRecipeStopped', 'get').mockReturnValue(true);
		await machine(6, 5);
		expect(label()).toBe('Stop');
		expect(big().disabled).toBe(false);
		stopped.mockRestore();
		await machine(2, 0);
		expect(label()).not.toBe('Stop');
	} finally {
		unmount(page);
		host.remove();
		app.dispose?.();
	}
});
