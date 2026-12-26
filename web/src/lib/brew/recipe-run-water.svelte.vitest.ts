/**
 * A recipe's Water step on web (R9, #808, Codex review of #1057): a pour the
 * machine never begins says so with no Try again, since the runner's Start is
 * its retry, through the core's admission, so a paused or ended run sends
 * nothing (A); and the core's refusal of Pause while the machine pours is
 * only a message, never a stop of recipe input (C). Its own file: the local
 * recipe session is one per module load.
 */
import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { MachineState, RunActionKind, RunPhase } from '#lib/core/crema-core.js';
import type { CremaCore } from '#lib/core/index.js';
import { recipeJournal } from '#lib/history-db/recipe-capture.js';
import { Env, openTab } from '#lib/history-db/test-kit.js';
import { freshStorage } from '#lib/history/idb-test-kit.js';
import { freshFile, memoryDetails, memoryDisk } from '#lib/history-source/sqlite-kit.js';
import { drive, explicitTicks, journalFile } from '#lib/state/local-recipe-kit.js';
import { ghcInfoReply } from '#lib/testing/mmr-replies.js';

const { bootHistoryDb } = vi.hoisted(() => ({ bootHistoryDb: vi.fn() }));
vi.mock('#lib/history-db/start.js', async (importOriginal) => ({
	...(await importOriginal<typeof import('#lib/history-db/start.js')>()),
	bootHistoryDb,
	stagedBootActive: () => false
}));

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

const RECIPE = { v: 1, id: 'recipe:water', name: 'Water', createdAt: 1, updatedAt: 1, steps: [
	{ id: 's_setup001', kind: 'instruction', body: 'Prepare the cup' },
	{ id: 's_water001', kind: 'water', amount: { mode: 'grams', value: 120 } },
	{ id: 's_drink001', kind: 'instruction', body: 'Enjoy' }
] };

test('a recipe pour that never began offers no Try again; Pause while the machine pours is only a message', async () => {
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

	const { getRecipeStore } = await import('./recipes.svelte');
	vi.spyOn(getRecipeStore(), 'docJson').mockImplementation((id) => (id === RECIPE.id ? JSON.stringify(RECIPE) : null));
	const { createBootedApp } = await import('#lib/state/app-boot.svelte.js');
	const apps = await import('#lib/state/app.svelte.js');
	const app = await drive(
		createBootedApp(null, { enabled: true, history: () => bootHistoryDb(), recipes: apps.createLocalRecipeApp, facade: apps.createCremaApp })
	);
	explicitTicks(app);
	const { RecipeRun } = await import('./recipe-run.svelte');
	const { recipeFlowRunning } = await import('./pick-gate');
	const core = (app as unknown as { core: CremaCore }).core;
	const toasts = (await import('#lib/components/shared/toast.svelte.js')).getToasts;
	const outs: { events?: { type: string; content?: { retry?: boolean } }[] }[] = [];
	const seam = app as unknown as {
		applyCoreOutput: (o: unknown, ...rest: unknown[]) => void;
		de1: { stateBehind: boolean; feed(source: string, data: Uint8Array, atMs: number): Promise<unknown> };
	};
	const apply = seam.applyCoreOutput.bind(app);
	const behind: boolean[] = [];
	vi.spyOn(seam, 'applyCoreOutput').mockImplementation((o, ...rest) => {
		outs.push(o as never);
		behind.push(seam.de1.stateBehind);
		return apply(o, ...rest);
	});
	const direct = vi.spyOn(app, 'requestMachineState');
	let run!: InstanceType<typeof RecipeRun>;
	const stop = $effect.root(() => {
		run = new RecipeRun({ app: () => app, scaleConnected: () => false });
	});
	/** The machine never enters the pour: past the core's 5 s, its #653 notice. */
	const neverEntered = async () => {
		outs.length = 0;
		const earlier = new Set(toasts().map((t) => t.id));
		await vi.advanceTimersByTimeAsync(5_100);
		await drive(core.onTick(performance.now()));
		const notices = outs.flatMap((o) => o.events ?? []).filter((e) => e.type === 'FlowNotEntered');
		expect(notices.length).toBeGreaterThan(0);
		expect(notices.every((e) => e.content?.retry === false)).toBe(true);
		const shown = toasts().filter((t) => !earlier.has(t.id) && t.message === 'Didn’t start · press it on the machine');
		expect(shown).toHaveLength(1);
		return shown[0];
	};
	try {
		// A machine that takes app starts (no GHC): the 5 s entry wait.
		await drive(core.onNotification('De1MmrRead', ghcInfoReply(0), performance.now()));
		await drive(core.onNotification('De1State', new Uint8Array([2, 0]), performance.now()));
		expect(await drive(run.arm(RECIPE.id))).toBe(true);
		await drive(run.act(RunActionKind.Start));
		await drive(run.act(RunActionKind.Next));
		expect(run.current?.id).toBe('s_water001');
		expect(run.foot).toBe('startMachine');

		// (A) Started, then paused while the DE1 is still Idle: the notice
		// offers nothing to retry, and nothing went to the machine but the
		// core's own start.
		expect(await drive(run.startMachine())).toBe(true);
		await drive(run.act(RunActionKind.Pause));
		expect(run.phase).toBe(RunPhase.Paused);
		const afterPause = await neverEntered();
		expect(afterPause.action).toBeUndefined();
		// The runner's Start is the retry: refused while paused.
		await drive(run.act(RunActionKind.Resume));
		expect(run.foot).toBe('startMachine');

		// The same after End.
		expect(await drive(run.startMachine())).toBe(true);
		await drive(run.act(RunActionKind.End));
		expect((await neverEntered()).action).toBeUndefined();
		expect(direct).not.toHaveBeenCalled();
		expect(app.localRecipeStopped).toBe(false);

		// (C) A new run pours: the core takes no Pause while the water runs,
		// and its refusal is a message; recipe input goes on.
		expect(await drive(run.arm(RECIPE.id))).toBe(true);
		await drive(run.act(RunActionKind.Start));
		await drive(run.act(RunActionKind.Next));
		expect(await drive(run.startMachine())).toBe(true);
		await drive(core.onNotification('De1State', new Uint8Array([6, 5]), performance.now()));
		expect(recipeFlowRunning()).toBe(true);
		const before = toasts().length;
		await drive(run.act(RunActionKind.Pause));
		expect(toasts().length).toBe(before + 1);
		expect(toasts().at(-1)?.kind).toBe('info');
		expect(run.phase).toBe(RunPhase.Running);
		expect(app.localRecipeStopped).toBe(false);
		// Input still flows: the pour ends and the step is done.
		app.stepCue = null;
		behind.length = 0;
		const idle = seam.de1.feed('De1State', new Uint8Array([2, 0]), performance.now());
		expect(seam.de1.stateBehind).toBe(true);
		// The DE1's word on a Stop waits its turn behind that report.
		const order: string[] = [];
		void idle.then(() => order.push('report'));
		const taken = core.stopWritten(performance.now()).then(() => order.push('stop'));
		await drive(idle);
		await drive(taken);
		expect(order).toEqual(['report', 'stop']);
		// #864: what the report's own output sends isn't refused for that report.
		expect(behind[0]).toBe(false);
		expect(recipeFlowRunning()).toBe(false);
		// The machine's own end moved the run on: that is the next step's cue, from the app, not from Brew's page.
		expect(run.view?.current).toBe('s_drink001');
		expect(app.stepCue).toEqual({ kind: 'step' });
		expect(app.localRecipeStopped).toBe(false);
	} finally {
		stop();
		app.dispose?.();
	}
});
