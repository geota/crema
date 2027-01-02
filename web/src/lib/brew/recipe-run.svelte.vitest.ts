/**
 * The recipe runner on the real local recipe app (R10): a built-in recipe is
 * armed through `RecipeRun`, in the unified shape the store hands the core,
 * and Start, Next, Back and End reach the core's run. The scale it reports is
 * the recipe's own (#877).
 */
import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { flushSync } from 'svelte';
import { ClockCounts, DeviceRole, PickTarget, RunActionKind, RunPhase, StepGroup, StepKindName, StepStatus, type RecipeRunView, type StepView } from '#lib/core/crema-core.js';
import { recipeJournal } from '#lib/history-db/recipe-capture.js';
import { Env, openTab } from '#lib/history-db/test-kit.js';
import { freshStorage } from '#lib/history/idb-test-kit.js';
import { freshFile, memoryDetails, memoryDisk } from '#lib/history-source/sqlite-kit.js';
import { drive, explicitTicks, journalFile } from '#lib/state/local-recipe-kit.js';
import { armScales, runWeighsOn } from './recipe-scale';
import { runArmedOrLive, runClockAt, runLive, stepClockAt } from './recipe-run.svelte';

const { bootHistoryDb } = vi.hoisted(() => ({ bootHistoryDb: vi.fn() }));
vi.mock('#lib/history-db/start.js', async (importOriginal) => ({
	...(await importOriginal<typeof import('#lib/history-db/start.js')>()),
	bootHistoryDb,
	stagedBootActive: () => false
}));

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

test("an arm reports the recipe's own scale, when it is connected (#877)", () => {
	expect(runWeighsOn(null)).toBe(DeviceRole.CupScale);
	for (const role of [DeviceRole.CupScale, DeviceRole.DoseScale]) {
		expect(armScales(role, () => true)).toEqual([role]);
		expect(armScales(role, (r) => r !== role)).toEqual([]);
	}
});

test('a built-in arms, starts, steps, goes back and ends on the real local recipe app', async () => {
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
		createBootedApp(null, { history: () => bootHistoryDb(), recipes: apps.createLocalRecipeApp, facade: apps.createCremaApp })
	);
	explicitTicks(app);
	expect(appBoot.kind).toBe('recipes');
	expect(app.localRecipesEnabled).toBe(true);

	const { RecipeRun } = await import('./recipe-run.svelte');
	const arm = vi.spyOn(app, 'armLocalRecipe');
	let run!: InstanceType<typeof RecipeRun>;
	const stop = $effect.root(() => {
		run = new RecipeRun({ app: () => app, scaleConnected: () => true });
	});
	try {
		expect(await drive(run.arm('builtin:kasuya-4-6', false))).toBe(true);
		flushSync();
		expect(arm.mock.calls[0][1]).toMatchObject({ cup: { scales: [DeviceRole.CupScale] }, startOnPour: false });
		expect(JSON.parse(arm.mock.calls[0][0])).toMatchObject({ v: 1, id: 'builtin:kasuya-4-6' });
		expect(run.phase).toBe(RunPhase.Armed);
		expect(runArmedOrLive(run.view)).toBe(true);
		expect(runLive(bootedRecipeView())).toBe(false); // armed doesn't lock the picker (§3.4)
		const { currentPickLockInput } = await import('./load-verdict');
		expect(currentPickLockInput().guidedBrewRunning).toBe(false);
		// The core's gate (§3.4): armed locks nothing, and a library load would end the run.
		const { recipeBootGate, recipeBootPickLock } = await import('./pick-gate');
		expect(recipeBootPickLock()).toBeNull();
		expect(recipeBootGate({ target: PickTarget.LibraryLoad, id: 'p', origin: { kind: 'profilesLoad' } })).toMatchObject({ allowed: true, endsRun: true });

		await drive(run.act(RunActionKind.Start));
		expect(run.phase).toBe(RunPhase.Running);
		expect(run.live).toBe(true);
		expect(runLive(bootedRecipeView())).toBe(true);
		expect(run.view?.holds.reloadWaits).toBe(true);
		expect(currentPickLockInput().guidedBrewRunning, 'a running recipe locks the picker').toBe(true);
		expect(recipeBootPickLock()).toMatchObject({ recipesLocked: true, note: 'Finish the current brew first' });
		const first = run.current!;
		expect(first.group).toBe(StepGroup.Hand);

		await drive(run.act(RunActionKind.Next));
		const second = run.current!;
		expect(second.id).not.toBe(first.id);
		await drive(run.act(RunActionKind.Back));
		expect(run.current?.id).toBe(first.id);

		// A skipped step says so on the Done card, never a time. (Skipping the
		// first step now would keep its held result: Back reopened a done step.)
		await drive(run.act(RunActionKind.Next));
		expect(run.current?.id).toBe(second.id);
		await drive(run.act(RunActionKind.Skip));
		for (let i = 0; i < 20 && run.live; i++) await drive(run.act(RunActionKind.Next));
		// Done re-arms the next cup; the last cup's card shows on it.
		expect(run.phase).toBe(RunPhase.Armed);
		flushSync();
		expect(run.finished?.card.lines[1]).toBe(`${second.label} skipped`);
		expect(run.live).toBe(false);
		expect(currentPickLockInput().guidedBrewRunning).toBe(false);
		expect(app.localRecipeStopped).toBe(false);
	} finally {
		stop();
		app.dispose?.();
	}
});

