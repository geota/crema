/**
 * The recipe runner's cues on the real local recipe app: each moment is one
 * cue, heard, felt and flashed on the step card from the same place. The card
 * flashes with the sound and vibration off too, on a phone and on the wide
 * page, and the flash ends.
 */
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { flushSync, mount, unmount } from 'svelte';
import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { RunActionKind, RunPhase } from '#lib/core/crema-core.js';
import type { CremaCore } from '#lib/core/index.js';
import { recipeJournal } from '#lib/history-db/recipe-capture.js';
import { Env, openTab } from '#lib/history-db/test-kit.js';
import { freshStorage } from '#lib/history/idb-test-kit.js';
import { freshFile, memoryDetails, memoryDisk } from '#lib/history-source/sqlite-kit.js';
import { brewCueHapticsOn, brewCueSoundOn, getSettingsStore } from '#lib/settings/index.js';
import { advance, drive, explicitTicks, journalFile, saved } from '#lib/state/local-recipe-kit.js';
import { getRecipeStore } from './recipes.svelte';

const { bootHistoryDb } = vi.hoisted(() => ({ bootHistoryDb: vi.fn() }));
vi.mock('#lib/history-db/start.js', async (importOriginal) => ({
	...(await importOriginal<typeof import('#lib/history-db/start.js')>()),
	bootHistoryDb,
	stagedBootActive: () => false
}));

/** The tones an `AudioContext` made in a tap was asked for, Hz. */
const tones: number[] = [];
class FakeAudio {
	state = 'running';
	currentTime = 0;
	destination = {};
	createOscillator() {
		const frequency = {
			set value(hz: number) {
				tones.push(hz);
			}
		};
		return { frequency, connect: (to: unknown) => to, start: () => {}, stop: () => {} };
	}
	createGain() {
		return { gain: { setValueAtTime: () => {}, linearRampToValueAtTime: () => {} }, connect: (to: unknown) => to };
	}
}
const APPROACH = [660];
const BOUNDARY = [880, 880];
const STEP = [523, 784];
const DONE = [523, 659, 784];
const vibrate = vi.fn();
/** What was heard and felt since the last call: the tones, and how many buzzes. */
function played() {
	const out = [tones.splice(0), vibrate.mock.calls.length];
	vibrate.mockClear();
	return out;
}

beforeEach(() => {
	vi.useFakeTimers();
	vi.stubGlobal('AudioContext', FakeAudio);
	Object.defineProperty(navigator, 'vibrate', { configurable: true, value: vibrate });
});
afterEach(() => {
	vi.useRealTimers();
	vi.unstubAllGlobals();
	document.body.innerHTML = '';
});

const wait = (id: string, advance = 'manual') => ({ id, kind: 'wait', durationS: 30, advance });
const RECIPE = { v: 1, id: 'recipe:example-waits', name: 'Example waits', steps: [wait('s_wait0001'), wait('s_wait0002'), wait('s_wait0003', 'auto'), wait('s_wait0004')], createdAt: 1, updatedAt: 1 };

test('each moment of a run is one cue: played as set, and flashed on the step card whatever is set', async () => {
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

		expect(played()).toEqual([[], 0]);

		// With sound and vibration on. A timer that moves the run on is a step, never a boundary too.
		getSettingsStore().set('brewCueSound', true);
		getSettingsStore().set('brewCueHaptics', true);
		await tickAfter(26_000);
		expect(played()).toEqual([APPROACH, 1]);
		await tickAfter(4_000);
		expect(run.view?.current).toBe('s_wait0004');
		expect(played()).toEqual([STEP, 1]);
		expect(flash()).toEqual(['step', 'is-cue-step']);
		// The last step holds for a tap: a boundary, then nothing more until it.
		await tickAfter(31_000);
		expect(played()).toEqual([BOUNDARY, 1]);
		await tickAfter(5_000);
		expect(played()).toEqual([[], 0]);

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
		await drive(run.act(RunActionKind.Back));
		expect(played()).toEqual([STEP, 1]);
		flushSync();
		expect(frame).not.toBeNull();
		await advance(STEP_FLASH_MS);
		expect(frame).toBeNull();
		expect(flash()).toEqual([null]);
		raf.mockRestore();
		cancel.mockRestore();

		// The last step's Next completes it, and the next cup's arm is silent.
		await drive(run.act(RunActionKind.Next));
		expect(played()).toEqual([STEP, 1]);
		await drive(run.act(RunActionKind.Next));
		expect(run.view?.phase).toBe(RunPhase.Armed);
		expect(played()).toEqual([DONE, 1]);
		await tickAfter(1_000);
		expect(played()).toEqual([[], 0]);

		// A run ended early is silent.
		await drive(run.act(RunActionKind.Start));
		await drive(run.act(RunActionKind.Next));
		expect(played()).toEqual([STEP, 1]);
		await drive(run.act(RunActionKind.End));
		expect(run.view?.phase).toBe(RunPhase.Ended);
		await tickAfter(1_000);
		expect(played()).toEqual([[], 0]);

		// Leave one on its second step for the reload.
		await drive(run.arm(RECIPE.id));
		await drive(run.act(RunActionKind.Start));
		await drive(run.act(RunActionKind.Next));
		expect(played()).toEqual([STEP, 1]);
		await saved(app);
	} finally {
		for (const p of pages) void unmount(p);
		stop();
		app.dispose?.();
		await drive(app.recipeStopped);
	}

	// Reload: the run comes back on its second step, with no cue for it.
	vi.resetModules();
	(await import('#lib/wasm/de1_wasm.js')).initSync({ module: readFileSync(path.resolve('src/lib/wasm/de1_wasm_bg.wasm')) });
	(await import('#lib/history/store.svelte.js')).setHistoryStoreDefaultsForTest({
		locks: null,
		channel: null,
		visibility: false,
		estimate: async () => undefined,
		stage2: async () => ({ client: tab.client, details: memoryDetails(), storage: localStorage })
	});
	const settings = (await import('#lib/settings/index.js')).getSettingsStore();
	settings.set('brewCueSound', true);
	settings.set('brewCueHaptics', true);
	const next = await drive((await import('#lib/state/app.svelte.js')).createLocalRecipeApp(null));
	explicitTicks(next);
	const nextCore = (next as unknown as { core: CremaCore }).core;
	try {
		await advance(100);
		await drive(nextCore.onTick(performance.now()));
		expect(next.localRecipeView?.phase).toBe(RunPhase.Running);
		expect(next.localRecipeView?.current).toBe('s_wait0002');
		expect(next.stepCue).toBeNull();
		expect(played()).toEqual([[], 0]);
		// And it cues from there, with no page open to draw it.
		await advance(28_000);
		await drive(nextCore.onTick(performance.now()));
		expect(next.stepCue).toEqual({ kind: 'approach' });
		expect(vibrate).toHaveBeenCalledTimes(1);
	} finally {
		next.dispose();
		await drive(tab.client.stop());
		tab.close();
	}
});
