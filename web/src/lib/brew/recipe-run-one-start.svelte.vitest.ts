/**
 * One tap starts a recipe, and the Done card stays (Android #1060): the
 * foot's Start arms and starts the selected recipe at once; Done leaves the
 * run's card up past the core's 60 s fade until the next run moves or it is
 * closed, and a closed card doesn't come back.
 */
import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { flushSync } from 'svelte';
import { HeadlessSource, RunActionKind, RunPhase, type DoneCard, type RecipeRunView } from '#lib/core/crema-core.js';
import { recipeJournal } from '#lib/history-db/recipe-capture.js';
import { Env, openTab } from '#lib/history-db/test-kit.js';
import { freshStorage } from '#lib/history/idb-test-kit.js';
import { freshFile, memoryDetails, memoryDisk } from '#lib/history-source/sqlite-kit.js';
import { drive, explicitTicks, journalFile } from '#lib/state/local-recipe-kit.js';
import { finishedAfter, runFoot } from './recipe-run.svelte';

const { bootHistoryDb } = vi.hoisted(() => ({ bootHistoryDb: vi.fn() }));
vi.mock('#lib/history-db/start.js', async (importOriginal) => ({
	...(await importOriginal<typeof import('#lib/history-db/start.js')>()),
	bootHistoryDb,
	stagedBootActive: () => false
}));

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

test('the Done card outlives the fade until a run moves; a closed one stays closed', () => {
	const card = (runId: string) => ({ runId, lines: [], durationMs: 1, fadesAtMs: 0 }) as DoneCard;
	const view = (phase: RunPhase, done?: DoneCard) => ({ runId: 'run:next', recipeName: 'Sample brew', phase, done, steps: [] }) as unknown as RecipeRunView;
	const shown = finishedAfter(null, view(RunPhase.Armed, card('run:1')), null);
	expect(shown).toEqual({ card: card('run:1'), recipeName: 'Sample brew' });
	// The core's card faded (gone from the view): still shown.
	expect(finishedAfter(shown, view(RunPhase.Armed), null)).toBe(shown);
	// The next run moves: gone.
	expect(finishedAfter(shown, view(RunPhase.Running), null)).toBeNull();
	// A hub armed one: its card says so in the Done card's place.
	expect(finishedAfter(shown, { ...view(RunPhase.Armed, card('run:1')), armedBy: HeadlessSource.Mqtt }, null)).toBeNull();
	// Closed: it doesn't come back while the core still shows it.
	expect(finishedAfter(null, view(RunPhase.Armed, card('run:1')), 'run:1')).toBeNull();
	// A newer run's card replaces it.
	expect(finishedAfter(shown, view(RunPhase.Armed, card('run:2')), 'run:1')?.card.runId).toBe('run:2');
});

test('an armed run of another recipe than Brew shows is re-armed by Start, not started', () => {
	const armed = { runId: 'run:1', recipeId: 'recipe:a', phase: RunPhase.Armed, steps: [], current: undefined } as unknown as RecipeRunView;
	expect(runFoot(armed, 'recipe:a')).toBe('start');
	expect(runFoot(armed, 'recipe:b')).toBe('arm');
	expect(runFoot(armed)).toBe('start');
});

test('one Start arms and starts; Done shows its card until it is closed', async () => {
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

	const { createBootedApp, appBoot, bootedRecipeView } = await import('#lib/state/app-boot.svelte.js');
	const apps = await import('#lib/state/app.svelte.js');
	// The switch is off in the build; this drives the recipe boot it gates.
	const app = await drive(
		createBootedApp(null, { enabled: true, history: () => bootHistoryDb(), recipes: apps.createLocalRecipeApp, facade: apps.createCremaApp })
	);
	explicitTicks(app);
	expect(appBoot.kind).toBe('recipes');
	expect(app.localRecipesEnabled).toBe(true);

	const { RecipeRun } = await import('./recipe-run.svelte');
	let selected: string | null = 'builtin:kasuya-4-6';
	let run!: InstanceType<typeof RecipeRun>;
	const stop = $effect.root(() => {
		run = new RecipeRun({ app: () => app, scaleConnected: () => true, recipeId: () => selected });
	});
	try {
		expect(run.foot).toBe('arm');
		expect(await drive(run.armAndStart('builtin:kasuya-4-6'))).toBe(true);
		flushSync();
		expect(run.phase).toBe(RunPhase.Running);
		const runId = run.view!.runId!;
		for (let i = 0; i < 20 && run.live; i++) await drive(run.act(RunActionKind.Next));
		flushSync();
		// Done: the next cup is armed under the card.
		expect(run.phase).toBe(RunPhase.Armed);
		expect(run.finished?.card.runId).toBe(runId);
		expect(run.finished?.recipeName).toBe(run.view?.recipeName);
		expect(run.finished!.card.durationMs).toBeGreaterThanOrEqual(0);
		// Past the core's fade, still shown.
		vi.advanceTimersByTime(120_000);
		await drive(Promise.resolve());
		flushSync();
		expect(run.finished?.card.runId).toBe(runId);
		run.closeFinished();
		flushSync();
		expect(run.finished).toBeNull();
		// Another recipe picked while the next cup is armed: Start re-arms it.
		selected = 'builtin:other';
		expect(runFoot(run.view, selected)).toBe('arm');
	} finally {
		stop();
		app.dispose?.();
	}
});
