/**
 * The R1w test page (#310 PLAN R1w): the backup seam's SQLite source over the
 * app's own `HistoryDbClient` and history Worker, with real Web Locks,
 * `BroadcastChannel`, OPFS and IndexedDB. Query: `?g=<pool generation>`: it
 * opens `history.db` in `crema-db` generation `g`, which a test makes first
 * (W0's harness page), with its details in this profile's `crema-history`.
 *
 * `window.r1w.restore` can stop after its `n`th row batch has landed, until
 * `go()`, so a test can kill the owner tab between batches.
 */
import type { ChannelLike, LockManagerLike } from '../../../src/lib/history-db/ports.ts';
import { HistoryDbClient, type ClientStatus, type WorkerLike } from '../../../src/lib/history-db/client.ts';
import type { Write } from '../../../src/lib/history-db/protocol.ts';
import { HistoryDb, detailsOf, rowOf } from '../../../src/lib/history/history-db.ts';
import type { StoredShot } from '../../../src/lib/history/model.ts';
import type { ShotSummary } from '../../../src/lib/core/crema-core.ts';
import { SqliteSource, type HistoryDbPort } from '../../../src/lib/history-source/sqlite.ts';
import { clientPort } from '../../../src/lib/history-source/port.ts';
import { idbDetails } from '../../../src/lib/history-source/details.ts';
import initCore, { CremaBridge, NotificationSource } from '../../../src/lib/wasm/de1_wasm.js';
import { RecipeCaptureCoordinator } from '../../../src/lib/history/recipe-capture.ts';
import { recipeInbox, holdOrdinaryRecipeWriter, type CaptureCommit, type EntryProgress, type LibraryFacts } from '../../../src/lib/history-db/recipe-capture.ts';
import type { BagOf, HistoryBags, OnceName, ReadName } from '../../../src/lib/history-db/protocol.ts';
import type { ExportShots, RestoreShotsInput } from '../../../src/lib/history-source/types.ts';

const g = Number(new URLSearchParams(location.search).get('g') ?? 0);

const client = new HistoryDbClient({
	stage: 2,
	expect: { role: 'authority', file: 'history.db', generation: g },
	target: { pool: 'db', generation: g, file: 'history.db', role: 'authority', create: false, journal: 'truncate' },
	build: 'r1w-test',
	makeWorker: () =>
		new Worker(new URL('../../../src/lib/history-db/worker.ts', import.meta.url), { type: 'module' }) as unknown as WorkerLike,
	channel: (name) => new BroadcastChannel(name) as unknown as ChannelLike,
	locks: navigator.locks as unknown as LockManagerLike,
	storage: localStorage,
	events: {
		addEventListener: (t, f) => (t === 'visibilitychange' ? document : window).addEventListener(t, f as EventListener),
		removeEventListener: (t, f) => (t === 'visibilitychange' ? document : window).removeEventListener(t, f as EventListener),
		visibility: () => document.visibilityState
	}
});
client.start();

/** The page has no core wasm: a summary from the counts alone, which is all a restore's rows need here. */
const summarize = (s: StoredShot): ShotSummary =>
	({ v: 1, sampleCount: s.record.samples.length, brewSampleCount: 0, peakPressure: 0, peakTemp: 0 }) as ShotSummary;

// Stage 2 finds `crema-history` there; this profile is the test's own, so make it.
const details = idbDetails(new HistoryDb({ expectExisting: () => false }));

/** Stop after the `at`th write of rows lands, until `go`: a restore's own kind, or an upsert. */
const gate = { at: 0, n: 0, paused: false, go: () => {} };
const base = clientPort(client);
const port: HistoryDbPort = {
	...base,
	async write(w: Write) {
		const out = await base.write(w);
		if ((w.kind === 'upsert' || w.kind === 'restore') && gate.at > 0 && ++gate.n === gate.at) {
			gate.paused = true;
			await new Promise<void>((r) => (gate.go = r));
			gate.paused = false;
		}
		return out;
	}
};
const source = new SqliteSource({ db: port, details, summarize, batch: 2 });

const err = (e: unknown) => ({ ok: false, code: (e as { code?: string }).code ?? 'js', message: String((e as Error).message ?? e) });

let cut: ExportShots | null = null;