test('the run clock and the step clock move together, even on a view newer than the ticker', () => {
	const run = { elapsedMs: 1_600, atMs: 10_000, running: true };
	const step = { remainingMs: 38_400, atMs: 10_000, running: true, counts: ClockCounts.Down };
	// A stale now (before the anchor) holds both at the view's values.
	expect(runClockAt(run, 8_000)).toBe(1_600);
	expect(stepClockAt(step, 8_000)).toBe(38_400);
	expect(runClockAt(run, 11_000) - 1_600).toBe(38_400 - stepClockAt(step, 11_000));
	expect(stepClockAt({ ...step, counts: ClockCounts.Up, remainingMs: 2_000 }, 11_000)).toBe(3_000);
	expect(stepClockAt(step, 60_000)).toBe(0);
	expect(runClockAt({ ...run, running: false }, 60_000)).toBe(1_600);
});

test('the main button follows Android: a machine step\'s Start, and who may take it (§3.7)', async () => {
	const { runFoot, machineStartRefusal } = await import('./recipe-run.svelte');
	const step = (id: string, group: StepGroup, status: StepStatus) => ({ id, group, status }) as unknown as StepView;
	const shot = step('s_shot', StepGroup.Machine, StepStatus.Current);
	const does = (actions: Partial<StepView['actions']>, of: StepView) => ({ ...of, actions }) as StepView;
	const pour = does({ next: true }, step('s_pour', StepGroup.Hand, StepStatus.Current));
	const view = (phase: RunPhase, steps: StepView[], current?: string) =>
		({ runId: 'run:1', phase, steps, current, clock: { elapsedMs: 0, atMs: 0, running: false }, holds: {} }) as unknown as RecipeRunView;
	expect(runFoot(null)).toBe('arm');
	expect(runFoot(view(RunPhase.Armed, [shot]))).toBe('startMachine');
	expect(runFoot(view(RunPhase.Armed, [pour, shot]))).toBe('start');
	expect(runFoot(view(RunPhase.Running, [pour, shot], 's_shot'))).toBe('startMachine');
	expect(runFoot(view(RunPhase.Running, [pour, shot], 's_pour'))).toBe('next');
	expect(runFoot(view(RunPhase.Paused, [pour, shot], 's_pour'))).toBe('resume');
	expect(runFoot(view(RunPhase.Paused, [pour, shot], 's_shot'))).toBe('resume');

	// Between the shot and its water (#864) the button is Stop, and only then.
	const water = (kind: string, phase = RunPhase.Running) => ({ ...view(phase, [shot, pour], 's_shot'), waterFollow: { kind, stepId: 's_water' } }) as RecipeRunView;
	expect(runFoot(water('countdown'))).toBe('stop');
	expect(runFoot(water('waiting'))).toBe('startMachine');
	expect(runFoot(water('follows'))).toBe('startMachine');
	expect(runFoot(water('countdown', RunPhase.Armed))).toBe('startMachine');

	expect(machineStartRefusal(view(RunPhase.Running, [pour, shot], 's_shot'), 's_shot', true)).toBeNull();
	expect(machineStartRefusal(view(RunPhase.Armed, [shot]), undefined, true)).toBeNull();
	// Steam (#856): its own Start while it is current, and never by the recipe's Start.
	const steam = { ...shot, id: 's_steam', kind: StepKindName.Steam } as StepView;
	const onSteam = view(RunPhase.Running, [pour, steam], 's_steam');
	expect(runFoot(onSteam)).toBe('startSteam');
	expect(runFoot(view(RunPhase.Armed, [steam, pour]))).toBe('start');
	// A machine step whose flow was lost: what the core lets settle it, never End.
	const lost = (actions: Partial<StepView['actions']>) => runFoot(view(RunPhase.Running, [does(actions, { ...steam, status: StepStatus.Unconfirmed })], 's_steam'));
	expect([lost({ markDone: true, redo: true, skip: true }), lost({ redo: true, skip: true }), lost({ skip: true }), lost({})]).toEqual(['markDone', 'redo', 'skip', 'none']);
	// Steaming: Stop, or no button where only the group head stops it.
	expect(runFoot(onSteam, null, 'stop')).toBe('stop');
	expect(runFoot(onSteam, null, 'none')).toBe('none');
	expect(machineStartRefusal(onSteam, 's_steam', true)).toBeNull();
	expect(machineStartRefusal(onSteam, 's_steam', false)).toBe('Start it on the device running the recipe');
	expect(machineStartRefusal(view(RunPhase.Running, [pour, shot], 's_shot'), 's_shot', false)).toBe('Start it on the device running the recipe');
	expect(machineStartRefusal(view(RunPhase.Running, [pour, shot], 's_shot'), 's_pour', true)).toBe('Not on this step');
	expect(machineStartRefusal(view(RunPhase.Running, [pour, shot], 's_pour'), undefined, true)).toBe('Not on this step');
	for (const phase of [RunPhase.Paused, RunPhase.Parked]) {
		expect(machineStartRefusal(view(phase, [pour, shot], 's_shot'), 's_shot', true)).toBe('Not on this step');
	}
});

