import { afterEach, beforeEach, expect, test, vi, type MockInstance } from 'vitest';
import type { OnceName } from '#lib/history-db/protocol.js';
import { CremaBridge, recipeStillSaving } from '#lib/wasm/de1_wasm.js';
import { getBeanStore } from '#lib/bean/index.js';
import { blankBean } from '#lib/bean/model.js';
import type { CremaCore } from '#lib/core/index.js';
import type { CaptureAuthority, CaptureCheckpoint, CaptureCommit } from '#lib/history-db/recipe-capture.js';
import { RECIPE_CAPTURE_LOCK, recipeInbox, recipeJournal } from '#lib/history-db/recipe-capture.js';
import { Env, openTab } from '#lib/history-db/test-kit.js';
import { freshStorage } from '#lib/history/idb-test-kit.js';
import { freshFile, memoryDetails, memoryDisk } from '#lib/history-source/sqlite-kit.js';
import { getHistoryStore } from '#lib/history/store.svelte.js';
import { dismissToast, getToasts } from '#lib/components/shared/toast.svelte.js';
import { RunActionKind, RunPhase } from '#lib/core/crema-core.js';
import { RECIPE_FIXTURE as recipe, SAMPLE, advance, bookoo, drive, explicitTicks, journalFile, plantJournal, saved } from './local-recipe-kit.js';

const { bootHistoryDb } = vi.hoisted(() => ({ bootHistoryDb: vi.fn() }));
vi.mock('#lib/history-db/start.js', async (importOriginal) => ({
	...(await importOriginal<typeof import('#lib/history-db/start.js')>()),
	bootHistoryDb,
	stagedBootActive: () => false
}));

// One controlled clock for the core, the page and the fake history owner.
beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

/** The commits an inbox spy saw recorded, in order. */
const commits = (spy: MockInstance<typeof recipeInbox.update>): (CaptureCommit & { aborted_ground?: unknown })[] =>
	spy.mock.calls.flatMap(([, progress]) => ('commit' in progress ? [progress.commit] : []));

