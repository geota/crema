/**
 * A recipe's Steam step on Brew (#856), on the real core: the milk poured
 * after the shot sets its time, the foot's Start steam starts it, the steam
 * ticks it off, and Top up stays with the cup.
 * Its own file: the local recipe session is one per module load.
 */
import { vi } from 'vitest';
vi.hoisted(() => vi.stubEnv('VITE_RECIPE_BOOT', '1'));
vi.mock('#lib/shell/phone.svelte.js', () => ({ phoneLayout: { current: false } }));
const { bootHistoryDb } = vi.hoisted(() => ({ bootHistoryDb: vi.fn() }));
vi.mock('#lib/history-db/start.js', async (importOriginal) => ({
	...(await importOriginal<typeof import('#lib/history-db/start.js')>()),
	bootHistoryDb,
	stagedBootActive: () => false
}));

import '#lib/testing/dom-stubs.js';
import { afterEach, beforeEach, expect, test } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import WithAppContext from '#lib/testing/WithAppContext.svelte';
import BrewDashboard from './BrewDashboard.svelte';
import { NO_DOSE_SCALE, NO_VESSEL } from '#lib/state/ui-state.svelte.js';
import { CalibrationSource, RunPhase, ScaleRole, VesselSource, type ConnectSweepSettings } from '#lib/core/crema-core.js';
import type { CoreOutput, CremaCore } from '#lib/core/index.js';
import { recipeJournal } from '#lib/history-db/recipe-capture.js';
import { Env, openTab } from '#lib/history-db/test-kit.js';
import { freshStorage } from '#lib/history/idb-test-kit.js';
import { freshFile, memoryDetails, memoryDisk } from '#lib/history-source/sqlite-kit.js';
import { SAMPLE, bookoo, drive, explicitTicks, journalFile } from '#lib/state/local-recipe-kit.js';
import { ghcInfoReply, mmrReply } from '#lib/testing/mmr-replies.js';
import { getBeanStore } from '#lib/bean/index.js';
import { ContainerShape, UsualScale } from '#lib/bean/container.js';
import { getProfileStore } from '#lib/profiles/index.js';
import { blankProfile } from '#lib/profiles/model.js';
import { getRecipeStore } from '#lib/brew/recipes.svelte.js';
import { getBrewSelectionStore } from '#lib/brew/selection.svelte.js';
import { getSteamMilkStore } from '#lib/steam/store.svelte.js';

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

const JUG_G = 226;
const RECIPE = { v: 1, id: 'recipe:flat', name: 'Example flat white', createdAt: 1, updatedAt: 1, steps: [
	{ id: 's_shot0001', kind: 'shot', profile: { type: 'profile', id: 'profile:example', name: 'Example' }, doseG: 18, yieldTarget: { mode: 'grams', value: 36 } },
	{ id: 's_steam001', kind: 'steam', milkG: 130, milk: 'oat' }
] };