test('a flow makes the main button its Stop or Purge, another button than Start or Next', async () => {
	const { footPress, runFoot, samePress } = await import('./recipe-run.svelte');
	const step = (id: string, group: StepGroup, status = StepStatus.Current) => ({ id, group, status }) as unknown as StepView;
	const view = (phase: RunPhase, steps: StepView[], current?: string) =>
		({ runId: 'run:1', recipeId: 'recipe:a', phase, steps, current, clock: { elapsedMs: 0, atMs: 0, running: false }, holds: {} }) as unknown as RecipeRunView;
	const shot = step('s_shot', StepGroup.Machine);
	const onShot = view(RunPhase.Running, [shot], 's_shot');
	// Its first step starting, the run paused, a second flow on a step that waits for
	// the person's word, a hand step, an armed run of another recipe, and no run.
	for (const v of [onShot, view(RunPhase.Armed, [shot]), view(RunPhase.Paused, [shot], 's_shot'), view(RunPhase.Running, [step('s_shot', StepGroup.Machine, StepStatus.Unconfirmed)], 's_shot'), view(RunPhase.Running, [step('s_pour', StepGroup.Hand)], 's_pour'), { ...view(RunPhase.Armed, [shot]), recipeId: 'recipe:b' }, null]) {
		expect(runFoot(v, 'recipe:a', 'stop')).toBe('stop');
		expect(runFoot(v, 'recipe:a', 'purge')).toBe('purge');
		expect(samePress(footPress(v, 'recipe:a', 'stop'), footPress(v, 'recipe:a'))).toBe(false);
		expect(samePress(footPress(v, 'recipe:a', 'stop'), footPress(v, 'recipe:a', 'purge'))).toBe(false);
	}
});