test('actual dormant app boot recovers the prior journal, orders live core input and never legacy-records an attributed abort', async () => {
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
	const library = getBeanStore();
	library.upsertBean({ ...blankBean('bean:example'), name: 'Example bag', bagSize: 40, remaining: 40 });
	library.setActiveBean('bean:example');
	const seed = new CremaBridge();
	try {
		await drive(navigator.locks.request(RECIPE_CAPTURE_LOCK, { mode: 'exclusive' }, async () => {
			const authority = await tab.client.once<CaptureAuthority>('recipeCaptureAuthority');
			const at = { monoMs: 0, wallMs: Date.now() - 1000 };
			const capture = JSON.parse(seed.recipe_arm_local_json(JSON.stringify({ facts: { authority, expected: null, ...library.recipeCaptureFacts(), fallbackDoseG: null }, at, recipe, arm: {}, validation: {} }))) as CaptureCommit;
			await plantJournal({ tab: 'recipe:prepared', seq: 1, atMs: at.wallMs, capture });
		}));
	} finally { seed.free(); }
	const { getProfileStore } = await import('#lib/profiles/index.js');
	const { blankProfile } = await import('#lib/profiles/model.js');
	const profiles = getProfileStore();
	await drive(profiles.ensureLoaded());
	profiles.save({ ...blankProfile(), id: 'profile:example', name: 'Example', dose: 18, yieldOut: 36 });
	profiles.setActive('profile:example');
	const { createLocalRecipeApp } = await import('./app.svelte.js');
	const { loadCore } = await import('#lib/core/index.js');
	const history = getHistoryStore();
	const ordinary = vi.spyOn(history, 'recordCaptured');
	const app = await drive(createLocalRecipeApp(null));
	explicitTicks(app);
	try {
		expect(bootHistoryDb).toHaveBeenCalledWith({ existingAuthorityOnly: true });
		expect(app.localRecipeView?.phase).toBe(RunPhase.Armed);
		expect(await drive(recipeJournal.read())).toBeNull();
		const core = (app as unknown as { core: CremaCore }).core;
		const raw = await drive(loadCore());
		core.setShotSelections({ bean: { beanId: 'bean:example', name: 'Example bag' } });
		await drive(core.onNotification('De1State', new Uint8Array([2, 0]), performance.now()));
		const runId = app.localRecipeView!.runId!;
		await drive(app.localRecipeHandAction({ runId, action: RunActionKind.Start }));
		expect(app.localRecipeView?.current).toBe('s_setup001');
		await drive(core.onTick(await advance(100)));

		// Scale lifecycle shares the weight notifications' FIFO. A reading held
		// inside the lane runs before a later disconnect, against the scale it
		// arrived from. This is only the in-process decoder.
		expect(await drive(core.connectScale('BOOKOO_SC', []))).toBeTruthy();
		const order: string[] = [];
		let open!: () => void;
		const gate = new Promise<void>((resolve) => { open = resolve; });
		const notify = raw.onNotification.bind(raw);
		const disconnect = raw.disconnectScale.bind(raw);
		const linkLost = raw.scaleLinkLost.bind(raw);
		const linkReady = raw.scaleLinkReady.bind(raw);
		const spies = [
			vi.spyOn(raw, 'onNotification').mockImplementationOnce(async (...args) => { order.push('reading'); await gate; return notify(...args); }),
			vi.spyOn(raw, 'scaleLinkLost').mockImplementation(() => { order.push('lost'); return linkLost(); }),
			vi.spyOn(raw, 'scaleLinkReady').mockImplementation(() => { order.push('ready'); return linkReady(); }),
			vi.spyOn(raw, 'disconnectScale').mockImplementation(() => { order.push('disconnect'); return disconnect(); })
		];
		try {
			const reading = core.onNotification('ScaleWeight', bookoo(1), await advance(100));
			void core.scaleLinkLost();
			void core.scaleLinkReady();
			const dropped = core.disconnectScale();
			// Until the reading is inside the lane, then well past it: the
			// disconnect does not reach the core while the reading holds it.
			for (let i = 0; i < 1000 && !order.length; i++) await vi.advanceTimersByTimeAsync(1);
			await advance(500);
			expect(order).toEqual(['reading']);
			open();
			expect((await drive(reading)).events.some((event) => event.type === 'ScaleReading')).toBe(true);
			await drive(dropped);
			expect(order).toEqual(['reading', 'lost', 'ready', 'disconnect']);
		} finally { for (const spy of spies) spy.mockRestore(); }
		expect(() => core.swapScaleRoles()).toThrow('ordered local recipe input');

		await drive(app.localRecipeHandAction({ runId, stepId: 's_setup001', action: RunActionKind.Next }));
		expect(app.localRecipeView?.current).toBe('s_shot0001');
		await drive(app.localRecipeRunnerAction({ runId, stepId: 's_shot0001', action: RunActionKind.Back }));
		expect(app.localRecipeView?.current).toBe('s_setup001');
		await drive(app.localRecipeHandAction({ runId, stepId: 's_setup001', action: RunActionKind.Next }));
		expect(app.localRecipeView?.current).toBe('s_shot0001');
		await drive(core.onNotification('De1State', new Uint8Array([4, 5]), await advance(1000)));
		await drive(core.onNotification('De1ShotSample', SAMPLE, await advance(250)));
		await saved(app);
		const captures = vi.spyOn(recipeInbox, 'update');
		await drive(core.onNotification('De1State', new Uint8Array([2, 0]), await advance(750)));
		await saved(app);
		const ground = commits(captures).find((c) => c.aborted_ground)?.aborted_ground as { shotJson: string };
		captures.mockRestore();
		const shotId = JSON.parse(ground.shotJson).id as string;
		expect(library.getBean('bean:example')?.remaining).toBe(22);
		expect(await drive(recipeJournal.read())).toBeNull();
		expect(ordinary).not.toHaveBeenCalled();
		const undo = getToasts().find((toast) => toast.action?.label === 'Undo' && toast.message.includes('Aborted shot'));
		expect(undo).toBeTruthy();
		await advance(50);
		// While a change can't be stored the Undo is turned down, and offered again.
		const append = vi.spyOn(recipeInbox, 'append').mockRejectedValue(new Error('disk full'));
		await drive(core.loadCupJson(await drive(raw.cupJson()), await advance(50)));
		undo!.action!.run();
		await drive(core.onTick(await advance(50)));
		append.mockRestore();
		await advance(3_000);
		await saved(app);
		expect((await drive(tab.client.read<unknown[]>('get', [shotId])))).toEqual([]);
		const again = getToasts().find((toast) => toast.action?.label === 'Undo' && toast.message === recipeStillSaving());
		expect(again).toBeTruthy();
		again!.action!.run();
		await drive(core.onTick(await advance(50))); // waits behind the actual Undo lane
		await saved(app);
		const kept = await drive(history.loadShot(shotId));
		expect(kept?.record.samples).toHaveLength(1);
		expect(library.getBean('bean:example')?.remaining).toBe(22);
		expect(ordinary).not.toHaveBeenCalled();
		history.setNotes(shotId, 'Example note');
		await drive(history.flushed());
		const rows = await drive(tab.client.read<{ id: string; rowJson: string }[]>('get', [shotId]));
		const stored = JSON.parse(rows[0].rowJson);
		expect(stored.record.samples).toHaveLength(1);
		expect(stored.metadata.notes).toBe('Example note');
		const { HistoryStore } = await import('#lib/history/store.svelte.js');
		const reopened = new HistoryStore();
		await drive(reopened.whenReady());
		expect((await drive(reopened.loadShot(shotId)))?.record.samples).toHaveLength(1);

		expect(app.localRecipeView?.phase).toBe(RunPhase.Armed); // core re-arms the next cup
		await drive(app.armLocalRecipe(JSON.stringify({ v: 1, id: 'recipe:filter', name: 'Example filter', createdAt: 1, updatedAt: 1,
			brew: { method: 'pourover', doseG: 15, water: { mode: 'ratio', value: 15 }, tempC: 92 },
			steps: [{ id: 's_pour0001', kind: 'pour', target: { mode: 'total', g: 225, on: 'cupScale' }, advance: 'manual' }]
		}), {}, {}));
		// The next pull is truly unowned: the core queues it with its own
		// identity, and the one consumer records its exact native row and
		// debit in its inbox entry, then writes both under the lock.
		// No ordinary outbox write, no attributed re-assembly.
		const rawCapture = vi.spyOn(tab.client, 'capture');
		await saved(app);
		const unownedSaves = vi.spyOn(recipeInbox, 'update');
		await drive(core.onNotification('De1State', new Uint8Array([4, 5]), await advance(1000)));
		await drive(core.onNotification('De1ShotSample', SAMPLE, await advance(250)));
		await drive(core.onNotification('De1State', new Uint8Array([2, 0]), await advance(11_750)));
		await saved(app);
		expect(rawCapture).not.toHaveBeenCalled();
		const envelope = unownedSaves.mock.calls.flatMap(([, progress]) => ('unowned' in progress ? [progress] : []))[0];
		const ordinaryId = JSON.parse(envelope.unowned.rowJson!).id;
		expect(JSON.parse(envelope.unowned.rowJson!).debitNow).toMatchObject({ kind: 'new' });
		rawCapture.mockRestore();
		unownedSaves.mockRestore();
		expect(await drive(recipeJournal.read())).toBeNull();
		await drive(history.flushed());
		expect((await drive(history.loadShot(ordinaryId)))?.record.samples).toHaveLength(1);
		expect(history.get(ordinaryId)).toMatchObject({ bagDebit: 18 });
		expect(history.get(ordinaryId)?.debitNow, 'only on its way there').toBeUndefined();
		expect(library.getBean('bean:example')?.remaining).toBe(4);

		// Actual machine-step Redo keeps the previous positive owner. A real
		// reset of the replacement releases it via the rowless FIFO; final
		// MarkDone's own run row is left out: history still has the run's shot.
		const steps = [0, 1].map((n) => ({ ...recipe.steps[1], id: `s_shot000${n}` }));
		const checkpoint = async () => {
			await saved(app);
			return drive(tab.client.once<CaptureCheckpoint>('recipeCaptureCheckpoint'));
		};
		const written = vi.spyOn(recipeInbox, 'update');
		const rowsOf = async (run: string) => {
			await saved(app);
			const { rows } = await drive(tab.client.read<{ rows: { id: string }[] }>('syncRows', { afterRid: 0, limit: 100 }));
			return (await drive(tab.client.read<{ rowJson: string }[]>('get', rows.map((r) => r.id))))
				.map((r) => JSON.parse(r.rowJson) as { id: string; runOnly?: boolean; run?: { runId: string }; record: { samples: unknown[] } }).filter((r) => r.run?.runId === run);
		};
		const start = async () => {
			await drive(core.onNotification('De1State', new Uint8Array([4, 5]), await advance(1000)));
			await drive(core.onNotification('De1ShotSample', SAMPLE, await advance(250)));
		};
		const pull = async () => {
			await start();
			await drive(core.onNotification('De1State', new Uint8Array([2, 0]), await advance(12_000)));
		};
		const lose = async () => {
			await start();
			await advance(100);
			await drive(core.reset());
			await drive(core.onNotification('De1State', new Uint8Array([2, 0]), await advance(100)));
		};
		const runner = async (run: string, stepId: string, action: RunActionKind) => {
			await advance(100);
			await drive(app.localRecipeRunnerAction({ runId: run, stepId, action }));
		};
		const closeOf = (run: string) => (commits(written) as (CaptureCommit & { run_id: string; closed_run_json?: string })[]).find((c) => c.run_id === run && c.closed_run_json)!;
		await drive(app.armLocalRecipe(JSON.stringify({ ...recipe, id: 'recipe:two-shots', steps }), {}, {}));
		const twoRun = app.localRecipeView!.runId!;
		await pull();
		const beforeRedo = await checkpoint();
		const ownerId = (beforeRedo.openRun as { shots: { id: string }[] }).shots[0].id;
		const rawRow = (await drive(tab.client.read<{ rowJson: string }[]>('get', [ownerId])))[0].rowJson;
		const bagAfterShot = library.recipeCaptureFacts();
		await runner(twoRun, 's_shot0000', RunActionKind.Redo);
		expect((await checkpoint()).openRun).toEqual(beforeRedo.openRun);
		await lose();
		expect((await checkpoint()).openRun).toMatchObject({ shots: [] });
		expect(commits(written).some((c) => c.released_shots?.length === 1)).toBe(true);
		await runner(twoRun, 's_shot0000', RunActionKind.MarkDone);
		await lose();
		await runner(twoRun, 's_shot0001', RunActionKind.MarkDone);
		expect((await rowsOf(twoRun)).map((r) => r.id)).toEqual([ownerId]);
		const closed = closeOf(twoRun);
		expect(closed).toBeTruthy();
		expect((await drive(tab.client.read<{ rowJson: string }[]>('get', [ownerId])))[0].rowJson).toBe(rawRow);
		expect(library.recipeCaptureFacts()).toEqual(bagAfterShot);

		// The same group ending on an instruction step: the hand-side closure
		// is terminal too, and leaves its run row out the same way.
		await drive(app.armLocalRecipe(JSON.stringify({ ...recipe, id: 'recipe:two-shots-serve',
			steps: [...steps, { id: 's_serve001', kind: 'instruction', body: 'Serve' }] }), {}, {}));
		const serveRun = app.localRecipeView!.runId!;
		await pull();
		const serveOwner = ((await checkpoint()).openRun as { shots: { id: string }[] }).shots[0].id;
		const serveRow = (await drive(tab.client.read<{ rowJson: string }[]>('get', [serveOwner])))[0].rowJson;
		const bagAfterServeShot = library.recipeCaptureFacts();
		await runner(serveRun, 's_shot0000', RunActionKind.Redo);
		await lose();
		await runner(serveRun, 's_shot0000', RunActionKind.MarkDone);
		await lose();
		await runner(serveRun, 's_shot0001', RunActionKind.MarkDone);
		expect(app.localRecipeView?.current).toBe('s_serve001');
		await advance(100);
		await drive(app.localRecipeHandAction({ runId: serveRun, stepId: 's_serve001', action: RunActionKind.Next }));
		expect((await rowsOf(serveRun)).map((r) => r.id)).toEqual([serveOwner]);
		expect(closeOf(serveRun)).toBeTruthy();
		expect((await drive(tab.client.read<{ rowJson: string }[]>('get', [serveOwner])))[0].rowJson).toBe(serveRow);
		expect(library.recipeCaptureFacts()).toEqual(bagAfterServeShot);

		// A genuinely empty group receives exactly one light whole-run row.
		await advance(100);
		await drive(app.armLocalRecipe(JSON.stringify({ ...recipe, id: 'recipe:empty-group', steps: [steps[0]] }), {}, {}));
		const emptyRun = app.localRecipeView!.runId!;
		await lose();
		await runner(emptyRun, 's_shot0000', RunActionKind.MarkDone);
		const [summary, ...more] = await rowsOf(emptyRun);
		expect(more).toEqual([]);
		expect(summary.runOnly).toBe(true);
		expect(summary.record.samples).toEqual([]);
		expect(history.get(summary.id)).toBeTruthy();
		expect(library.recipeCaptureFacts()).toEqual(bagAfterServeShot);
		written.mockRestore();

		// The terminal MarkDone's write loses its reply: the tap was answered,
		// the machine's messages go on, and the consumer's next try finds the
		// close written once.
		await advance(100);
		await drive(app.armLocalRecipe(JSON.stringify({ ...recipe, id: 'recipe:failed-mark', steps: [steps[0]] }), {}, {}));
		const failedRun = app.localRecipeView!.runId!;
		await lose();
		await saved(app);
		const remainingBeforeFault = library.getBean('bean:example')?.remaining;
		const once = tab.client.once.bind(tab.client);
		let lost = 0;
		const fault = vi.spyOn(tab.client, 'once').mockImplementation((async (name: OnceName, arg?: unknown) => {
			const reply = await once(name, arg);
			if (name === 'recipeEntryTake' && !lost++) throw new Error('lost acknowledgement');
			return reply;
		}) as typeof tab.client.once);
		try {
			await runner(failedRun, 's_shot0000', RunActionKind.MarkDone);
			await advance(100);
			expect(lost).toBe(1);
			expect(await recipeInbox.entries()).toHaveLength(1);
			const ingress = vi.spyOn(raw, 'onNotification');
			await drive(core.onNotification('De1State', new Uint8Array([4, 5]), await advance(100)));
			expect(ingress).toHaveBeenCalledTimes(1);
			ingress.mockRestore();
			expect(app.localRecipeStopped).toBe(false);
			expect(await rowsOf(failedRun)).toHaveLength(1);
			expect(library.getBean('bean:example')?.remaining).toBe(remainingBeforeFault);
		} finally { fault.mockRestore(); dismissToast(undo!.id); }
	} finally {
		app.dispose();
		ordinary.mockRestore();
		await drive(tab.client.stop());
		tab.close();
	}
});