// R6 fault boundaries use the real core, history client/owner, and OPFS
// inbox. This isolated test profile's synthetic library is one localStorage
// envelope, a copy of history.db's weights with its id (X70); BeanLibraryStore
// itself is exercised in Vitest.
const RECIPE_LIBRARY = 'recipe-test-library';
const recipeLibrary = (): { id: string | null; bags: BagOf[] } =>
	JSON.parse(localStorage.getItem(RECIPE_LIBRARY) ?? '{"id":null,"bags":[{"beanId":"bean:example","weight":{"remaining":40,"bagSize":40}}]}');
const recipeFacts = (): LibraryFacts => ({ marker: null, bags: recipeLibrary().bags });
let recipePhase: 'record' | 'take' | 'copy' | null = null;
let recipePaused = false;
async function pauseRecipe() { recipePaused = true; await new Promise<void>(() => {}); }
async function createRecipeCoordinator() {
	await initCore();
	const core = new CremaBridge();
	const history = {
		async once<T>(name: OnceName, arg?: unknown): Promise<T> {
			const out = await client.once<T>(name, arg);
			if (recipePhase === 'take' && name === 'recipeEntryTake' && (arg as CaptureCommit).aborted_ground) await pauseRecipe();
			return out;
		},
		read: <T>(name: ReadName, ...args: unknown[]) => client.read<T>(name, ...args),
		capture: (row: string) => client.capture(row)
	};
	const library = {
		recipeCaptureFacts: recipeFacts,
		storedBags: recipeLibrary,
		takeHistoryBags: (held: HistoryBags) => localStorage.setItem(RECIPE_LIBRARY, JSON.stringify(held)),
		// No bag enters, leaves or is weighed here.
		holdBags: () => {},
		bagsToTell: null,
		bagsTold: () => {},
		bagsAreHistorys: () => {},
		onBagsMoved: () => {},
		onBagsStored: () => {},
		// Only a recipe's own shot here: none lands without one.
		unownedDebitPlan: () => null
	};
	const inbox = {
		...recipeInbox,
		async update(id: string, progress: EntryProgress) {
			await recipeInbox.update(id, progress);
			if (recipePhase === 'record' && 'commit' in progress && progress.commit.aborted_ground) await pauseRecipe();
		},
		async remove(id: string) {
			const progress = (await recipeInbox.entries()).find((e) => e.id === id)?.progress;
			if (recipePhase === 'copy' && progress && 'commit' in progress && progress.commit.aborted_ground) await pauseRecipe();
			await recipeInbox.remove(id);
		}
	};
	return { core, coordinator: new RecipeCaptureCoordinator(core, history, library, inbox) };
}

