/**
 * The bean library is as free as at any other time while a recipe shot is
 * written, or can't be (X70, D), on the real core and store: a bag or grinder
 * picked, a bag saved, archived or deleted. history.db holds the weights, so
 * the shot writes nothing here.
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
import { PickTarget, RunActionKind } from '#lib/core/crema-core.js';
import type { CremaCore } from '#lib/core/index.js';
import type { StoredShot } from '#lib/history/model.js';
import type { RecipeCaptureCoordinator } from '#lib/history/recipe-capture.js';
import { recipeInbox, recipeJournal } from '#lib/history-db/recipe-capture.js';
import { Env, openTab } from '#lib/history-db/test-kit.js';
import { freshStorage } from '#lib/history/idb-test-kit.js';
import { getHistoryStore } from '#lib/history/store.svelte.js';
import { setBags } from '#lib/history/history-bags.js';
import { freshFile, memoryDetails, memoryDisk } from '#lib/history-source/sqlite-kit.js';
import { RECIPE_FIXTURE, SAMPLE, drive, explicitTicks, journalFile, saved } from '#lib/state/local-recipe-kit.js';
import { ghcInfoReply } from '#lib/testing/mmr-replies.js';
import { getProfileStore } from '#lib/profiles/index.js';
import { blankProfile } from '#lib/profiles/model.js';
import { getRecipeStore } from '#lib/brew/recipes.svelte.js';
import { RecipeRun } from '#lib/brew/recipe-run.svelte.js';
import { recipeBootPick } from '#lib/brew/recipe-picks.js';
import { activateBean, blankBean, getBeanStore } from '#lib/bean/index.js';
import { getToasts } from '#lib/components/shared/toast.svelte.js';
import { getSettingsStore } from '#lib/settings/index.js';
import type { OnceName } from '#lib/history-db/protocol.js';

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

test('the library changes as usual while a recipe shot is written, or can\'t be', async () => {
	journalFile();
	const disk = memoryDisk();
	const env = new Env({ engine: (ctx) => disk.engine(ctx), onKill: (ctx) => disk.kill(ctx), recipeJournal: () => recipeJournal.read(), recipeInbox: () => recipeInbox.entries() });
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
	const { core, localRecipe } = app as unknown as { core: CremaCore; localRecipe: RecipeCaptureCoordinator };
	getRecipeStore().putDoc(RECIPE_FIXTURE);
	const library = getBeanStore();

	const settle = (ms = 200) => drive(new Promise<void>((r) => setTimeout(r, ms)));
	const machine = async (state: number, sub: number) => {
		await drive(core.onNotification('De1State', new Uint8Array([state, sub]), performance.now()));
		await settle();
	};
	/** A shot from the bag `bean:shot`, ground at `grind`: 12 s, or an aborted 2 s. */
	const pull = async (grind: string, samples = 48) => {
		core.setShotSelections({ bean: { beanId: 'bean:shot', name: 'Shot bag' }, grinderId: grinder.id, grinderName: grinder.name, grind });
		await machine(4, 5);
		for (let i = 0; i < samples; i++) {
			await vi.advanceTimersByTimeAsync(250);
			await drive(core.onNotification('De1ShotSample', SAMPLE, performance.now()));
		}
		await machine(2, 0);
	};
	/** The recipe, up to its shot. */
	const start = async () => {
		let run!: RecipeRun;
		const stop = $effect.root(() => { run = new RecipeRun({ app: () => app, scaleConnected: () => false, recipeId: () => RECIPE_FIXTURE.id }); });
		try { expect(await drive(run.armAndStart(RECIPE_FIXTURE.id))).toBe(true); }
		finally { stop(); await settle(); }
		await drive(app.localRecipeHandAction({ runId: app.localRecipeView!.runId!, action: RunActionKind.Next, stepId: 's_setup001' }));
		await saved(app);
	};
	/** The disk is full, until the answer is called: a shot stays in memory. */
	const fillDisk = () => {
		const append = vi.spyOn(recipeInbox, 'append').mockRejectedValue(new Error('disk full'));
		return async () => {
			append.mockRestore();
			await settle(30_000);
			await saved(app);
		};
	};
	const shots = () => (getHistoryStore() as unknown as { shots: StoredShot[] }).shots;
	const stored = () => JSON.parse(localStorage.getItem('crema.beans.v1')!) as { beans: { id: string; name: string; remaining: number; archivedAt: number | null; grinds?: { grind: string }[] }[] };
	const add = (id: string, name: string) => library.upsertBean({ ...blankBean(id), name, bagSize: 200, remaining: 200 });
	const grinder = library.addGrinder('Example grinder')!;
	const other = library.addGrinder('Other grinder')!;
	const grindOf = (id: string) => library.getBean(id)?.grinds?.find((g) => g.grinderId === grinder.id)?.grind;

	/** Everything a person does to the library, each there at once. */
	const changeAll = (n: string) => {
		void activateBean(`bean:other-${n}`);
		expect(library.activeBeanId, 'the bag picked').toBe(`bean:other-${n}`);
		expect(recipeBootPick({ target: PickTarget.Grinder, id: other.id, origin: { kind: 'picker' } }, other.name, () => library.setActiveGrinder(other.id))).toBe(true);
		expect(library.activeGrinderId, 'the grinder picked').toBe(other.id);
		const bag = library.getBean('bean:shot')!;
		expect(library.saveEditedBean({ ...bag, name: `Renamed ${n}`, updatedAt: Date.now() }, false)).toBe(true);
		library.toggleArchived(`bean:other-${n}`);
		library.deleteBean(`bean:gone-${n}`);
		check(n);
	};
	const check = (n: string) => {
		const bag = (id: string) => stored().beans.find((b) => b.id === id);
		expect(bag('bean:shot')?.name).toBe(`Renamed ${n}`);
		expect(bag(`bean:other-${n}`)?.archivedAt).toBeTypeOf('number');
		expect(bag(`bean:gone-${n}`)).toBeUndefined();
	};

	try {
		app.state.patch({ de1State: 'ready' });
		await drive(core.onNotification('De1MmrRead', ghcInfoReply(0), performance.now()));
		await machine(2, 0);
		getSettingsStore().set('grindAutoSave', true);
		profiles.setActive('profile:example');
		add('bean:shot', 'Shot bag');
		for (const n of ['a', 'b']) {
			add(`bean:other-${n}`, `Other bag ${n}`);
			add(`bean:gone-${n}`, `Gone bag ${n}`);
		}
		await saved(app);

		// While it is written: the store hasn't answered yet.
		await start();
		let answer!: () => void;
		const asked = new Promise<void>((r) => { answer = r; });
		const once = tab.client.once.bind(tab.client);
		const stuck = vi.spyOn(tab.client, 'once').mockImplementation((async (name: OnceName, arg?: unknown) => {
			if (name === 'recipeEntryTake') await asked;
			return once(name, arg);
		}) as typeof tab.client.once);
		await pull('10');
		expect(localRecipe.waits).toBe(true);
		changeAll('a');
		answer();
		await saved(app);
		stuck.mockRestore();
		check('a');
		expect(shots()[0]).toMatchObject({ bean: { beanId: 'bean:shot' }, bagDebit: 18 });
		expect(library.getBean('bean:shot')?.remaining).toBe(182);
		expect(grindOf('bean:shot'), 'the shot\'s grind, saved to its bag').toBe('10');

		// While it can't be stored at all.
		const count = shots().length;
		await start();
		let room = fillDisk();
		await pull('11');
		expect(localRecipe.holdsChanges).toBe(true);
		changeAll('b');
		// A weight still waits for the shot, and is said not to be set.
		const save = vi.fn();
		expect(await drive(setBags(library, () => [], save, getHistoryStore()))).toBe('waiting');
		expect(save).not.toHaveBeenCalled();
		// A grind saved since is newer than the shot's.
		library.saveBagGrind('bean:shot', library.getGrinder(grinder.id), '14');
		await room();
		expect(shots()).toHaveLength(count + 1);
		expect(library.getBean('bean:shot')?.remaining).toBe(164);
		expect(grindOf('bean:shot'), 'the grind saved after the shot').toBe('14');
		check('b');

		// Two that wait, with nothing changed since: the later one's grind stands.
		await start();
		room = fillDisk();
		await pull('15');
		await pull('16');
		await room();
		expect(shots()).toHaveLength(count + 3);
		expect(grindOf('bean:shot')).toBe('16');

		// An aborted pull, a grind saved since, then its Undo: the shot is kept, and that grind.
		await pull('18', 8);
		library.saveBagGrind('bean:shot', library.getGrinder(grinder.id), '19');
		getToasts().find((t) => t.message.includes('Aborted shot discarded'))!.action!.run();
		await settle();
		await saved(app);
		expect(shots()).toHaveLength(count + 4);
		expect(grindOf('bean:shot')).toBe('19');

		// Its own bag deleted while it waits: the shot is saved, and takes from none.
		await start();
		room = fillDisk();
		await pull('17');
		library.deleteBean('bean:shot');
		await room();
		expect(shots()).toHaveLength(count + 5);
		expect(shots()[0].bean?.beanId).toBe('bean:shot');
		expect(shots()[0].bagDebit ?? 0).toBe(0);
		expect(library.getBean('bean:shot')).toBeNull();
		expect(stored().beans.some((b) => b.id === 'bean:shot')).toBe(false);
	} finally {
		app.dispose();
	}
});