test('a flat white: the milk sets the steam time, Start steam starts it, Top up follows', async () => {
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

	const beans = getBeanStore();
	beans.clearAll();
	beans.addContainer({ name: 'Small jug', emptyG: JUG_G, capacityG: 350, shape: ContainerShape.Jug, usualScale: UsualScale.Any, usualContents: 'milk' });
	const profiles = getProfileStore();
	await drive(profiles.ensureLoaded());
	profiles.save({ ...blankProfile(), id: 'profile:example', name: 'Example', dose: 18, yieldOut: 36 });
	const { createBootedApp } = await import('#lib/state/app-boot.svelte.js');
	const apps = await import('#lib/state/app.svelte.js');
	const app = await drive(
		createBootedApp(null, { enabled: true, history: () => bootHistoryDb(), recipes: apps.createLocalRecipeApp, facade: apps.createCremaApp })
	);
	explicitTicks(app);
	const { core } = app as unknown as { core: CremaCore };
	const apply = (out: CoreOutput) => (app as unknown as { applyCoreOutput: (out: CoreOutput) => void }).applyCoreOutput(out);
	// A DE1 that takes each write, the idle-only ones while it is idle.
	const { de1 } = app as unknown as { de1: { writeCharacteristic: (t: string, d: Uint8Array, guard?: () => boolean) => Promise<boolean> } };
	vi.spyOn(de1, 'writeCharacteristic').mockImplementation(async (_target, _data, guard) => guard?.() ?? true);
	getRecipeStore().putDoc(RECIPE);
	getBrewSelectionStore().pickRecipe(RECIPE.id);
	const host = document.body.appendChild(document.createElement('div'));
	const page = mount(WithAppContext, {
		target: host,
		props: { app, component: BrewDashboard, props: { get ui() { return app.state.current; } } }
	});
	const settle = () => vi.advanceTimersByTimeAsync(200);
	const text = () => {
		flushSync();
		return host.textContent?.replace(/\s+/g, ' ') ?? '';
	};
	const big = () => {
		flushSync();
		return host.querySelector<HTMLButtonElement>('.crema-bigbtn')!;
	};
	const label = () => big().textContent?.trim();
	const tap = async () => {
		const b = big();
		b.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }));
		b.dispatchEvent(new MouseEvent('click', { bubbles: true, detail: 1 }));
		await settle();
	};
	const feed = async (source: Parameters<CremaCore['onNotification']>[0], data: Uint8Array) =>
		apply(await drive(core.onNotification(source, data, performance.now())));
	const machine = async (state: number, sub: number, ms = 0) => {
		await feed('De1State', new Uint8Array([state, sub]));
		for (let t = 0; t < ms; t += 500) {
			await feed('De1ShotSample', SAMPLE);
			await vi.advanceTimersByTimeAsync(500);
		}
		await settle();
	};
	const hold = async (g: number, ms: number) => {
		for (let t = 0; t < ms; t += 100) {
			await feed('ScaleWeight', bookoo(g));
			await vi.advanceTimersByTimeAsync(100);
		}
		await settle();
	};
	/** The recipe's Start of a machine step, and Top up's own start. */
	const started = vi.spyOn(app, 'localRecipeStartMachine');
	const view = () => app.localRecipeView!;
	try {
		app.state.patch({ de1State: 'ready', scaleState: 'ready' });
		await feed('De1ShotSettings', new Uint8Array([0, 148, 12, 80, 108, 60, 36, 93, 0]));
		await feed('De1MmrRead', ghcInfoReply(0));
		await feed('De1MmrRead', mmrReply(0x803830, 4242));
		apply(await drive(core.connectSweep({} as ConnectSweepSettings, performance.now())));
		await drive(app.setSteamFlow(1.2));
		await drive(core.connectScale('BOOKOO_SC', []));
		apply(await drive(core.setContainers(beans.containers)));
		const steam = getSteamMilkStore();
		expect(await drive(steam.addPoint({ flowMlS: 1.2, milkG: 142, seconds: 34, finishC: 60, atMs: Date.now(), source: CalibrationSource.Guided }))).toBeNull();
		await machine(2, 0);

		await tap();
		await machine(4, 5, 12_000);
		expect(label()).toBe('Stop');
		await machine(2, 0);
		expect(view().current).toBe('s_steam001');
		// Never chained: the steam waits for its own press.
		expect(started).toHaveBeenCalledOnce();
		expect(label()).toBe('Start steam');
		expect(big().classList.contains('running')).toBe(false);

		// The jug on the dose scale: the tile is that scale's, till it's moved over.
		const { vessels, doseScale } = app.state.current;
		const jug = { ...NO_VESSEL, containerId: beans.containers[0].id, source: VesselSource.Recognised };
		app.state.patch({ doseScale: { ...NO_DOSE_SCALE, state: 'ready', weight: 322, net: 96 }, vessels: { ...vessels, [ScaleRole.Dose]: jug } });
		expect(text()).toContain('DOSE SCALE');
		app.state.patch({ doseScale, vessels });
		expect(text()).not.toContain('DOSE SCALE');

		await hold(0, 1_500);
		await hold(JUG_G, 1_500);
		expect(text()).toContain('Add 130 g milk');
		await hold(JUG_G + 128, 3_000);
		expect(text()).toContain('128 g milk in Small jug');
		const seconds = steam.view?.step?.time.seconds;
		expect(seconds).toBe(28);

		await vi.advanceTimersByTimeAsync(1_000);
		await tap();
		expect(started).toHaveBeenCalledTimes(2);
		expect(started.mock.lastCall?.[0]).toMatchObject({ stepId: 's_steam001' });
		expect(await drive(started.mock.results[1].value)).toBeNull();
		await machine(5, 7, 28_000);
		expect(label()).toBe('Stop');
		expect(text()).toContain('128 g milk · stops at');
		await machine(2, 0);
		// The last step: the run is done, its card says what was steamed.
		expect(view().phase).not.toBe(RunPhase.Running);
		expect(text()).toMatch(/Steam · 128 g · 0:2[89]/);
		// Hot water, then a shot, begun meanwhile: Start steam would end them.
		const offered = () => (flushSync(), [...host.querySelectorAll('button')].some((b) => b.textContent?.trim() === 'Top up 5 s'));
		expect(offered()).toBe(true);
		await machine(6, 5);
		expect(offered()).toBe(false);
		await machine(2, 0);
		expect(offered()).toBe(true);
		app.state.patch({ shotInProgress: true });
		expect(offered()).toBe(false);
		app.state.patch({ shotInProgress: false });
		expect(offered()).toBe(true);
		const topUp = [...host.querySelectorAll('button')].find((b) => b.textContent?.trim() === 'Top up 5 s')!;
		const toppedUp = vi.spyOn(core, 'steamTopUp');
		topUp.click();
		await settle();
		expect(toppedUp).toHaveBeenCalledOnce();
		expect(started).toHaveBeenCalledTimes(2);
	} finally {
		unmount(page);
		host.remove();
		app.dispose?.();
	}
}, 20_000);
