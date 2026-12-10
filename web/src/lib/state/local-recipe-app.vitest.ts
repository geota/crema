import { expect, test, vi } from 'vitest';
import { CremaBridge } from '#lib/wasm/de1_wasm.js';
import { getBeanStore } from '#lib/bean/index.js';
import { blankBean } from '#lib/bean/model.js';
import type { CremaCore } from '#lib/core/index.js';
import type { CaptureAuthority, CaptureCheckpoint, CaptureCommit, CaptureGroupEvidence } from '#lib/history-db/recipe-capture.js';
import { RECIPE_CAPTURE_LOCK, recipeJournal } from '#lib/history-db/recipe-capture.js';
import { Env, openTab } from '#lib/history-db/test-kit.js';
import { freshStorage } from '#lib/history/idb-test-kit.js';
import { freshFile, memoryDetails, memoryDisk } from '#lib/history-source/sqlite-kit.js';
import { getHistoryStore } from '#lib/history/store.svelte.js';
import { dismissToast, getToasts } from '#lib/components/shared/toast.svelte.js';
import { RunActionKind, RunPhase } from '#lib/core/crema-core.js';

const { bootHistoryDb } = vi.hoisted(() => ({ bootHistoryDb: vi.fn() }));
vi.mock('#lib/history-db/start.js', async (importOriginal) => ({
	...(await importOriginal<typeof import('#lib/history-db/start.js')>()),
	bootHistoryDb,
	stagedBootActive: () => false
}));

/** Test-only OPFS atomic replacement, with real page/owner RPC and SQLite WASM. */
function journalFile() {
	let text: string | null = null;
	Object.defineProperty(navigator, 'storage', { configurable: true, value: { getDirectory: async () => ({
		async getFileHandle(_name: string, opts?: { create?: boolean }) {
			if (text === null) {
				if (!opts?.create) throw new DOMException('missing', 'NotFoundError');
				text = '';
			}
			return { getFile: async () => ({ text: async () => text }), createWritable: async () => {
				let staged = '';
				return { write: async (value: string) => { staged = value; }, close: async () => { text = staged; }, abort: async () => {} };
			} };
		},
		async removeEntry() { text = null; }
	}) } });
}

// Same synthetic Bookoo frame used by the core's scale unit tests.
function bookoo(g: number): Uint8Array {
	const c = Math.round(g * 100);
	const bytes = new Uint8Array(20);
	bytes.set([3, 0x0b, 0, 0, 0, 0, 0x2b, (c >> 16) & 0xff, (c >> 8) & 0xff, c & 0xff]);
	bytes[19] = bytes.slice(0, 19).reduce((a, b) => a ^ b, 0);
	return bytes;
}

const recipe = { v: 1, id: 'recipe:example', name: 'Example', createdAt: 1, updatedAt: 1, steps: [
	{ id: 's_setup001', kind: 'instruction', body: 'Prepare the cup' },
	{ id: 's_shot0001', kind: 'shot', profile: { type: 'profile', id: 'profile:example', name: 'Example' }, doseG: 18, yieldTarget: { mode: 'grams', value: 36 } }
] };

