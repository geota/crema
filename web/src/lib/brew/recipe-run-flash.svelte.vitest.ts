/**
 * The runner's step card flashes on the core's step cues, on the real local
 * recipe app: with the sound and vibration off too, on a phone and on the
 * wide page, and it ends.
 */
import { flushSync, mount, unmount } from 'svelte';
import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { RunActionKind } from '#lib/core/crema-core.js';
import type { CremaCore } from '#lib/core/index.js';
import { recipeJournal } from '#lib/history-db/recipe-capture.js';
import { Env, openTab } from '#lib/history-db/test-kit.js';
import { freshStorage } from '#lib/history/idb-test-kit.js';
import { freshFile, memoryDetails, memoryDisk } from '#lib/history-source/sqlite-kit.js';
import { brewCueHapticsOn, brewCueSoundOn, getSettingsStore } from '#lib/settings/index.js';
import { advance, drive, explicitTicks, journalFile } from '#lib/state/local-recipe-kit.js';
import { getRecipeStore } from './recipes.svelte';

const { bootHistoryDb } = vi.hoisted(() => ({ bootHistoryDb: vi.fn() }));
vi.mock('#lib/history-db/start.js', async (importOriginal) => ({
	...(await importOriginal<typeof import('#lib/history-db/start.js')>()),
	bootHistoryDb,
	stagedBootActive: () => false
}));

beforeEach(() => vi.useFakeTimers());
afterEach(() => {
	vi.useRealTimers();
	document.body.innerHTML = '';
});

const wait = (id: string) => ({ id, kind: 'wait', durationS: 30, advance: 'manual' });
const RECIPE = { v: 1, id: 'recipe:example-waits', name: 'Example waits', steps: [wait('s_wait0001'), wait('s_wait0002'), wait('s_wait0003')], createdAt: 1, updatedAt: 1 };

test('each step cue flashes the step card, with the sound off, and the flash ends', async () => {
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
	expect(app.localRecipesEnabled).toBe(true);

	const core = (app as unknown as { core: CremaCore }).core;
	const { RecipeRun, STEP_FLASH_MS } = await import('./recipe-run.svelte');
	expect(getRecipeStore().putDoc(RECIPE)).toBe(true);

	getSettingsStore().set('brewCueSound', false);
	getSettingsStore().set('brewCueHaptics', false);
	const prefs = getSettingsStore().current;
	expect([brewCueSoundOn(prefs), brewCueHapticsOn(prefs)]).toEqual([false, false]);

	let run!: InstanceType<typeof RecipeRun>;
	const stop = $effect.root(() => {
		run = new RecipeRun({ app: () => app, scaleConnected: () => false, recipeId: () => RECIPE.id });
	});
	const { default: RecipeRunner } = await import('#lib/components/brew/manual/RecipeRunner.svelte');
	const pages = [true, false].map((phone) =>
		mount(RecipeRunner, { target: document.body, props: { run, connected: false, weightG: null, flowGs: null, phone } })
	);
	/** What both pages' step cards flash on, and the classes that draw it. */
	const flash = () => {
		flushSync();
		const cards = [...document.querySelectorAll<HTMLElement>('.rr-card')];
		expect(cards).toHaveLength(2);
		const [a, b] = cards.map((c) => [c.dataset.cue ?? null, ...['is-cue-step', 'is-cue-approach'].filter((k) => c.classList.contains(k))]);
		expect(a).toEqual(b);
		return a;
	};
	const tickAfter = async (ms: number) => {
		await advance(ms);
		await drive(core.onTick(performance.now()));
		flushSync();
		await advance(50);
	};
	try {
		await drive(run.arm(RECIPE.id));
		await drive(run.act(RunActionKind.Start));
		await advance(50);
		// The start is the person's own tap: no cue.
		expect(flash()).toEqual([null]);

		await tickAfter(28_000);
		expect(flash()).toEqual(['approach', 'is-cue-approach']);
		await advance(STEP_FLASH_MS);
		expect(flash()).toEqual([null]);

		await tickAfter(1_500);
		expect(flash()).toEqual(['boundary', 'is-cue-step']);
		await advance(STEP_FLASH_MS);
		expect(flash()).toEqual([null]);

		await drive(run.act(RunActionKind.Next));
		flushSync();
		await advance(50);
		expect(run.view?.current).toBe('s_wait0002');
		expect(flash()).toEqual(['step', 'is-cue-step']);

		// The same kind again plays again: off for a frame, then its own full time.
		await advance(600);
		await drive(run.act(RunActionKind.Next));
		expect(run.view?.current).toBe('s_wait0003');
		expect(flash()).toEqual([null]);
		await advance(600);
		expect(flash()).toEqual(['step', 'is-cue-step']);
		await advance(STEP_FLASH_MS);
		expect(flash()).toEqual([null]);

		// A page opened later doesn't flash for a cue already past.
		let late!: InstanceType<typeof RecipeRun>;
		const stopLate = $effect.root(() => {
			late = new RecipeRun({ app: () => app, scaleConnected: () => false });
		});
		flushSync();
		await advance(50);
		expect(late.flash).toBeNull();
		stopLate();

		// A hidden page draws no frame: the cue is over by the time it shows again.
		let frame: FrameRequestCallback | null = null;
		const raf = vi.spyOn(globalThis, 'requestAnimationFrame').mockImplementation((f) => ((frame = f), 1));
		const cancel = vi.spyOn(globalThis, 'cancelAnimationFrame').mockImplementation(() => void (frame = null));
		app.stepCue = { kind: 'boundary' };
		flushSync();
		expect(frame).not.toBeNull();
		await advance(STEP_FLASH_MS);
		expect(frame).toBeNull();
		expect(flash()).toEqual([null]);
		raf.mockRestore();
		cancel.mockRestore();
	} finally {
		for (const p of pages) void unmount(p);
		stop();
		app.dispose?.();
	}
});
