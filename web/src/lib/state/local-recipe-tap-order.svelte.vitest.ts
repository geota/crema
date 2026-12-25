/**
 * A tap that waits its turn behind device input, ticks or a save, on the real
 * core and store: it is never refused for being older than the core's clock
 * (as Android's was), and never lands on a step it wasn't made on. Its own
 * file: the local recipe session is one per module load.
 */
import { vi } from 'vitest';
vi.hoisted(() => vi.stubEnv('VITE_RECIPE_BOOT', '1'));
const { bootHistoryDb } = vi.hoisted(() => ({ bootHistoryDb: vi.fn() }));
vi.mock('#lib/history-db/start.js', async (importOriginal) => ({
	...(await importOriginal<typeof import('#lib/history-db/start.js')>()),
	bootHistoryDb,
	stagedBootActive: () => false
}));

import { afterEach, beforeEach, expect, test } from 'vitest';
import { RunActionKind, RunPhase } from '#lib/core/crema-core.js';
import type { CremaCore } from '#lib/core/index.js';
import { recipeJournal } from '#lib/history-db/recipe-capture.js';
import { Env, openTab } from '#lib/history-db/test-kit.js';
import { freshStorage } from '#lib/history/idb-test-kit.js';
import { freshFile, memoryDetails, memoryDisk } from '#lib/history-source/sqlite-kit.js';
import { bookoo, drive, explicitTicks, journalFile } from '#lib/state/local-recipe-kit.js';
import { getRecipeStore } from '#lib/brew/recipes.svelte.js';
import { RecipeRun } from '#lib/brew/recipe-run.svelte.js';
import { getToasts } from '#lib/components/shared/toast.svelte.js';

const hand = (id: string) => ({ id, kind: 'instruction', body: 'Example' });
const RECIPE = { v: 1, id: 'recipe:example', name: 'Example', createdAt: 1, updatedAt: 1, steps: [
	hand('s_hand0001'), hand('s_hand0002'), hand('s_hand0003'),
	{ id: 's_wait0001', kind: 'wait', durationS: 30, advance: 'auto' },
	hand('s_hand0004'), hand('s_hand0005')
] };

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

test('a tap waiting behind device input and ticks is taken, and only on the step it showed', async () => {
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
	const { createBootedApp } = await import('#lib/state/app-boot.svelte.js');
	const apps = await import('#lib/state/app.svelte.js');
	const app = await drive(
		createBootedApp(null, { enabled: true, history: () => bootHistoryDb(), recipes: apps.createLocalRecipeApp, facade: apps.createCremaApp })
	);
	explicitTicks(app);
	const core = (app as unknown as { core: CremaCore }).core;
	const raw = await drive((await import('#lib/core/index.js')).loadCore());
	getRecipeStore().putDoc(RECIPE);

	let run!: RecipeRun;
	const stop = $effect.root(() => { run = new RecipeRun({ app: () => app, scaleConnected: () => false, recipeId: () => RECIPE.id }); });
	const told = () => getToasts().map((t) => t.message).filter((m) => !m.startsWith('Scale battery'));
	const at = () => app.localRecipeView!.current;
	/** The core busy with an input for `ms`, then while `during` queues more, 200 ms apart; then everything settles. */
	const whileBusy = async (during: (() => Promise<unknown>)[], ms = 1) => {
		let free!: () => void;
		const gate = new Promise<void>((r) => (free = r));
		const slow = vi.spyOn(raw, 'onTick').mockImplementationOnce(async () => { await gate; return { events: [], commands: [] }; });
		const held = core.onTick(performance.now());
		await vi.advanceTimersByTimeAsync(ms);
		const queued: Promise<unknown>[] = [];
		for (const input of during) {
			queued.push(input());
			await vi.advanceTimersByTimeAsync(200);
		}
		free();
		await drive(Promise.all([held, ...queued]));
		slow.mockRestore();
	};
	const tick = () => core.onTick(performance.now());
	const weigh = () => core.onNotification('ScaleWeight', bookoo(3), performance.now());
	const state = () => core.onNotification('De1State', new Uint8Array([2, 0]), performance.now());
	try {
		app.state.patch({ de1State: 'ready' });
		await drive(core.connectScale('BOOKOO_SC', []));
		await drive(state());
		expect(await drive(run.armAndStart(RECIPE.id))).toBe(true);
		expect(at()).toBe('s_hand0001');

		// Input before the tap and after it: it goes, once.
		await whileBusy([tick, weigh, () => run.act(RunActionKind.Next), tick, weigh, state]);
		expect(at()).toBe('s_hand0002');
		await whileBusy([() => run.act(RunActionKind.Skip), tick, weigh]);
		expect(at()).toBe('s_hand0003');
		await whileBusy([tick, state, () => run.act(RunActionKind.Back), tick]);
		expect(at()).toBe('s_hand0002');
		await whileBusy([tick, () => run.act(RunActionKind.Pause), tick]);
		expect(app.localRecipeView!.phase).toBe(RunPhase.Paused);
		await whileBusy([tick, () => run.act(RunActionKind.Resume), tick]);
		expect(app.localRecipeView!.phase).toBe(RunPhase.Running);
		// The core's clock already past the tap's own time: the tap counts as now.
		for (const [action, then] of [[RunActionKind.Next, 's_hand0003'], [RunActionKind.Back, 's_hand0002']] as const) {
			await drive(core.onTick(performance.now() + 5_000));
			await drive(run.act(action));
			expect(at(), action).toBe(then);
			await vi.advanceTimersByTimeAsync(5_000);
		}
		expect(told()).toEqual([]);

		// The timed step ends by itself before the tap's turn: the tap was on that step.
		const late = [RunActionKind.Next, RunActionKind.Skip, RunActionKind.Back, RunActionKind.Pause, RunActionKind.End];
		for (const action of late) {
			const runId = app.localRecipeView!.runId!;
			while (at() !== 's_wait0001') {
				const back = at() === 's_hand0004';
				expect(await drive(back
					? app.localRecipeRunnerAction({ runId, action: RunActionKind.Back, stepId: 's_hand0004' })
					: app.localRecipeHandAction({ runId, action: RunActionKind.Next, stepId: at()! }))).toBeNull();
			}
			await whileBusy([tick, () => run.act(action)], 31_000);
			expect(at(), action).toBe('s_hand0004');
			expect(app.localRecipeView!.phase, action).toBe(RunPhase.Running);
			// The last one's message has gone by now.
			expect(told(), action).toEqual(['That has already moved on']);
		}
		expect(app.localRecipeStopped).toBe(false);

		// End on the step it shows still ends the run.
		await whileBusy([tick, () => run.act(RunActionKind.End), tick]);
		expect(app.localRecipeView!.phase).not.toBe(RunPhase.Running);
	} finally {
		stop();
		app.dispose();
	}
});
