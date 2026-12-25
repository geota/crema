/**
 * No shot is lost around a recipe (#1187), on the real core and store: one
 * pulled at the group head after a recipe was ended early, one still
 * settling when Start is tapped, one whose checkpoint the store refuses, and
 * those after the core restarted on an internal error (#1361).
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
import { CremaBridge } from '#lib/wasm/de1_wasm.js';
import type { StoredShot } from '#lib/history/model.js';
import { recipeJournal, type EntryTaken } from '#lib/history-db/recipe-capture.js';
import { Env, openTab } from '#lib/history-db/test-kit.js';
import { freshStorage } from '#lib/history/idb-test-kit.js';
import { getHistoryStore } from '#lib/history/store.svelte.js';
import { freshFile, memoryDetails, memoryDisk } from '#lib/history-source/sqlite-kit.js';
import { RECIPE_FIXTURE, SAMPLE, drive, explicitTicks, journalFile } from '#lib/state/local-recipe-kit.js';
import { ghcInfoReply } from '#lib/testing/mmr-replies.js';
import { getProfileStore } from '#lib/profiles/index.js';
import { blankProfile } from '#lib/profiles/model.js';
import { getRecipeStore } from '#lib/brew/recipes.svelte.js';
import { RecipeRun } from '#lib/brew/recipe-run.svelte.js';
import { dismissToast, getToasts } from '#lib/components/shared/toast.svelte.js';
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

	// First: the bridge's guard keeps each method from its first call.
	const active = vi.spyOn(CremaBridge.prototype, 'setActiveProfile');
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
	/** A shot at the group head: 12 s, or an aborted 2 s. */
	const shoot = async (samples = 48) => {
		await machine(4, 5);
		for (let i = 0; i < samples; i++) {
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

		// The core restarts on an internal error: no recipe goes on, and a
		// shot is still in the inbox before anything lets go of it.
		const { localRecipe } = app as unknown as { localRecipe: { core: { debug_trap(): void } } };
		const recordCaptured = vi.spyOn(getHistoryStore(), 'recordCaptured');
		const { getBeanStore } = await import('#lib/bean/index.js');
		const { blankBean } = await import('#lib/bean/model.js');
		const beans = getBeanStore();
		beans.upsertBean({ ...blankBean('bean:example'), name: 'Example bag', bagSize: 60, remaining: 60 });
		beans.setActiveBean('bean:example');
		profiles.setActive('profile:example');
		await settle();
		const left = () => beans.getBean('bean:example')?.remaining;
		const toastOf = (text: string) => getToasts().find((t) => t.message.includes(text));
		expect(() => localRecipe.core.debug_trap()).toThrow();
		// The new core's first news is a shot at the group head, with nothing picked again.
		await shoot();
		expect(app.localRecipeStopped).toBe(true);
		expect(toastOf('restarted its engine')).toBeDefined();
		expect(await kept()).toBe(before + 5);
		expect(left(), 'the bag is down by the dose').toBe(42);
		const { shots } = getHistoryStore() as unknown as { shots: StoredShot[] };
		expect(shots[0]).toMatchObject({ bean: { beanId: 'bean:example' }, profileId: 'profile:example', bagDebit: 18 });
		expect(await drive(recipeInbox.entries())).toEqual([]);

		// Only in this page's memory, a reload would lose it: it says why it waits, and comes back.
		const full = vi.spyOn(recipeInbox, 'append').mockRejectedValue(new Error('disk full'));
		await shoot();
		expect(await kept()).toBe(before + 5);
		expect(app.recipeShotNotStored).toBe(true);
		const reload = toastOf('restarted its engine')!;
		reload.action!.run();
		expect(toastOf('restarted its engine')).toBeUndefined();
		expect(toastOf('Crema is still saving — the reload will be offered again')).toBeDefined();
		full.mockRestore();
		await settle(30_000);
		expect(await kept()).toBe(before + 6);
		expect(app.recipeShotNotStored).toBe(false);
		expect(left()).toBe(24);
		expect(toastOf('restarted its engine')).toBeDefined();

		// An aborted pull's Undo: refused while the storage is full, then stored first and written.
		await shoot(8);
		expect(await kept()).toBe(before + 6);
		const noRoom = vi.spyOn(recipeInbox, 'appendUnowned').mockRejectedValueOnce(new Error('disk full'));
		const undo = async (text: string) => {
			const offer = toastOf(text)!;
			dismissToast(offer.id);
			offer.action!.run();
			await settle();
		};
		await undo('Aborted shot discarded');
		expect(await kept()).toBe(before + 6);
		await undo('Couldn’t save the discarded shot');
		expect(noRoom.mock.calls.map(([id]) => id.startsWith('keep-shot:'))).toEqual([true, true]);
		expect(await kept()).toBe(before + 7);
		expect(recordCaptured, 'nothing went around the inbox').not.toHaveBeenCalled();
		expect(app.localRecipeStopped).toBe(true);
		expect(app.localRecipeView).toBeNull();
		expect(left(), 'the aborted pull once, its Undo nothing more').toBe(6);

		// Another restart, on a cleaning profile: its run is no shot, and takes nothing.
		profiles.save({ ...blankProfile(), id: 'profile:cleaning', name: 'Example cleaning', dose: 18, beverageType: 'cleaning' });
		profiles.setActive('profile:cleaning');
		await settle();
		active.mockClear();
		expect(() => localRecipe.core.debug_trap()).toThrow();
		await shoot();
		expect(await kept()).toBe(before + 7);
		expect(left()).toBe(6);
		// No step, so no weight exit that would have the core skip one.
		expect(active.mock.calls.map(([json]) => (JSON.parse(json!) as { steps: unknown[] }).steps)).toEqual([[]]);
	} finally {
		app.dispose();
	}
});