test('actual dormant app boot recovers the prior journal, orders live core input and never legacy-records an attributed abort', async () => {
	journalFile();
	const disk = memoryDisk();
	const env = new Env({ engine: (ctx) => disk.engine(ctx), onKill: (ctx) => disk.kill(ctx), recipeJournal: () => recipeJournal.read() });
	const file = freshFile();
	await disk.plant(file);
	const expectFile = { role: 'authority' as const, file, generation: 0 };
	const target = { pool: 'db' as const, generation: 0, file, role: 'authority' as const, create: false, journal: 'truncate' as const };
	const tab = openTab(env, { stage: 2, expect: expectFile, target });
	await tab.client.read('writeSeq');
	Object.defineProperty(navigator, 'locks', { configurable: true, value: env.locks.forCtx(tab.ctx) });
	freshStorage({ stage2: async () => ({ client: tab.client, details: memoryDetails(), storage: localStorage }) });
	bootHistoryDb.mockResolvedValue({ client: tab.client, choice: { stage: 2, target, expect: expectFile } });
	const library = getBeanStore();
	library.upsertBean({ ...blankBean('bean:example'), name: 'Example bag', bagSize: 40, remaining: 40 });
	library.setActiveBean('bean:example');
	const seed = new CremaBridge();
	try {
		await navigator.locks.request(RECIPE_CAPTURE_LOCK, { mode: 'exclusive' }, async () => {
			const authority = await tab.client.once<CaptureAuthority>('recipeCaptureAuthority');
			const at = { monoMs: 0, wallMs: Date.now() - 1000 };
			const capture = JSON.parse(seed.recipe_arm_local_json(JSON.stringify({ facts: { authority, expected: null, ...library.recipeCaptureFacts(), fallbackDoseG: null }, at, recipe, arm: {}, validation: {} }))) as CaptureCommit;
			await recipeJournal.save({ tab: 'recipe:prepared', seq: 1, atMs: at.wallMs, capture });
		});
	} finally { seed.free(); }
	const { getProfileStore } = await import('#lib/profiles/index.js');
	const { blankProfile } = await import('#lib/profiles/model.js');
	const profiles = getProfileStore();
	await profiles.ensureLoaded();
	profiles.save({ ...blankProfile(), id: 'profile:example', name: 'Example', dose: 18, yieldOut: 36 });
	profiles.setActive('profile:example');
	const { createLocalRecipeApp } = await import('./app.svelte.js');
	const history = getHistoryStore();
	const ordinary = vi.spyOn(history, 'recordCaptured');
	const app = await createLocalRecipeApp(null);
	try {
		expect(bootHistoryDb).toHaveBeenCalledWith({ existingAuthorityOnly: true });
		expect(app.localRecipeView?.phase).toBe(RunPhase.Armed);
		expect(await recipeJournal.read()).toBeNull();
		const core = (app as unknown as { core: CremaCore }).core;
		core.setShotSelections({ bean: { beanId: 'bean:example', name: 'Example bag' } });
		await core.onNotification('De1State', new Uint8Array([2, 0]), performance.now());
		const runId = app.localRecipeView!.runId!;
		await app.localRecipeHandAction({ runId, action: RunActionKind.Start });
		expect(app.localRecipeView?.current).toBe('s_setup001');
		await core.onTick(performance.now());
		// This is only the in-process decoder, no navigator.bluetooth or BLE.
		expect(await core.connectScale('BOOKOO_SC', [])).toBeTruthy();
		const reading = await core.onNotification('ScaleWeight', bookoo(1), performance.now());
		expect(reading.events.some((event) => event.type === 'ScaleReading')).toBe(true);
		await core.disconnectScale();
		await app.localRecipeHandAction({ runId, stepId: 's_setup001', action: RunActionKind.Next });
		expect(app.localRecipeView?.current).toBe('s_shot0001');
		await app.localRecipeRunnerAction({ runId, stepId: 's_shot0001', action: RunActionKind.Back });
		expect(app.localRecipeView?.current).toBe('s_setup001');
		await app.localRecipeHandAction({ runId, stepId: 's_setup001', action: RunActionKind.Next });
		expect(app.localRecipeView?.current).toBe('s_shot0001');
		const t = performance.now();
		await core.onNotification('De1State', new Uint8Array([4, 5]), t + 1000);
		await core.onNotification('De1ShotSample', new Uint8Array([0x12, 0x34, 0x90, 0x00, 0x28, 0x00, 0x5C, 0x80, 0x00, 0x58, 0x00, 0x5A, 0x00, 0x5D, 0x00, 0x60, 0x40, 0x03, 0x96]), t + 1250);
		const captures = vi.spyOn(recipeJournal, 'save');
		await core.onNotification('De1State', new Uint8Array([2, 0]), t + 2000);
		const ground = captures.mock.calls.find(([item]) => item.capture.aborted_ground)?.[0].capture.aborted_ground as { shotJson: string };
		captures.mockRestore();
		const shotId = JSON.parse(ground.shotJson).id as string;
		expect(library.getBean('bean:example')?.remaining).toBe(22);
		expect(library.recipeCaptureFacts().marker).toBeTruthy();
		expect(await recipeJournal.read()).toBeNull();
		expect(ordinary).not.toHaveBeenCalled();
		const undo = getToasts().find((toast) => toast.action?.label === 'Undo' && toast.message.includes('Aborted shot'));
		expect(undo).toBeTruthy();
		const now = vi.spyOn(performance, 'now').mockReturnValue(t + 2050);
		try {
			undo!.action!.run();
			await core.onTick(t + 2100); // waits behind the actual Undo lane
			const kept = await history.loadShot(shotId);
			expect(kept?.record.samples).toHaveLength(1);
			expect(library.getBean('bean:example')?.remaining).toBe(22);
			expect(ordinary).not.toHaveBeenCalled();
			history.setNotes(shotId, 'Example note');
			await history.flushed();
			const rows = await tab.client.read<{ id: string; rowJson: string }[]>('get', [shotId]);
			const stored = JSON.parse(rows[0].rowJson);
			expect(stored.record.samples).toHaveLength(1);
			expect(stored.metadata.notes).toBe('Example note');
			const { HistoryStore } = await import('#lib/history/store.svelte.js');
			const reopened = new HistoryStore();
			await reopened.whenReady();
			expect((await reopened.loadShot(shotId))?.record.samples).toHaveLength(1);
		} finally { now.mockRestore(); }

		expect(app.localRecipeView?.phase).toBe(RunPhase.Armed); // core re-arms the next cup
		await app.armLocalRecipe(JSON.stringify({ v: 1, id: 'recipe:filter', name: 'Example filter', createdAt: 1, updatedAt: 1,
			brew: { method: 'pourover', doseG: 15, water: { mode: 'ratio', value: 15 }, tempC: 92 },
			steps: [{ id: 's_pour0001', kind: 'pour', target: { mode: 'total', g: 225, on: 'cupScale' }, advance: 'manual' }]
		}), {}, {});
		// The next pull is truly unowned. Retain its raw ordinary row before
		// releasing the exclusive input lease; no attributed re-assembly.
		const rawCapture = vi.spyOn(tab.client, 'capture');
		await core.onNotification('De1State', new Uint8Array([4, 5]), t + 3000);
		await core.onNotification('De1ShotSample', new Uint8Array([0x12, 0x34, 0x90, 0x00, 0x28, 0x00, 0x5C, 0x80, 0x00, 0x58, 0x00, 0x5A, 0x00, 0x5D, 0x00, 0x60, 0x40, 0x03, 0x96]), t + 3250);
		await core.onNotification('De1State', new Uint8Array([2, 0]), t + 15000);
		expect(rawCapture).toHaveBeenCalledTimes(1);
		const ordinaryId = JSON.parse(rawCapture.mock.calls[0][0]).id;
		rawCapture.mockRestore();
		await history.flushed();
		expect((await history.loadShot(ordinaryId))?.record.samples).toHaveLength(1);
		expect(library.getBean('bean:example')?.remaining).toBe(4);

		// Actual machine-step Redo keeps the previous positive owner. A real
		// reset of the replacement releases it via the rowless FIFO; final
		// MarkDone must read the durable raw group, not the empty owner list.
		let mono = t + 16000;
		const clock = vi.spyOn(performance, 'now').mockImplementation(() => mono);
		const steps = [0, 1].map((n) => ({ ...recipe.steps[1], id: `s_shot000${n}` }));
		try {
			await app.armLocalRecipe(JSON.stringify({ ...recipe, id: 'recipe:two-shots', steps }), {}, {});
			const twoRun = app.localRecipeView!.runId!;
			const checkpoint = () => tab.client.once<CaptureCheckpoint>('recipeCaptureCheckpoint');
			const saved = vi.spyOn(recipeJournal, 'save');
			const start = async () => {
				mono += 1000;
				await core.onNotification('De1State', new Uint8Array([4, 5]), mono);
				mono += 250;
				await core.onNotification('De1ShotSample', new Uint8Array([0x12, 0x34, 0x90, 0x00, 0x28, 0x00, 0x5C, 0x80, 0x00, 0x58, 0x00, 0x5A, 0x00, 0x5D, 0x00, 0x60, 0x40, 0x03, 0x96]), mono);
			};
			const lose = async () => {
				await start();
				mono += 100;
				await core.reset();
				mono += 100;
				await core.onNotification('De1State', new Uint8Array([2, 0]), mono);
			};
			const mark = (stepId: string) => app.localRecipeRunnerAction({ runId: twoRun, stepId, action: RunActionKind.MarkDone });
			await start();
			mono += 12000;
			await core.onNotification('De1State', new Uint8Array([2, 0]), mono);
			const beforeRedo = await checkpoint();
			const ownerId = (beforeRedo.openRun as { shots: { id: string }[] }).shots[0].id;
			const rawRow = (await tab.client.read<{ rowJson: string }[]>('get', [ownerId]))[0].rowJson;
			const bagAfterShot = library.recipeCaptureFacts();
			mono += 100;
			await app.localRecipeRunnerAction({ runId: twoRun, stepId: 's_shot0000', action: RunActionKind.Redo });
			expect((await checkpoint()).openRun).toEqual(beforeRedo.openRun);
			await lose();
			expect((await checkpoint()).openRun).toMatchObject({ shots: [] });
			expect(saved.mock.calls.some(([item]) => (item.capture as unknown as { released_shots?: unknown[] }).released_shots?.length === 1)).toBe(true);
			mono += 100;
			await mark('s_shot0000');
			await lose();
			const beforeTerminal = await checkpoint();
			const once = vi.spyOn(tab.client, 'once');
			mono += 100;
			await mark('s_shot0001');
			const names = once.mock.calls.map(([name]) => name);
			expect(names).toContain('recipeCaptureGroupEvidence');
			expect(names.indexOf('recipeCaptureGroupEvidence')).toBeLessThan(names.indexOf('recipeCaptureApply'));
			const proof = await once.mock.results[names.indexOf('recipeCaptureGroupEvidence')].value as CaptureGroupEvidence;
			expect(proof).toEqual({ stamp: beforeTerminal.stamp, runId: twoRun, hasLinkedRows: true });
			once.mockRestore();
			const closed = saved.mock.calls.map(([item]) => item.capture as CaptureCommit & { run_id: string; closed_run_json?: string }).find((capture) => capture.run_id === twoRun && capture.closed_run_json)!;
			expect(closed.rows).toEqual([]);
			expect(JSON.parse(closed.closed_run_json!).summaryShotId ?? null).toBeNull();
			expect((await tab.client.read<{ rowJson: string }[]>('get', [ownerId]))[0].rowJson).toBe(rawRow);
			expect(library.recipeCaptureFacts()).toEqual(bagAfterShot);

			// A genuinely empty group receives exactly one light whole-run row.
			mono += 100;
			await app.armLocalRecipe(JSON.stringify({ ...recipe, id: 'recipe:empty-group', steps: [steps[0]] }), {}, {});
			const emptyRun = app.localRecipeView!.runId!;
			await lose();
			const emptyBefore = await checkpoint();
			const emptyProof = vi.spyOn(tab.client, 'once');
			mono += 100;
			await app.localRecipeRunnerAction({ runId: emptyRun, stepId: 's_shot0000', action: RunActionKind.MarkDone });
			const evidenceCall = emptyProof.mock.calls.findIndex(([name]) => name === 'recipeCaptureGroupEvidence');
			expect(await emptyProof.mock.results[evidenceCall].value).toEqual({ stamp: emptyBefore.stamp, runId: emptyRun, hasLinkedRows: false });
			emptyProof.mockRestore();
			const emptyClose = saved.mock.calls.map(([item]) => item.capture as CaptureCommit & { run_id: string; closed_run_json?: string }).find((capture) => capture.run_id === emptyRun && capture.closed_run_json)!;
			expect(emptyClose.rows).toHaveLength(1);
			const summary = JSON.parse(emptyClose.rows[0].row_json);
			expect(summary.runOnly).toBe(true);
			expect(summary.record.samples).toEqual([]);
			expect(history.get(summary.id)).toBeTruthy();
			expect(library.recipeCaptureFacts()).toEqual(bagAfterShot);
			saved.mockRestore();

			// Lost close acknowledgement of the actual terminal MarkDone: no
			// later physical input reaches the core, and the original Ready
			// item (which includes the core's light row) stays recoverable.
			mono += 100;
			await app.armLocalRecipe(JSON.stringify({ ...recipe, id: 'recipe:failed-mark', steps: [steps[0]] }), {}, {});
			const failedRun = app.localRecipeView!.runId!;
			await lose();
			const predecessor = await checkpoint();
			const remainingBeforeFault = library.getBean('bean:example')?.remaining;
			const save = recipeJournal.save;
			const fault = vi.spyOn(recipeJournal, 'save').mockImplementationOnce(async (item) => {
				await save(item);
				throw new Error('lost journal acknowledgement');
			});
			try {
				mono += 100;
				await expect(app.localRecipeRunnerAction({ runId: failedRun, stepId: 's_shot0000', action: RunActionKind.MarkDone })).rejects.toThrow('lost journal acknowledgement');
				const pending = (await recipeJournal.read())!;
				expect(pending.capture.rows).toHaveLength(1);
				expect(await tab.client.once('recipeCaptureDelivery', pending)).toEqual({ state: 'ready' });
				expect(await checkpoint()).toEqual(predecessor);
				const raw = await (await import('#lib/core/index.js')).loadCore();
				const ingress = vi.spyOn(raw, 'onNotification');
				try {
					mono += 100;
					await expect(core.onNotification('De1State', new Uint8Array([4, 5]), mono)).rejects.toThrow('Local recipe input stopped');
					expect(ingress).not.toHaveBeenCalled();
					expect(await recipeJournal.read()).toEqual(pending);
					expect(library.getBean('bean:example')?.remaining).toBe(remainingBeforeFault);
				} finally { ingress.mockRestore(); }
			} finally { fault.mockRestore(); dismissToast(undo!.id); }
		} finally { clock.mockRestore(); }
	} finally {
		(app as unknown as { stopBrewTick(): void }).stopBrewTick();
		app.idleSleep.stop();
		ordinary.mockRestore();
		await tab.client.stop();
		tab.close();
	}
});
