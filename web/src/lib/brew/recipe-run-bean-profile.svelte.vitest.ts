/**
 * "The bean's profile" on web (#1488): the shot arms with the active bag's
 * linked profile, else the step's fallback, else the one selected on Brew, and
 * its Start is taken. Its own file: the local recipe session is one per module
 * load.
 */
import { flushSync } from 'svelte';
import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { RunActionKind, RunPhase } from '#lib/core/crema-core.js';
import type { CoreOutput, CremaCore } from '#lib/core/index.js';
import { recipeJournal } from '#lib/history-db/recipe-capture.js';
import { Env, openTab } from '#lib/history-db/test-kit.js';
import { freshStorage } from '#lib/history/idb-test-kit.js';
import { freshFile, memoryDetails, memoryDisk } from '#lib/history-source/sqlite-kit.js';
import { getToasts } from '#lib/components/shared/toast.svelte.js';
import { drive, explicitTicks, journalFile } from '#lib/state/local-recipe-kit.js';
import { ghcInfoReply } from '#lib/testing/mmr-replies.js';

const { bootHistoryDb } = vi.hoisted(() => ({ bootHistoryDb: vi.fn() }));
vi.mock('#lib/history-db/start.js', async (importOriginal) => ({
	...(await importOriginal<typeof import('#lib/history-db/start.js')>()),
	bootHistoryDb,
	stagedBootActive: () => false
}));

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

const recipe = (id: string, fallbackId: string) => ({ v: 1, id, name: 'Example', createdAt: 1, updatedAt: 1, steps: [
	{ id: 's_setup001', kind: 'instruction', body: 'Prepare the cup' },
	{ id: 's_shot0001', kind: 'shot', profile: { type: 'beanProfile', fallbackId, fallbackName: 'Example' }, doseG: 18, yieldTarget: { mode: 'grams', value: 36 } }
] });
/** The shot alone: its Start is the machine's. */
const SHOT = { ...recipe('recipe:shot', 'profile:gone'), steps: recipe('', 'profile:gone').steps.slice(1) };
const DOCS = [recipe('recipe:kept', 'profile:fallback'), recipe('recipe:gone', 'profile:gone'), SHOT];

