/**
 * A recipe's Water step on web (R9, #808, Codex review of #1057): the "Didn't
 * start" Try again goes back through the core's admission, so a paused or
 * ended run sends nothing (A); and the core's refusal of Pause while the
 * machine pours is only a message, never a stop of recipe input (C). Its own
 * file: the local recipe session is one per module load.
 */
import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { MachineState, RunActionKind, RunPhase } from '#lib/core/crema-core.js';
import type { CremaCore } from '#lib/core/index.js';
import { recipeJournal } from '#lib/history-db/recipe-capture.js';
import { Env, openTab } from '#lib/history-db/test-kit.js';
import { freshStorage } from '#lib/history/idb-test-kit.js';
import { freshFile, memoryDetails, memoryDisk } from '#lib/history-source/sqlite-kit.js';
import { drive, explicitTicks, journalFile } from '#lib/state/local-recipe-kit.js';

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
	{ id: 's_water001', kind: 'water', amount: { mode: 'grams', value: 120 } }
] };

test('Try again after Pause or End sends no write; Pause while the machine pours is only a message', async () => {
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
	const outs: { commands?: unknown[]; events?: { type: string }[] }[] = [];
	const seam = app as unknown as { applyCoreOutput: (o: unknown, ...rest: unknown[]) => void };
	const apply = seam.applyCoreOutput.bind(app);
	vi.spyOn(seam, 'applyCoreOutput').mockImplementation((o, ...rest) => { outs.push(o as never); return apply(o, ...rest); });
	const direct = vi.spyOn(app, 'requestMachineState');
	let run!: InstanceType<typeof RecipeRun>;
	const stop = $effect.root(() => {
		run = new RecipeRun({ app: () => app, weighScaleConnected: () => false });
	});
	/** The machine never entered the pour: the core's #653 notice, then its Try again. */
	const notEntered = () => {
		apply({ events: [{ type: 'FlowNotEntered', content: { state: MachineState.HotWater, message: "Hot water didn't start" } }], commands: [] });
		const t = toasts().at(-1)!;
		expect(t.action?.label).toBe('Try again');
		return t.action!;
	};
	const writesAfter = async (retry: () => void) => {
		outs.length = 0;
		direct.mockClear();
		retry();
		await drive(Promise.resolve());
		for (let i = 0; i < 20; i++) await vi.advanceTimersByTimeAsync(1);
		return { direct: direct.mock.calls.length, outputs: outs.length };
	};
	try {
		await drive(core.onNotification('De1State', new Uint8Array([2, 0]), performance.now()));
		expect(await drive(run.arm(RECIPE.id))).toBe(true);
		await drive(run.act(RunActionKind.Start));
		await drive(run.act(RunActionKind.Next));
		expect(run.current?.id).toBe('s_water001');
		expect(run.foot).toBe('startMachine');

		// (A) Started, then paused while the DE1 is still Idle: Try again asks
		// the core again, which refuses the paused run and sends nothing.
		expect(await drive(run.startMachine())).toBe(true);
		await drive(run.act(RunActionKind.Pause));
		expect(run.phase).toBe(RunPhase.Paused);
		const afterPause = notEntered();
		expect(await writesAfter(afterPause.run)).toEqual({ direct: 0, outputs: 0 });
		expect(app.localRecipeStopped).toBe(false);

		// The same after End.
		await drive(run.act(RunActionKind.Resume));
		expect(await drive(run.startMachine())).toBe(true);
		await drive(run.act(RunActionKind.End));
		const afterEnd = notEntered();
		expect(await writesAfter(afterEnd.run)).toEqual({ direct: 0, outputs: 0 });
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
		await drive(core.onNotification('De1State', new Uint8Array([2, 0]), performance.now()));
		expect(recipeFlowRunning()).toBe(false);
		expect(app.localRecipeStopped).toBe(false);
	} finally {
		stop();
		app.dispose?.();
	}
});
