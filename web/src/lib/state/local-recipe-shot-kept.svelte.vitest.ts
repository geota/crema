/**
 * No shot is lost around a recipe (#1187), on the real core and store: one
 * pulled at the group head after a recipe was ended early, one still
 * settling when Start is tapped, and one whose checkpoint the store refuses.
 * Its own file: the local recipe session is one per module load.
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
import { RunActionKind, RunPhase, StepStatus } from '#lib/core/crema-core.js';
import type { CremaCore } from '#lib/core/index.js';
import { recipeJournal, type EntryTaken } from '#lib/history-db/recipe-capture.js';
import { Env, openTab } from '#lib/history-db/test-kit.js';
import { freshStorage } from '#lib/history/idb-test-kit.js';
import { freshFile, memoryDetails, memoryDisk } from '#lib/history-source/sqlite-kit.js';
import { RECIPE_FIXTURE, SAMPLE, drive, explicitTicks, journalFile } from '#lib/state/local-recipe-kit.js';
import { ghcInfoReply } from '#lib/testing/mmr-replies.js';
import { getProfileStore } from '#lib/profiles/index.js';
import { blankProfile } from '#lib/profiles/model.js';
import { getRecipeStore } from '#lib/brew/recipes.svelte.js';
import { RecipeRun } from '#lib/brew/recipe-run.svelte.js';
import { getToasts } from '#lib/components/shared/toast.svelte.js';
import type { OnceName } from '#lib/history-db/protocol.js';

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

test('a shot around a recipe is always kept', async () => {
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
		createBootedApp(null, { enabled: true, history: () => bootHistoryDb(), recipes: apps.createLocalRecipeApp, facade: apps.createCremaApp })
	);
	explicitTicks(app);
	const core = (app as unknown as { core: CremaCore }).core;
	getRecipeStore().putDoc(RECIPE_FIXTURE);

	const settle = (ms = 200) => drive(new Promise<void>((r) => setTimeout(r, ms)));
	const machine = async (state: number, sub: number) => {
		await drive(core.onNotification('De1State', new Uint8Array([state, sub]), performance.now()));
		await settle();
	};
	/** A 12 s shot at the group head. */
	const shoot = async () => {
		await machine(4, 5);
		for (let i = 0; i < 48; i++) {
			await vi.advanceTimersByTimeAsync(250);
			await drive(core.onNotification('De1ShotSample', SAMPLE, performance.now()));
		}
		await machine(2, 0);
	};
	const kept = async () => {
		await settle(1000);
		return drive(tab.client.read<number>('count', {}));
	};
	const view = () => app.localRecipeView!;
	const start = async () => {
		let run!: RecipeRun;
		const stop = $effect.root(() => { run = new RecipeRun({ app: () => app, scaleConnected: () => false, recipeId: () => RECIPE_FIXTURE.id }); });
		try { return await drive(run.armAndStart(RECIPE_FIXTURE.id)); }
		finally { stop(); await settle(); }
	};
	try {
		app.state.patch({ de1State: 'ready' });
		await drive(core.onNotification('De1MmrRead', ghcInfoReply(0), performance.now()));
		await machine(2, 0);

		// Ended on its Shot step, before any shot: the core still holds the
		// ended run when the next shot starts.
		expect(await start()).toBe(true);
		await drive(app.localRecipeHandAction({ runId: view().runId!, action: RunActionKind.Next, stepId: 's_setup001' }));
		await drive(app.localRecipeMachineStepAction({ runId: view().runId!, action: RunActionKind.End }));
		await settle();
		expect(view().phase).toBe(RunPhase.Ended);
		const before = await kept();
		await shoot();
		expect(app.localRecipeStopped).toBe(false);
		expect(await kept()).toBe(before + 1);

		// Start while a shot settles: the core refuses, and only that.
		await machine(4, 5);
		for (let i = 0; i < 48; i++) {
			await vi.advanceTimersByTimeAsync(250);
			await drive(core.onNotification('De1ShotSample', SAMPLE, performance.now()));
		}
		expect(await start()).toBe(false);
		expect(getToasts().some((t) => t.message === 'Finish the current shot first')).toBe(true);
		expect(app.localRecipeStopped).toBe(false);
		await machine(2, 0);
		expect(await kept()).toBe(before + 2);

		// The store refuses the checkpoint a shot's start sends.
		const once = tab.client.once.bind(tab.client);
		let refused = 0;
		const verdicts: string[] = [];
		vi.spyOn(tab.client, 'once').mockImplementation((async (name: OnceName, arg?: unknown) => {
			if (name === 'recipeEntryTake' && !refused) {
				refused++;
				const verdict = await once<EntryTaken>(name, { ...(arg as object), rows: [{ row_json: '{}', heavy: null, pulled: false }] });
				verdicts.push(verdict.state === 'done' ? verdict.write.state : verdict.state);
				return verdict;
			}
			return once(name, arg);
		}) as typeof tab.client.once);
		await shoot();
		expect(refused).toBe(1);
		expect(verdicts).toEqual(['setAside']);
		expect(app.state.current.eventLog.some((l) => l.text.includes('Recipe capture refused: '))).toBe(true);
		// Only the run's progress: nothing to say. A line there is, is shown (#1323).
		expect(getToasts().some((t) => t.message.includes('record couldn’t be saved'))).toBe(false);
		(app as unknown as { localRecipe: { onRefused(line: string): void } }).localRecipe.onRefused('Example line');
		expect(getToasts().some((t) => t.message === 'Example line')).toBe(true);
		expect(app.localRecipeStopped).toBe(false);
		expect(await kept()).toBe(before + 3);

		// The disk is full: the shot is only in this page's memory, and its
		// hold on the machine stays, so no restore or reload goes over it.
		const { recipeInbox } = await import('#lib/history-db/recipe-capture.js');
		const { shotIsOpen } = await import('#lib/restore/tab-safety.js');
		const append = vi.spyOn(recipeInbox, 'append').mockRejectedValue(new Error('disk full'));
		expect(shotIsOpen()).toBe(false);
		await shoot();
		expect(await kept()).toBe(before + 3);
		expect(app.state.current.shotInProgress).toBe(false);
		expect(shotIsOpen()).toBe(true);
		append.mockRestore();
		await settle(30_000);
		expect(await kept()).toBe(before + 4);
		expect(shotIsOpen()).toBe(false);
	} finally {
		app.dispose();
	}
});