test('while the DE1 sleeps every start of a recipe that needs it is Wake, and Stop and Next stay', async () => {
	const { footPress, runFoot, samePress } = await import('./recipe-run.svelte');
	const step = (id: string, group: StepGroup) => ({ id, group, status: StepStatus.Current }) as unknown as StepView;
	const steps = [{ ...step('s_pour', StepGroup.Hand), actions: { next: true } } as StepView, step('s_shot', StepGroup.Machine)];
	const view = (phase: RunPhase, current: string) =>
		({ runId: 'run:1', recipeId: 'recipe:a', phase, steps, current, clock: { elapsedMs: 0, atMs: 0, running: false }, holds: {} }) as unknown as RecipeRunView;
	const onShot = view(RunPhase.Running, 's_shot');
	for (const v of [null, view(RunPhase.Armed, 's_pour'), view(RunPhase.Armed, 's_shot'), view(RunPhase.Parked, 's_pour'), onShot]) {
		expect(runFoot(v, 'recipe:a', null, true)).toBe('wake');
		expect(runFoot(v, 'recipe:a', 'stop', true)).toBe('stop');
		expect(samePress(footPress(v, 'recipe:a', null, true), footPress(v, 'recipe:a'))).toBe(false);
	}
	expect(runFoot(view(RunPhase.Running, 's_pour'), 'recipe:a', null, true)).toBe('next');
});

test('armed, the main button follows the step the core points at, not steps[0] (#1057)', async () => {
	const { runFoot } = await import('./recipe-run.svelte');
	const step = (id: string, group: StepGroup) => ({ id, group, status: StepStatus.Pending }) as unknown as StepView;
	// A machine step that can't run here, then a hand step: the core points at the hand step.
	const view = { runId: 'run:1', phase: RunPhase.Armed, steps: [step('s_steam', StepGroup.Machine), step('s_pour', StepGroup.Hand)], current: 's_pour', clock: { elapsedMs: 0, atMs: 0, running: false }, holds: {} } as unknown as RecipeRunView;
	expect(runFoot(view)).toBe('start');
});

test('the main button acts on what it showed: a press begun on Next never starts the next Shot (#1057)', async () => {
	const { RecipeRun, footPress, samePress } = await import('./recipe-run.svelte');
	const step = (id: string, group: StepGroup) => ({ id, group, status: StepStatus.Current }) as unknown as StepView;
	const onHand = { runId: 'run:1', phase: RunPhase.Running, steps: [{ ...step('s_pour', StepGroup.Hand), actions: { next: true } }, step('s_shot', StepGroup.Machine)], current: 's_pour', clock: { elapsedMs: 0, atMs: 0, running: true }, holds: {} } as unknown as RecipeRunView;
	const onShot = { ...onHand, current: 's_shot' } as RecipeRunView;
	const app = {
		localRecipeView: onHand,
		localRecipesEnabled: true,
		localRecipeStopped: false,
		localRecipeHandAction: vi.fn(async () => null),
		localRecipeMachineStepAction: vi.fn(async () => null),
		localRecipeStartMachine: vi.fn(async () => null),
		localRecipeRunnerAction: vi.fn(async () => null)
	};
	let run!: InstanceType<typeof RecipeRun>;
	const stop = $effect.root(() => {
		run = new RecipeRun({ app: () => app as never, scaleConnected: () => false });
	});
	try {
		const pressed = run.press;
		expect(pressed).toEqual({ foot: 'next', recipeId: null, runId: 'run:1', stepId: 's_pour', flow: null });
		// The timed hand step advances to the Shot before the release.
		app.localRecipeView = onShot;
		expect(run.press.foot).toBe('startMachine');
		expect(samePress(pressed, footPress(onShot))).toBe(false);
		await run.actFoot(pressed);
		expect(app.localRecipeStartMachine).not.toHaveBeenCalled();
		expect(app.localRecipeHandAction).not.toHaveBeenCalled();
		expect(app.localRecipeMachineStepAction).not.toHaveBeenCalled();
		// A press on the Start it showed is taken, on its own step.
		await run.actFoot(run.press);
		expect(app.localRecipeStartMachine).toHaveBeenCalledWith({ runId: 'run:1', stepId: 's_shot', action: RunActionKind.StartMachine });
		// A step button's the same: a press on the step left does nothing.
		await run.act(RunActionKind.Skip, undefined, pressed);
		expect(app.localRecipeMachineStepAction).not.toHaveBeenCalled();
		// One on this step names it, End and Pause too: the core refuses them
		// if the run leaves it while they wait their turn.
		for (const action of [RunActionKind.Skip, RunActionKind.Pause, RunActionKind.End]) {
			await run.act(action, undefined, run.press);
			expect(app.localRecipeMachineStepAction).toHaveBeenLastCalledWith({ runId: 'run:1', stepId: 's_shot', action });
		}
	} finally {
		stop();
	}
});