test("a shot on the bean's profile starts with a linked bean, an unlinked one and none", async () => {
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

	const profiles = (await import('#lib/profiles/index.js')).getProfileStore();
	const { blankProfile } = await import('#lib/profiles/model.js');
	await drive(profiles.ensureLoaded());
	for (const id of ['profile:bag', 'profile:fallback', 'profile:brew']) profiles.save({ ...blankProfile(), id, name: id, dose: 18, yieldOut: 36 });
	const beans = (await import('#lib/bean/index.js')).getBeanStore();
	const { blankBean } = await import('#lib/bean/model.js');
	beans.upsertBean({ ...blankBean('bean:linked'), name: 'Example linked', linkedProfileId: 'profile:bag' });
	beans.upsertBean({ ...blankBean('bean:plain'), name: 'Example plain' });
	const { getRecipeStore } = await import('./recipes.svelte');
	vi.spyOn(getRecipeStore(), 'docJson').mockImplementation((id) => {
		const doc = DOCS.find((d) => d.id === id);
		return doc ? JSON.stringify(doc) : null;
	});

	const { createBootedApp } = await import('#lib/state/app-boot.svelte.js');
	const apps = await import('#lib/state/app.svelte.js');
	const app = await drive(
		createBootedApp(null, { history: () => bootHistoryDb(), recipes: apps.createLocalRecipeApp, facade: apps.createCremaApp })
	);
	explicitTicks(app);
	const core = (app as unknown as { core: CremaCore }).core;
	const { RecipeRun } = await import('./recipe-run.svelte');
	const arm = vi.spyOn(app, 'armLocalRecipe');
	let run!: InstanceType<typeof RecipeRun>;
	const stop = $effect.root(() => {
		run = new RecipeRun({ app: () => app, scaleConnected: () => false });
	});
	try {
		await drive(core.onNotification('De1MmrRead', ghcInfoReply(0), performance.now()));
		await drive(core.onNotification('De1State', new Uint8Array([2, 0]), performance.now()));
		for (const [bean, id, want] of [
			['bean:linked', 'recipe:kept', 'profile:bag'],
			['bean:linked', 'recipe:gone', 'profile:bag'],
			['bean:plain', 'recipe:kept', 'profile:fallback'],
			['bean:plain', 'recipe:gone', 'profile:brew'],
			[null, 'recipe:kept', 'profile:fallback'],
			[null, 'recipe:gone', 'profile:brew']
		] as const) {
			const what = `${bean} ${id}`;
			beans.setActiveBean(bean);
			profiles.setActive('profile:brew');
			arm.mockClear();
			expect(await drive(run.arm(id)), what).toBe(true);
			const frozen = arm.mock.calls[0][3] as Record<string, { id: string }>;
			expect(frozen.s_shot0001?.id, what).toBe(want);
			await drive(run.act(RunActionKind.Start));
			await drive(run.act(RunActionKind.Next));
			expect(run.current?.id, what).toBe('s_shot0001');
			expect(await drive(run.startMachine()), what).toBe(true);
			await drive(run.act(RunActionKind.End));
			// The start is given up before the next cup.
			await vi.advanceTimersByTimeAsync(5_100);
			await drive(core.onTick(performance.now()));
			expect(run.phase, what).not.toBe(RunPhase.Running);
		}
		expect(app.localRecipeStopped).toBe(false);

		// Armed and not started, it follows a bag picked meanwhile: the card
		// names the profile Brew then has and the shot starts on.
		const { getBrewSelectionStore } = await import('./selection.svelte.js');
		beans.setActiveBean('bean:plain');
		profiles.setActive('profile:brew');
		getRecipeStore().putDoc(DOCS[1]);
		getBrewSelectionStore().pickRecipe('recipe:gone');
		flushSync();
		expect(run.ready('recipe:gone')?.steps[1].secondary).toBe('profile:brew');
		expect(await drive(run.arm('recipe:gone'))).toBe(true);
		const apply = (out: CoreOutput) => (app as unknown as { applyCoreOutput(o: CoreOutput): void }).applyCoreOutput(out);
		const named = () => run.view?.steps[1].secondary;
		await drive(core.onTick(performance.now()).then(apply));
		expect([named(), profiles.activeId]).toEqual(['profile:brew', 'profile:brew']);
		beans.setActiveBean('bean:linked');
		flushSync();
		await vi.advanceTimersByTimeAsync(100);
		await drive(core.onTick(performance.now()).then(apply));
		expect([named(), profiles.activeId]).toEqual(['profile:bag', 'profile:bag']);
		expect(run.ready('recipe:gone')?.steps[1].secondary).toBe('profile:bag');
		await drive(run.act(RunActionKind.Start));
		await drive(run.act(RunActionKind.Next));
		expect(await drive(run.startMachine())).toBe(true);
		expect(named()).toBe('profile:bag');
		await drive(run.act(RunActionKind.End));
		await vi.advanceTimersByTimeAsync(5_100);
		await drive(core.onTick(performance.now()));

		// No bag's, no fallback, none on Brew: it says so and Start is refused.
		beans.setActiveBean('bean:plain');
		profiles.setActive(null);
		flushSync();
		expect(run.ready('recipe:gone')?.steps[1].secondary).toBe('No profile');
		expect(await drive(run.arm('recipe:gone'))).toBe(true);
		await drive(run.act(RunActionKind.Start));
		await drive(run.act(RunActionKind.Next));
		expect(run.current?.id).toBe('s_shot0001');
		expect(await drive(run.startMachine())).toBe(false);
		await drive(run.act(RunActionKind.End));

		// Arm and Start in one tap: refused, it isn't one that was made.
		getRecipeStore().putDoc(SHOT as unknown as Parameters<ReturnType<typeof getRecipeStore>['putDoc']>[0]);
		getBrewSelectionStore().pickRecipe('recipe:shot');
		flushSync();
		expect(await drive(run.armAndStart('recipe:shot'))).toBe(false);
		expect(getToasts().at(-1)?.message).toBe('Pick a profile first: the shot needs one');

		// Armed on the bag's; edited, the shot has the new body.
		beans.setActiveBean('bean:linked');
		flushSync();
		expect(await drive(run.arm('recipe:shot'))).toBe(true);
		const uploaded = () => (app as unknown as { localRecipe: { core: { recipe_shot_preview_json(r: string): string } } }).localRecipe.core
			.recipe_shot_preview_json(JSON.stringify({ doc: SHOT, defaults: { doseG: 18, ratio: 2, brewTempC: 93, preinfusionS: 5 } }));
		const temp = () => JSON.parse(uploaded()).profile.segments[0].temp as number;
		await drive(core.onTick(performance.now()).then(apply));
		const bag = profiles.get('profile:bag')!;
		const before = temp();
		profiles.save({ ...bag, segments: bag.segments.map((x) => ({ ...x, temp: x.temp + 3 })) });
		flushSync();
		await vi.advanceTimersByTimeAsync(100);
		expect(temp()).toBe(before + 3);

		// A Start tapped while the pick still waits to reach the core runs the pick.
		beans.upsertBean({ ...blankBean('bean:other'), name: 'Example other', linkedProfileId: 'profile:fallback' });
		const pushed = vi.spyOn(core, 'setPickedRecipe').mockReturnValue(new Promise(() => {}));
		beans.setActiveBean('bean:other');
		flushSync();
		expect(pushed).toHaveBeenCalled();
		expect(run.view?.steps[0].secondary).toBe('profile:bag');
		expect(await drive(run.startMachine())).toBe(true);
		await drive(core.onTick(performance.now()).then(apply));
		expect(run.view?.steps[0].secondary).toBe('profile:fallback');
	} finally {
		stop();
		app.dispose?.();
	}
});
