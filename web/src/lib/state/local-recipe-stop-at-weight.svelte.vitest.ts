/**
 * Stop at weight keeps working when a recipe can't be saved (#1187), on the
 * real core and store with a scale: while the store refuses every capture,
 * and after a lost reply has stopped recipes. The shots are kept too.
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
import { RunActionKind, StopReason } from '#lib/core/crema-core.js';
import type { CremaCore } from '#lib/core/index.js';
import { recipeInbox, recipeJournal, recipeRefused, type EntryTaken } from '#lib/history-db/recipe-capture.js';
import type { OnceName } from '#lib/history-db/protocol.js';
import { Env, openTab } from '#lib/history-db/test-kit.js';
import { freshStorage } from '#lib/history/idb-test-kit.js';
import { freshFile, memoryDetails, memoryDisk } from '#lib/history-source/sqlite-kit.js';
import { RECIPE_FIXTURE, SAMPLE, bookoo, drive, explicitTicks, journalFile } from '#lib/state/local-recipe-kit.js';
import { ghcInfoReply } from '#lib/testing/mmr-replies.js';
import { getProfileStore } from '#lib/profiles/index.js';
import { blankProfile } from '#lib/profiles/model.js';
import { getRecipeStore } from '#lib/brew/recipes.svelte.js';
import { RecipeRun } from '#lib/brew/recipe-run.svelte.js';

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

test('stop at weight works, and shots are kept, while a recipe cannot be saved (#1187)', async () => {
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

	/** No input fails for a save's sake. */
	const failed: string[] = [];
	const hear = (source: 'De1State' | 'De1ShotSample' | 'ScaleWeight', bytes: Uint8Array) =>
		drive(core.onNotification(source, bytes, performance.now()).catch((e: Error) => { failed.push(e.message); }));
	const settle = (ms = 200) => drive(new Promise<void>((r) => setTimeout(r, ms)));
	const machine = async (state: number, sub: number) => {
		await hear('De1State', new Uint8Array([state, sub]));
		await settle();
	};
	const weigh = (g: number) => hear('ScaleWeight', bookoo(g));
	/** A shot into the cup on the scale, up to 60 g: past the profile's 45 g. */
	const shoot = async () => {
		await machine(4, 5);
		for (let i = 1; i <= 200; i++) {
			await vi.advanceTimersByTimeAsync(100);
			if (i % 2) await hear('De1ShotSample', SAMPLE);
			await weigh(Math.round(i * 3) / 10);
		}
		const stopped = app.state.current.lastStopReason;
		await machine(2, 0);
		for (let i = 0; i < 32; i++) {
			await vi.advanceTimersByTimeAsync(250);
			await weigh(60);
		}
		await weigh(0);
		return stopped;
	};
	const kept = async () => {
		await settle(1000);
		return drive(tab.client.read<number>('count', {}));
	};
	const start = async () => {
		let run!: RecipeRun;
		const stop = $effect.root(() => { run = new RecipeRun({ app: () => app, scaleConnected: () => false, recipeId: () => RECIPE_FIXTURE.id }); });
		try { return await drive(run.armAndStart(RECIPE_FIXTURE.id)); }
		finally { stop(); await settle(); }
	};
	const verdicts: string[] = [];
	let answer: ((commit: unknown) => Promise<unknown>) | null = null;
	const once = tab.client.once.bind(tab.client);
	vi.spyOn(tab.client, 'once').mockImplementation((async (name: OnceName, arg?: unknown) =>
		name === 'recipeEntryTake' && answer ? answer(arg) : once(name, arg)) as typeof tab.client.once);
	try {
		app.state.patch({ de1State: 'ready' });
		await drive(core.onNotification('De1MmrRead', ghcInfoReply(0), performance.now()));
		await drive(core.connectScale('BOOKOO_SC', []));
		await machine(2, 0);
		await drive(app.applyStopOnWeight(true));
		await drive(app.setDesiredProfile(profiles.get('profile:example')!));
		expect(await start()).toBe(true);
		await drive(app.localRecipeHandAction({ runId: app.localRecipeView!.runId!, action: RunActionKind.Next, stepId: 's_setup001' }));
		const before = await kept();

		// The store refuses every capture.
		answer = async (commit) => {
			const verdict = await once<EntryTaken>('recipeEntryTake', { ...(commit as object), run_id: 'run:another' });
			verdicts.push(verdict.state === 'done' ? verdict.write.state : verdict.state);
			return verdict;
		};
		expect(await shoot()).toBe(StopReason.Weight);
		expect(app.localRecipeStopped).toBe(false);
		expect(await kept()).toBe(before + 1);
		expect(app.state.current.eventLog.some((l) => l.text.includes('Recipe capture refused: '))).toBe(true);
		expect(new Set(verdicts)).toEqual(new Set(['setAside']));
		expect((await drive(recipeRefused.entries())).length).toBeGreaterThan(0);
		expect(await drive(recipeJournal.read())).toBeNull();

		// Its replies are lost: the shots wait, and nothing stops.
		answer = async () => { throw new Error('lost reply'); };
		app.state.patch({ lastStopReason: null });
		expect(await shoot()).toBe(StopReason.Weight);
		expect(app.localRecipeStopped).toBe(false);
		app.state.patch({ lastStopReason: null });
		expect(await shoot()).toBe(StopReason.Weight);
		expect(failed).toEqual([]);
		expect(app.state.current.eventLog.some((l) => l.text.includes('Recipe capture outage: lost reply'))).toBe(true);
		expect((await drive(recipeInbox.entries())).filter((e) => e.core.includes('"shot"'))).toHaveLength(2);
		// Back again: both are saved by the consumer's own next try.
		answer = null;
		const rows = await kept();
		await vi.advanceTimersByTimeAsync(30_000);
		expect(await kept()).toBe(rows + 2);
		expect(await drive(recipeInbox.entries())).toEqual([]);
	} finally {
		app.dispose();
	}
});