test('Stop is the flow’s: the same button while the recipe’s step changes under it', async () => {
	const { footPress, pressId, samePress } = await import('./recipe-run.svelte');
	const step = (id: string) => ({ id, group: StepGroup.Hand, status: StepStatus.Current, actions: { next: true } }) as unknown as StepView;
	const on = (id: string, extra = {}) => ({ runId: 'run:1', recipeId: 'recipe:a', phase: RunPhase.Running, steps: [step('a'), step('b')], current: id, ...extra }) as unknown as RecipeRunView;
	const press = (v: RecipeRunView, flow: 'stop' | null, id: string | null = null) => footPress(v, 'recipe:a', flow, false, id);
	expect(samePress(press(on('a'), 'stop', 'water'), press(on('b'), 'stop', 'water'))).toBe(true);
	expect(samePress(press(on('a'), 'stop', 'water'), press(on('a'), 'stop', 'steam'))).toBe(false);
	// The water that counts down is the water that then runs.
	const counting = on('b', { waterFollow: { kind: 'countdown', stepId: 'b' } });
	expect(samePress(press(counting, null), press(on('b'), 'stop', 'water'))).toBe(true);
	// A Stop pressed as the shot ends, let go in the countdown, still stops.
	const leading = on('a', { waterFollow: { kind: 'follows', stepId: 'b' } });
	expect(samePress(press(leading, 'stop', 'shot'), press(counting, null))).toBe(true);
	expect(samePress(press(on('a'), 'stop', 'shot'), press(counting, null))).toBe(false);
	// Next on one step, on another, or in another run: three buttons.
	expect(new Set([on('a'), on('b'), on('a', { runId: 'run:2' })].map((v) => pressId(press(v, null)))).size).toBe(3);
});

test('the shot just done can be taken out while the core offers it, named by its History row', async () => {
	vi.useFakeTimers({ now: 50_000 });
	const { RecipeRun } = await import('./recipe-run.svelte');
	const s = (id: string, kind: StepKindName) => ({ id, kind, group: StepGroup.Machine, status: StepStatus.Done }) as unknown as StepView;
	const view = (stepId: string) => ({ runId: 'run:1', phase: RunPhase.Running, steps: [s('s_shot', StepKindName.Shot), s('s_water', StepKindName.Water)], current: 's_water', detachOffer: { runId: 'run:1', stepId, untilMs: 60_000 }, clock: { elapsedMs: 0, atMs: 0, running: true }, holds: {} }) as unknown as RecipeRunView;
	const app = { localRecipeView: view('s_shot'), localRecipesEnabled: true, localRecipeStopped: false, detachLocalRecipeShot: vi.fn(async () => null) };
	let shotId: string | null = null;
	let run!: InstanceType<typeof RecipeRun>;
	const stop = $effect.root(() => {
		run = new RecipeRun({ app: () => app as never, scaleConnected: () => false, shotOf: () => shotId });
	});
	try {
		expect(run.detachable).toBe(true);
		await run.detach();
		expect(app.detachLocalRecipeShot, 'its row isn’t read yet').not.toHaveBeenCalled();
		shotId = 'shot:9';
		await run.detach();
		expect(app.detachLocalRecipeShot).toHaveBeenCalledWith({ runId: 'run:1', stepId: 's_shot', action: RunActionKind.Detach }, 'shot:9');
		vi.setSystemTime(60_000);
		await run.detach();
		expect(app.detachLocalRecipeShot).toHaveBeenCalledOnce();
		app.localRecipeView = view('s_water');
		expect(run.detachable, 'never water').toBe(false);
	} finally {
		stop();
		vi.useRealTimers();
	}
});
