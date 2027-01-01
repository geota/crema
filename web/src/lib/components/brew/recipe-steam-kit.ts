/**
 * Brew with a flat white picked, on the real core, a calibrated DE1 and a
 * scale: what the tests of a recipe's Steam step start from. Each in its own
 * file: the local recipe session is one per module load.
 */
import '#lib/testing/dom-stubs.js';
import { expect, vi, type Mock } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { finger } from '#lib/testing/pointers.js';
import WithAppContext from '#lib/testing/WithAppContext.svelte';
import BrewDashboard from './BrewDashboard.svelte';
import { CalibrationSource, type ConnectSweepSettings } from '#lib/core/crema-core.js';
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

export const JUG_G = 226;
export const FLAT_WHITE = { v: 1, id: 'recipe:flat', name: 'Example flat white', createdAt: 1, updatedAt: 1, steps: [
	{ id: 's_shot0001', kind: 'shot', profile: { type: 'profile', id: 'profile:example', name: 'Example' }, doseG: 18, yieldTarget: { mode: 'grams', value: 36 } },
	{ id: 's_steam001', kind: 'steam', milkG: 130, milk: 'oat' }
] };

export async function steamBrew(bootHistoryDb: Mock) {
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
		createBootedApp(null, { history: () => bootHistoryDb(), recipes: apps.createLocalRecipeApp, facade: apps.createCremaApp })
	);
	explicitTicks(app);
	const { core } = app as unknown as { core: CremaCore };
	const apply = (out: CoreOutput) => (app as unknown as { applyCoreOutput: (out: CoreOutput) => void }).applyCoreOutput(out);
	// A DE1 that takes each write, the idle-only ones while it is idle.
	const { de1 } = app as unknown as { de1: { writeCharacteristic: (t: string, d: Uint8Array, guard?: () => boolean) => Promise<boolean> } };
	vi.spyOn(de1, 'writeCharacteristic').mockImplementation(async (_target, _data, guard) => guard?.() ?? true);
	getRecipeStore().putDoc(FLAT_WHITE);
	getBrewSelectionStore().pickRecipe(FLAT_WHITE.id);
	const host = document.body.appendChild(document.createElement('div'));
	const show = () =>
		mount(WithAppContext, {
			target: host,
			props: { app, component: BrewDashboard, props: { get ui() { return app.state.current; } } }
		});
	let page = show();
	/** Brew again, as its layout is now. */
	const remount = () => {
		unmount(page);
		page = show();
		flushSync();
	};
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
		big();
		// A start that took another button's place takes a press after 1 s.
		await vi.advanceTimersByTimeAsync(1_000);
		finger().tap(big());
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
	/** The page is gone, its app with it. */
	const close = () => {
		unmount(page);
		host.remove();
		app.dispose?.();
	};
	return { app, core, apply, tab, beans, host, steam, settle, text, big, label, tap, machine, hold, remount, close };
}