const r1w = {
	tab: client.tab,
	async recipeAbortAt(phase: NonNullable<typeof recipePhase>) {
		const { core, coordinator } = await createRecipeCoordinator();
		const recipe = { v: 1, id: 'recipe:example', name: 'Example', createdAt: 1, updatedAt: 1, steps: [
			{ id: 's_shot0001', kind: 'shot', profile: { type: 'profile', id: 'profile:example', name: 'Example' }, doseG: 18, yieldTarget: { mode: 'grams', value: 36 } }
		] };
		const at = { monoMs: 0, wallMs: 100_000 };
		await coordinator.open(at, () => {});
		core.set_shot_selections(JSON.stringify({ bean: { beanId: 'bean:example', name: 'Example bag' } }));
		core.on_notification(NotificationSource.De1State, new Uint8Array([2, 0]), 0);
		const refused = coordinator.arm(at, JSON.stringify(recipe), {}, {} as Parameters<typeof coordinator.arm>[3]);
		if (refused) throw new Error(refused.refused);
		recipePhase = phase;
		core.on_notification(NotificationSource.De1State, new Uint8Array([4, 5]), 1000);
		core.on_notification(NotificationSource.De1ShotSample, new Uint8Array([0x12, 0x34, 0x90, 0x00, 0x28, 0x00, 0x5C, 0x80, 0x00, 0x58, 0x00, 0x5A, 0x00, 0x5D, 0x00, 0x60, 0x40, 0x03, 0x96]), 1250);
		const out = core.on_notification(NotificationSource.De1State, new Uint8Array([2, 0]), 2000);
		// The completion's own native identity names its head.
		const done = (JSON.parse(out) as { events: { type: string; content?: { recipe_capture?: number | null } }[] }).events.find((e) => e.type === 'ShotCompleted');
		coordinator.completed({ ctx: { completedAt: 102_000 } as never, capture: done!.content!.recipe_capture!, content: { duration: 1_000, disposition: 'DiscardAborted' }, fallbackDoseG: 18 }, () => {}, () => {});
		coordinator.wake();
	},
	recipePaused: () => recipePaused,
	/** What the inbox's first entry writes, as recorded in it. */
	async recipeEntry(): Promise<CaptureCommit | null> {
		const progress = (await recipeInbox.entries())[0]?.progress;
		return progress && 'commit' in progress ? progress.commit : null;
	},
	recipeFacts,
	/** What history.db holds the bag at. */
	recipeHeld: async () => (await client.read<HistoryBags | null>('bags'))?.bags[0]?.weight.remaining ?? null,
	recipeCheckpoint: () => client.once('recipeCaptureCheckpoint'),
	async recipeRecover() {
		const { core, coordinator } = await createRecipeCoordinator();
		try { await coordinator.deliverBacklog(() => {}); }
		finally { await coordinator.close(); core.free(); }
	},
	async ordinaryAdmission() {
		try { const release = await holdOrdinaryRecipeWriter(); release(); return { ok: true }; }
		catch (e) { return err(e); }
	},
	ordinaryWriteProbe() {
		void client.write({ kind: 'upsert', rows: [{ rowJson: JSON.stringify({ id: 'ordinary-during-capture', completedAt: 1, record: { duration: 1 } }) }] }).catch(() => {});
		return client.read('writeSeq'); // same sender's barrier after the attempted write
	},
	async ordinaryMutation() {
		try { await client.once('releaseHolds', []); return { ok: true }; }
		catch (e) { return err(e); }
	},
	status: () => client.status,
	/** `shots`, whole: details, then rows, as a capture writes them. */
	async seed(shots: StoredShot[]) {
		await details.put(shots.map(detailsOf), 'keep');
		return client.write({ kind: 'upsert', rows: shots.map((s) => ({ rowJson: JSON.stringify(rowOf(s, summarize(s))) })) });
	},
	mergeRuns: (records: string[]) => source.mergeRuns(records),
	async beginExport() {
		cut = await source.exportShots();
		return { total: cut.total };
	},
	async finishExport() {
		if (!cut) throw new Error('No cut');
		try {
			const runs = await cut.runs!();
			const passes: StoredShot[][] = [];
			for (let i = 0; i < 2; i++) {
				const rows: StoredShot[] = [];
				for await (const shot of cut.pass()) rows.push(shot);
				passes.push(rows);
			}
			return { runs, passes };
		} finally {
			await cut.close();
			cut = null;
		}
	},
	/** Step 7 of a restore; with `pauseAfter`, stops after that many row batches until {@link go}. */
	async restore(input: Omit<RestoreShotsInput, 'backupIds'> & { backupIds: string[] }, pauseAfter = 0) {
		gate.at = pauseAfter;
		gate.n = 0;
		try {
			return { ok: true, value: await source.restoreShots({ ...input, backupIds: new Set(input.backupIds) }) };
		} catch (e) {
			return err(e);
		}
	},
	paused: () => gate.paused,
	go: () => gate.go(),
	/** Every row, by id: its rating. */
	async rows(): Promise<Record<string, number>> {
		const out: Record<string, number> = {};
		const ids = [...(await source.listedIds())];
		for (let i = 0; i < ids.length; i += 50) {
			const got = await client.read<{ id: string; rowJson: string }[]>('get', ids.slice(i, i + 50));
			for (const r of got) out[r.id] = (JSON.parse(r.rowJson) as StoredShot).metadata.rating ?? 0;
		}
		return out;
	},
	/** Which of `ids` have details. */
	async withDetails(ids: string[]) {
		return [...(await details.get(ids)).keys()].sort();
	},
	stop: () => client.stop(),
	until: (want: Partial<ClientStatus>, ms = 20_000) =>
		new Promise<ClientStatus>((resolve, reject) => {
			const ok = (s: ClientStatus) => Object.entries(want).every(([k, v]) => (s as never)[k] === v);
			if (ok(client.status)) return resolve(client.status);
			const off = client.onStatus((s) => {
				if (ok(s)) {
					off();
					resolve(s);
				}
			});
			setTimeout(() => {
				off();
				reject(new Error(`status ${JSON.stringify(client.status)} never matched ${JSON.stringify(want)}`));
			}, ms);
		})
};

(window as unknown as { r1w: typeof r1w }).r1w = r1w;
document.body.dataset.ready = '1';
