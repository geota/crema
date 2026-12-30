/**
 * A recipe's big button while the DE1 sleeps: Wake in place of a start that
 * needs the DE1, as on the Coffee button (#1299), on the real core. A tap
 * only wakes it. Its own file: the local recipe session is one per module load.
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
import { finger } from '#lib/testing/pointers.js';
import WithAppContext from '#lib/testing/WithAppContext.svelte';
import BrewDashboard from './BrewDashboard.svelte';
import { RunActionKind, RunPhase } from '#lib/core/crema-core.js';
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

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

const [setup, shot] = RECIPE_FIXTURE.steps;
/** A step by hand, then the shot: the DE1 is needed later on. */
const RECIPE = { ...RECIPE_FIXTURE, id: 'recipe:wake', steps: [setup, shot] };
const BY_HAND = { ...RECIPE_FIXTURE, id: 'recipe:hand', steps: [setup, { id: 's_serve001', kind: 'instruction', body: 'Serve' }] };

const SLEEP = 0;
const IDLE = 2;

test('a recipe that needs the sleeping DE1 shows Wake, and a tap only wakes it', async () => {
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
	getRecipeStore().putDoc(BY_HAND);
	getBrewSelectionStore().pickRecipe(RECIPE.id);
	const wake = vi.spyOn(app, 'wakeMachine').mockResolvedValue();
	const asked = vi.spyOn(app, 'requestMachineState');
	const arm = vi.spyOn(app, 'armLocalRecipe');
	const startMachine = vi.spyOn(app, 'localRecipeStartMachine');

	const host = document.body.appendChild(document.createElement('div'));
	const show = () =>
		mount(WithAppContext, {
			target: host,
			props: { app, component: BrewDashboard, props: { get ui() { return app.state.current; } } }
		});
	let page = show();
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
	const machine = async (state: number, sub = 0) => {
		await drive(core.onNotification('De1State', new Uint8Array([state, sub]), performance.now()));
		await settle();
	};
	const view = () => app.localRecipeView;
	try {
		app.state.patch({ de1State: 'ready' });
		await drive(core.onNotification('De1MmrRead', ghcInfoReply(0), performance.now()));

		// Picked, with no run, on both layouts.
		for (const small of [true, false]) {
			unmount(page);
			phone.current = small;
			page = show();
			wake.mockClear();
			await machine(IDLE);
			expect(label()).toBe('Start');
			await machine(SLEEP);
			expect(label()).toBe('Wake');
			expect(big().disabled).toBe(false);
			await tap();
			expect(wake).toHaveBeenCalledTimes(1);
			expect(arm).not.toHaveBeenCalled();
			expect(view()?.runId ?? null).toBeNull();
		}

		// A press begun on Wake, the DE1 awake before its release, starts
		// nothing; nor does one begun on Start wake it.
		wake.mockClear();
		const waking = big();
		down(waking);
		await machine(IDLE);
		expect(label()).toBe('Start');
		await up(waking);
		const starting = big();
		down(starting);
		await machine(SLEEP);
		await up(starting);
		expect(wake).not.toHaveBeenCalled();
		expect(arm).not.toHaveBeenCalled();

		// Not connected: Start, as before.
		app.state.patch({ de1State: 'disconnected' });
		expect(label()).toBe('Start');
		app.state.patch({ de1State: 'ready' });

		// By hand only: Start, whatever the DE1 does.
		getBrewSelectionStore().pickRecipe(BY_HAND.id);
		await settle();
		expect(label()).toBe('Start');
		getBrewSelectionStore().pickRecipe(RECIPE.id);
		await settle();
		expect(label()).toBe('Wake');
		app.state.patch({ wakePending: true });
		expect(label()).toBe('Waking…');
		app.state.patch({ wakePending: false });

		// A run: the hand step keeps Next, the shot waiting to start is Wake.
		await machine(IDLE);
		await tap();
		expect(view()).toMatchObject({ phase: RunPhase.Running, current: 's_setup001' });
		await machine(SLEEP);
		expect(label()).toBe('Next');
		await drive(app.localRecipeHandAction({ runId: view()!.runId!, action: RunActionKind.Next, stepId: 's_setup001' }));
		await settle();
		expect(view()?.current).toBe('s_shot0001');
		expect(label()).toBe('Wake');
		// Stop wins.
		app.state.patch({ shotStarting: true });
		expect(label()).toBe('Stop');
		app.state.patch({ shotStarting: false });
		await tap();
		expect(wake).toHaveBeenCalledTimes(1);
		expect(startMachine).not.toHaveBeenCalled();
		expect(view()).toMatchObject({ phase: RunPhase.Running, current: 's_shot0001' });
		await machine(IDLE);
		expect(label()).toBe('Start');
		expect(asked).not.toHaveBeenCalled();
	} finally {
		unmount(page);
		host.remove();
		app.dispose?.();
	}
});
