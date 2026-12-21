/**
 * Start keeps its order and loses only the wait (X62) on web: behind this
 * page's recipe input already queued (an End, a machine notification) it
 * waits its turn, as before, and the core answers for the run as it then
 * is. Its own file: the local recipe session is one per module load.
 */
import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { RunActionKind } from '#lib/core/crema-core.js';
import type { CremaCore } from '#lib/core/index.js';
import { RECIPE_CAPTURE_LOCK, recipeJournal } from '#lib/history-db/recipe-capture.js';
import { releaseAppOwner, takeAppOwner } from '#lib/state/boot-admission.js';
import { Env, openTab } from '#lib/history-db/test-kit.js';
import { freshStorage } from '#lib/history/idb-test-kit.js';
import { freshFile, memoryDetails, memoryDisk } from '#lib/history-source/sqlite-kit.js';
import { RECIPE_FIXTURE as RECIPE, drive, explicitTicks, journalFile } from '#lib/state/local-recipe-kit.js';

const { bootHistoryDb } = vi.hoisted(() => ({ bootHistoryDb: vi.fn() }));
vi.mock('#lib/history-db/start.js', async (importOriginal) => ({
	...(await importOriginal<typeof import('#lib/history-db/start.js')>()),
	bootHistoryDb,
	stagedBootActive: () => false
}));

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

test('a Start behind a queued End or a queued espresso waits its turn and is refused', async () => {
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

	const { getProfileStore } = await import('#lib/profiles/index.js');
	const { blankProfile } = await import('#lib/profiles/model.js');
	const profiles = getProfileStore();
	await drive(profiles.ensureLoaded());
	profiles.save({ ...blankProfile(), id: 'profile:example', name: 'Example', dose: 18, yieldOut: 36 });
	const { getRecipeStore } = await import('./recipes.svelte');
	vi.spyOn(getRecipeStore(), 'docJson').mockImplementation((id) => (id === RECIPE.id ? JSON.stringify(RECIPE) : null));

	// This tab owns the recipe app, as its boot makes it (`takeAppOwner`).
	expect(await drive(takeAppOwner())).toBe(true);
	const { createBootedApp } = await import('#lib/state/app-boot.svelte.js');
	const apps = await import('#lib/state/app.svelte.js');
	const app = await drive(
		createBootedApp(null, { enabled: true, history: () => bootHistoryDb(), recipes: apps.createLocalRecipeApp, facade: apps.createCremaApp })
	);
	explicitTicks(app);
	const { RecipeRun } = await import('./recipe-run.svelte');
	const core = (app as unknown as { core: CremaCore }).core;
	const outs: unknown[] = [];
	// The core's outputs as the app applies them (a private seam).
	const seam = app as unknown as { applyCoreOutput: (o: unknown, ...rest: unknown[]) => void };
	const apply = seam.applyCoreOutput.bind(app);
	vi.spyOn(seam, 'applyCoreOutput').mockImplementation((o, ...rest) => { outs.push(o); return apply(o, ...rest); });
	let run!: InstanceType<typeof RecipeRun>;
	const stop = $effect.root(() => {
		run = new RecipeRun({ app: () => app, scaleConnected: () => false });
	});
	try {
		await drive(core.onNotification('De1State', new Uint8Array([2, 0]), performance.now()));
		const toasts = (await import('#lib/components/shared/toast.svelte.js')).getToasts;
		profiles.setActive(null);
		const onShot = async () => {
			expect(await drive(run.arm(RECIPE.id))).toBe(true);
			await drive(run.act(RunActionKind.Start));
			await drive(run.act(RunActionKind.Next));
			expect(run.current?.id).toBe('s_shot0001');
		};
		/** Another writer holds the recipe lock past the lease's wait while [queue] runs. */
		const lockedElsewhere = async (queue: () => Promise<unknown>[]) => {
			let release!: () => void;
			const held = new Promise<void>((done) => { release = done; });
			void env.locks.forCtx('tab-elsewhere').request(RECIPE_CAPTURE_LOCK, { mode: 'exclusive' }, () => held);
			await drive(Promise.resolve());
			const queued = queue();
			await vi.advanceTimersByTimeAsync(500);
			release();
			return await drive(Promise.all(queued));
		};
		const started = () => outs.flatMap((o) => (o as { events?: { type: string }[] }).events ?? []).some((e) => e.type === 'ShotStartProgress');

		// End is queued behind the lock; the Start after it waits its turn and
		// finds the run ended: nothing goes to the machine.
		await onShot();
		outs.length = 0;
		const [, start] = await lockedElsewhere(() => [run.act(RunActionKind.End), run.startMachine()]);
		expect(app.localRecipeView?.phase).toBe('ended');
		expect(start).toBe(false);
		expect(toasts().at(-1)?.message).toBe('That has already moved on');
		expect(started()).toBe(false);

		// An espresso began at the group head, its notification queued behind
		// the lock; the Start after it sees the shot, not the Idle before it.
		await onShot();
		outs.length = 0;
		const [, again] = await lockedElsewhere(() => [core.onNotification('De1State', new Uint8Array([4, 5]), performance.now()), run.startMachine()]);
		expect(again).toBe(false);
		expect(started()).toBe(false);
		expect(toasts().at(-1)?.message).toBe('Finish the current shot first');
	} finally {
		stop();
		app.dispose?.();
		releaseAppOwner();
	}
});
