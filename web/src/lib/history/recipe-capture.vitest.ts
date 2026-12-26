import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { CremaBridge, NotificationSource, recipeEntrySessionCaptureJson, recipeStillSaving } from '#lib/wasm/de1_wasm.js';
import { callDb, historyWasm, type WasmDb } from '#lib/history-source/sqlite-kit.js';
import { blankBean } from '#lib/bean/model.js';
import { BeanLibraryStore } from '#lib/bean/store.svelte.js';
import type { RecipeFacts, RunAction } from '#lib/core/crema-core.js';
import {
	RECIPE_CAPTURE_LOCK, RECIPE_REFUSED_LIMIT, createRecipeInbox, createRecipeRefused, ordinaryLibraryWritable, recipeCapturePending,
	type CaptureCheckpoint, type CaptureCommit, type PlainCapture, type RecipeJournalItem
} from '#lib/history-db/recipe-capture.js';
import type { Applied, BagDebit, BagMoves, BagOf, ChangeSet, HistoryBags, OnceName, SetBags, Write } from '#lib/history-db/protocol.js';
import { FakeLocks } from '#lib/history-db/test-kit.js';
import { setBags } from './history-bags.js';
import { RecipeCaptureCoordinator, type KeptCapture, type RecipeCompletionContent } from './recipe-capture.js';

// The history test bundle (`pnpm wasm:history:test`), loaded at run time
// so type-checking never needs it built.
type Db = WasmDb & {
	get(json: string): string;
	upsert(json: string): Promise<unknown>;
};
let locks = new FakeLocks();
beforeEach(() => {
	// One controlled clock: the consumer's retries run only when a test moves it.
	vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'Date', 'performance'] });
	localStorage.clear();
	locks = new FakeLocks();
	Object.defineProperty(navigator, 'locks', { configurable: true, value: locks.forCtx('recipe-test') });
});
afterEach(() => vi.useRealTimers());

/** Let everything that waits on no timer finish. */
async function settle(): Promise<void> {
	for (let i = 0; i < 60; i++) await vi.advanceTimersByTimeAsync(0);
}
async function pass(ms: number): Promise<void> {
	await vi.advanceTimersByTimeAsync(ms);
	await settle();
}

let id = 0;
/** The `lost` banner's choices. */
type Choice = 'startEmpty' | 'oldCopy' | 'snapshot';
type Fault = { name: OnceName; when: 'before' | 'after'; times: number };

async function fixture(capacity?: number) {
	const { HistoryDb } = await historyWasm();
	let file = `web-recipe-${++id}.db`;
	const recovery = { migrationSource: [], lateBaseline: '{}' };
	const openFile = async (of: string, role: 'index' | 'authority'): Promise<Db> =>
		await HistoryDb.open(JSON.stringify({ place: 'memory', file: of, role, create: role === 'index', generation: 0, journal: 'exclusiveWal' })) as Db;
	/** A history no recovery made, as the flip makes it. */
	const flipped = async (): Promise<Db> => {
		const index = await openFile(`index-${file}`, 'index');
		await callDb(index, 'flipCopyTo', { place: 'memory', file, journal: 'exclusiveWal', init: { ...recovery, generation: 0, sourceSeq: 0, sourceCount: 0 } });
		index.close(); index.free();
		const made = await openFile(file, 'authority');
		await callDb(made, 'setMigrationDone', '1');
		return made;
	};
	const create = async (): Promise<Db> => await HistoryDb.createRecovery(JSON.stringify({ place: 'memory', file, generation: 0, journal: 'exclusiveWal', recovery })) as Db;
	let db = await create();
	/** Every request that reached the store, in order. */
	const names: OnceName[] = [];
	let faults: Fault[] = [];
	let refuse: string | null = null;
	const fault = (name: OnceName, when: Fault['when']) => {
		const hit = faults.find((f) => f.name === name && f.when === when && f.times > 0);
		if (!hit) return;
		hit.times--;
		throw new Error(when === 'before' ? 'lost request' : 'lost acknowledgement');
	};
	let stuck: Promise<void> | null = null;
	/** The owner's own number for a write of no tab (`#ownWrite`). */
	let own = 0;
	const apply = async (write: Write | { kind: 'setBags'; set: SetBags }): Promise<BagMoves> => {
		const applied = await callDb(db, 'apply', { tab: 'bags', seq: ++own, atMs: 1, write }).catch((e: unknown) => { own--; throw e; }) as Applied;
		if (applied.outcome !== 'done') throw new Error(JSON.stringify(applied));
		return applied.written.bags!;
	};
	const upsert = async (rowJson: string) => (await callDb(db, 'upsert', [{ rowJson }]) as { bags: BagMoves }).bags;
	const changed = new Set<(change: ChangeSet) => void>();
	const history = {
		onChange(listener: (change: ChangeSet) => void): () => void { changed.add(listener); return () => changed.delete(listener); },
		async capture(rowJson: string): Promise<'written'> { await upsert(rowJson); return 'written'; },
		async read<T>(name: string): Promise<T> {
			fault(name as OnceName, 'before');
			return await callDb(db, name) as T;
		},
		async once<T>(name: OnceName, arg?: unknown): Promise<T> {
			await stuck;
			fault(name, 'before');
			names.push(name);
			let out: unknown;
			if (name === 'recipeEntryTake' && refuse !== null) {
				// The store's verdict: the shots land as plain rows with it, paid.
				const plain = await callDb(db, 'recipeCapturePlain', { tab: 'recipe:refused', seq: 1, atMs: 1, capture: arg }) as PlainCapture;
				let bags: BagMoves = { bags: [], emptied: [], debits: [] };
				for (const { rowJson } of plain.parts) if (rowJson) bags = await upsert(JSON.stringify({ ...JSON.parse(rowJson), debitNow: { kind: 'new', doseG: (arg as CaptureCommit).component_debit?.doseG ?? null } }));
				out = { state: 'done', write: { state: 'setAside', reason: refuse, plain: { ...plain, parts: plain.parts.map((p) => ({ ...p, debit: null })) } }, ground: null, bags };
				refuse = null;
			} else if (name === 'setBags') out = await apply({ kind: 'setBags', set: arg as SetBags });
			else if (name === 'recipeUnownedDebit') out = await apply({ kind: 'addDebit', ...(arg as BagDebit) });
			else if (name === 'recipeUnownedRow') {
				// As the owner: a row already there is left alone.
				const { rowJson } = arg as { rowJson: string };
				const { id } = JSON.parse(rowJson) as { id: string };
				out = (JSON.parse(db.get(JSON.stringify([id]))) as unknown[]).length ? { bags: [], emptied: [], debits: [] } : await upsert(rowJson);
			} else out = await callDb(db, name, arg);
			fault(name, 'after');
			return out as T;
		}
	};
	let inboxText: string | null = null;
	let inboxFails = 0;
	const inbox = createRecipeInbox({ read: async () => inboxText, write: async (text) => {
		if (inboxFails > 0) { inboxFails--; throw new Error('inbox write failed'); }
		inboxText = text;
	} }, capacity);
	let journalItem: RecipeJournalItem | null = null;
	const journal = { read: async () => structuredClone(journalItem), remove: async () => { journalItem = null; } };
	let aside: string | null = null;
	const refused = createRecipeRefused({ read: async () => aside, write: async (text) => { aside = text; } });

	const log: string[] = [];
	const told: string[] = [];
	const page = () => {
		const core = new CremaBridge();
		const library = new BeanLibraryStore();
		const coordinator = new RecipeCaptureCoordinator(core, history, library, inbox, refused, journal);
		coordinator.onLog = (line) => { log.push(line); };
		coordinator.onRefused = (line) => { told.push(line); };
		return { core, library, coordinator };
	};
	let now = page();
	const f = {
		history, inbox, refused, names, log, told,
		get core() { return now.core; }, get library() { return now.library; }, get coordinator() { return now.coordinator; },
		rows: (ids: string[]) => (JSON.parse(db.get(JSON.stringify(ids))) as { rowJson: string }[]).map((r) => JSON.parse(r.rowJson) as Record<string, unknown>),
		/** The bag's weight in history.db. */
		held: async () => (await callDb(db, 'bags') as HistoryBags | null)?.bags.find((b: BagOf) => b.beanId === 'bean:example')?.weight.remaining,
		checkpoint: () => history.once<CaptureCheckpoint | null>('recipeCaptureCheckpoint'),
		revision: async () => (await f.checkpoint())?.stamp.revision ?? 0,
		fail(name: OnceName, when: Fault['when'], times = 1) { faults.push({ name, when, times }); },
		heal() { faults = []; inboxFails = 0; },
		failInbox(times = 1) { inboxFails = times; },
		refuseWrite(reason: string) { refuse = reason; },
		/** Requests to the store wait until the returned call. */
		stick(): () => void {
			let go: () => void = () => {};
			stuck = new Promise((resolve) => { go = () => { stuck = null; resolve(); }; });
			return () => go();
		},
		plantJournal(item: RecipeJournalItem) { journalItem = structuredClone(item); },
		get journal() { return journalItem; },
		page,
		async eraseHistory() {
			db.close(); db.free();
			file = `web-recipe-${++id}.db`;
			db = await flipped();
			own = 0;
		},
		/** The rows snapshot, as the store is now. */
		async snapshot() { await callDb(db, 'copyTo', { place: 'memory', file: `snapshot-${file}`, journal: 'exclusiveWal' }); },
		/** The file is lost, and the person makes `choice`. */
		async loseHistory(choice: Choice) {
			db.close(); db.free();
			const snapshot = `snapshot-${file}`;
			if (choice === 'snapshot') {
				db = await openFile(snapshot, 'authority');
				await callDb(db, 'setRecovery', { generation: 1, recovery });
			} else {
				file = `web-recipe-${++id}.db`;
				db = await create();
				if (choice === 'oldCopy') await callDb(db, 'upsert', [{ rowJson: JSON.stringify(ordinary) }]);
			}
			own = 0;
		},
		async open() {
			const done = now.coordinator.open(mono(), () => {});
			await Promise.all([done, settle()]);
			now.core.on_notification(NotificationSource.De1State, new Uint8Array([2, 0]), performance.now());
		},
		/** The page is killed: only the files, localStorage and the store are left. */
		async kill() {
			await Promise.all([now.coordinator.close(), settle()]);
			now = page();
		},
		async close() {
			f.heal();
			await Promise.all([now.coordinator.close(), settle()]);
			db.close(); db.free();
		}
	};
	return f;
}
type Fixture = Awaited<ReturnType<typeof fixture>>;

const mono = () => ({ monoMs: Math.floor(performance.now()), wallMs: Date.now() });
const recipe = JSON.stringify({ v: 1, id: 'recipe:example', name: 'Example', createdAt: 1, updatedAt: 1, steps: [
	{ id: 's_setup001', kind: 'instruction', body: 'Prepare the cup' },
	{ id: 's_shot0001', kind: 'shot', profile: { type: 'profile', id: 'profile:example', name: 'Example' }, doseG: 18, yieldTarget: { mode: 'grams', value: 36 } }
] });
/** A hand brew, then a last espresso, both from one bag. */
const mixed = JSON.stringify({ v: 1, id: 'recipe:mixed', name: 'Example', createdAt: 1, updatedAt: 1,
	brew: { method: 'pourover', doseG: 15, water: { mode: 'ratio', value: 16 } }, steps: [
		{ id: 's_pour0001', kind: 'pour', advance: 'manual', target: { mode: 'total', g: 240, on: 'cupScale' } },
		{ id: 's_shot0001', kind: 'shot', profile: { type: 'profile', id: 'profile:example', name: 'Example' }, doseG: 18, yieldTarget: { mode: 'grams', value: 36 } }
	] });
const arm = (f: Fixture) => f.coordinator.arm(mono(), recipe, {}, {} as RecipeFacts);
/** Arm and wait until it is written. */
async function armed(f: Fixture): Promise<void> {
	expect(arm(f)).toBeNull();
	f.coordinator.wake();
	await settle();
	expect(await f.inbox.entries()).toEqual([]);
}
const step = (f: Fixture, action: string): RunAction => {
	const { runId, current } = f.coordinator.view!;
	return { runId, ...(action === 'start' ? {} : { stepId: current }), action } as unknown as RunAction;
};
/** A tap on the run as it stands: `action` on its current step. */
function tap(f: Fixture, action: string): ReturnType<RecipeCaptureCoordinator['action']> {
	const result = f.coordinator.action(mono(), step(f, action));
	f.coordinator.wake();
	return result;
}

const sample = new Uint8Array([0x12, 0x34, 0x90, 0x00, 0x28, 0x00, 0x5C, 0x80, 0x00, 0x58, 0x00, 0x5A, 0x00, 0x5D, 0x00, 0x60, 0x40, 0x03, 0x96]);
/** One shot of `ms`; `frame` tells the shots apart. Returns the native
 * handoff identity the core stamped on its completion. */
async function pull(f: Fixture, frame: number, ms = 12_000): Promise<number> {
	await pass(100);
	f.core.on_notification(NotificationSource.De1State, new Uint8Array([4, 5]), performance.now());
	await pass(250);
	const marked = sample.slice();
	marked[17] = frame;
	f.core.on_notification(NotificationSource.De1ShotSample, marked, performance.now());
	await pass(ms - 250);
	const out = JSON.parse(f.core.on_notification(NotificationSource.De1State, new Uint8Array([2, 0]), performance.now())) as { events: { type: string; content?: { recipe_capture?: number | null } }[] };
	const capture = out.events.find((e) => e.type === 'ShotCompleted')?.content?.recipe_capture;
	expect(capture).not.toBeNull();
	return capture!;
}
/** The app's side of a completion, then a wake. */
function complete(f: Fixture, capture: number, kept: KeptCapture[] = [], content: RecipeCompletionContent = { duration: 12_000, disposition: 'Record' }, fallbackDoseG = 18): void {
	f.coordinator.completed({ ctx: { completedAt: Date.now() } as never, capture, content, fallbackDoseG }, (k) => { kept.push(k); });
	f.coordinator.wake();
}
const shot = async (f: Fixture, frame: number, kept?: KeptCapture[]) => { complete(f, await pull(f, frame), kept); await settle(); };
const aborted: RecipeCompletionContent = { duration: 1_000, disposition: 'DiscardAborted' };

function bag(f: Fixture, remaining = 60): void {
	f.library.upsertBean({ ...blankBean('bean:example'), name: 'Example bag', bagSize: 60, remaining });
	f.core.set_shot_selections(JSON.stringify({ bean: { beanId: 'bean:example', name: 'Example bag' } }));
}
/** A shot with no recipe that used 10 g. */
const ordinary = { formatVersion: 3, id: 'shot:ordinary', completedAt: 1, metadata: { dose: 10 }, bean: { beanId: 'bean:example', name: 'Example bag', tags: [] }, record: { duration: 1, samples: [] } };
const LIBRARY = 'crema.beans.v1';
const stored = () => JSON.parse(localStorage.getItem(LIBRARY)!) as { bagsId?: string; beans: { id: string; remaining: number }[] };
/** The library as a build from before X70 saves it: no id, and its own weight if it debited. */
function olderBuildSaves(remaining?: number): void {
	const { bagsId: _none, ...env } = stored();
	if (remaining !== undefined) env.beans[0].remaining = remaining;
	localStorage.setItem(LIBRARY, JSON.stringify(env));
}
/** Until the returned call, the library can't be saved. */
function fullStorage(): () => void {
	const set = localStorage.setItem.bind(localStorage);
	const spy = vi.spyOn(localStorage, 'setItem').mockImplementation((key, value) => {
		if (key === LIBRARY) throw new DOMException('full', 'QuotaExceededError');
		set(key, value);
	});
	return () => spy.mockRestore();
}
const select = (f: Fixture) => f.core.set_shot_selections(JSON.stringify({ bean: { beanId: 'bean:example', name: 'Example bag' } }));
/** A library from before X70, there before this version's first start. */
async function olderLibrary(f: Fixture, remaining: number): Promise<void> {
	localStorage.setItem(LIBRARY, JSON.stringify({ schemaVersion: 1, beans: [{ ...blankBean('bean:example'), name: 'Example bag', bagSize: 60, remaining }], roasters: [] }));
	await f.kill();
}
const left = (f: Fixture) => f.library.getBean('bean:example')?.remaining;
const frameOf = (row: Record<string, unknown>) => (row.record as { samples: { sample: { frameNumber: number } }[] }).samples[0].sample.frameNumber;
const idOf = (k: KeptCapture) => String(k.physical?.id ?? (JSON.parse(k.unowned!.rowJson!) as { id: string }).id);
/** The ids of the shots the inbox holds. */
const inboxShots = async (f: Fixture) => (await f.inbox.entries()).flatMap((e) => {
	const core = JSON.parse(e.core) as { shot?: { id: string }; capture?: { shot: { id: string } } };
	const own = core.shot ?? core.capture?.shot;
	return own ? [own.id] : [];
});

// ── Taps come first ────────────────────────────────────────────────────────

test.each(['the store', 'the lock', 'the inbox'] as const)('taps are answered at once, in order, while %s is stuck, and are saved after', async (what) => {
	const f = await fixture();
	try {
		await f.open();
		let free: () => void = () => {};
		if (what === 'the store') free = f.stick();
		else if (what === 'the lock') void locks.forCtx('snapshot').request(RECIPE_CAPTURE_LOCK, { mode: 'shared' }, () => new Promise<void>((done) => { free = done; }));
		else f.failInbox(Infinity);
		await settle();
		// Each answer is there in the same task: no save is waited for.
		expect(arm(f)).toBeNull();
		expect(tap(f, 'start')).not.toHaveProperty('refused');
		expect(tap(f, 'next')).not.toHaveProperty('refused');
		expect(f.coordinator.view?.current).toBe('s_shot0001');
		await settle();
		expect(await f.inbox.entries()).toHaveLength(what === 'the inbox' ? 0 : 3);
		if (what === 'the inbox') f.heal();
		free();
		await pass(3_010);
		expect(await f.inbox.entries()).toEqual([]);
		expect(await f.revision()).toBe(3);
	} finally { await f.close(); }
});

// ── A failed save is tried again by itself ─────────────────────────────────

test('a failed save is tried again after 3 s, 10 s, then every 30 s, and taps in between don\'t put it off', async () => {
	const f = await fixture();
	try {
		await f.open();
		await armed(f);
		const tries: number[] = [];
		const once = f.history.once;
		vi.spyOn(f.history, 'once').mockImplementation(async (name: OnceName, arg?: unknown) => {
			if (name === 'recipeEntryTake') { tries.push(performance.now()); throw new Error('store down'); }
			return once(name, arg) as never;
		});
		const start = performance.now();
		tap(f, 'start');
		await settle();
		for (let i = 0; i < 80; i++) {
			await pass(1_000);
			// A change every 2 s, each waking the consumer.
			if (i % 2) f.coordinator.checkpoint(mono());
			f.coordinator.wake();
		}
		expect(tries.map((t) => t - start)).toEqual([0, 3_000, 13_000, 43_000, 73_000]);
		expect(f.log.filter((l) => l.startsWith('Recipe capture outage'))).toEqual(['Recipe capture outage: store down']);
	} finally { vi.restoreAllMocks(); await f.close(); }
});

test.each(['delivery', 'intake'] as const)('while %s fails a new arm and a machine Start are refused, and the refused one tries at once', async (what) => {
	const f = await fixture();
	try {
		await f.open();
		await armed(f);
		tap(f, 'start');
		await settle();
		if (what === 'delivery') f.fail('recipeEntryTake', 'before', Infinity);
		else f.failInbox(Infinity);
		expect(tap(f, 'next')).not.toHaveProperty('refused');
		await settle();
		// The run in hand goes on; its Start on the machine doesn't.
		const start = tap(f, 'startMachine');
		expect(start).toEqual({ refused: expect.stringContaining('waiting to be saved') });
		expect(f.coordinator.arm(mono(), recipe, {}, {} as RecipeFacts)).toHaveProperty('refused');
		await settle();
		f.heal();
		const before = await f.revision();
		// No time passes: the refused tap itself is the retry.
		expect(tap(f, 'startMachine')).toHaveProperty('refused');
		await settle();
		expect(await f.revision()).toBe(before + 1);
		expect(await f.inbox.entries()).toEqual([]);
		const after = tap(f, 'startMachine') as { refused?: string };
		expect(after.refused ?? '').not.toContain('waiting to be saved');
	} finally { await f.close(); }
});

test('a lock granted after its wait ran out goes on with the delivery at once', async () => {
	const f = await fixture();
	try {
		await f.open();
		let free: () => void = () => {};
		void locks.forCtx('snapshot').request(RECIPE_CAPTURE_LOCK, { mode: 'shared' }, () => new Promise<void>((done) => { free = done; }));
		await settle();
		arm(f);
		f.coordinator.wake();
		await pass(RecipeCaptureCoordinator.lockWaitMs);
		expect(f.log).toEqual(['Recipe capture outage: Another local writer is active']);
		free();
		await settle();
		expect(await f.revision()).toBe(1);
		expect(f.coordinator.holdingIdle).toBe(true);
	} finally { await f.close(); }
});

// ── No lost shot, no doubled one ───────────────────────────────────────────

test('shots that end while saving fails keep their own dose and identity, and all are saved in order', async () => {
	const f = await fixture();
	try {
		await f.open();
		bag(f);
		f.fail('recipeUnownedRow', 'before', Infinity);
		const kept: KeptCapture[] = [];
		complete(f, await pull(f, 3), kept, undefined, 16);
		await settle();
		complete(f, await pull(f, 4), kept, undefined, 18);
		await settle();
		complete(f, await pull(f, 5), kept, undefined, 20);
		await settle();
		expect(f.core.recipe_pending_kind(), 'all taken in').toBeUndefined();
		expect(await f.inbox.entries()).toHaveLength(3);
		expect(kept).toEqual([]);
		f.heal();
		f.coordinator.retryNow();
		await settle();
		const rows = f.rows(kept.map(idOf));
		expect(kept.map((k) => frameOf(JSON.parse(k.unowned!.rowJson!)))).toEqual([3, 4, 5]);
		expect(rows.map((r) => r.bagDebit).sort()).toEqual([16, 18, 20]);
		expect(rows).toHaveLength(3);
		expect(left(f)).toBe(6);
	} finally { await f.close(); }
});

/** Where a page can die on a recipe's own shot, from before its first
 * record to after its last write. */
const kills: Record<string, (f: Fixture) => void> = {
	'before what it writes is recorded': (f) => { vi.spyOn(f.inbox, 'update').mockRejectedValue(new Error('killed')); },
	'before the store has it': (f) => f.fail('recipeEntryTake', 'before', Infinity),
	'after the store has it': (f) => f.fail('recipeEntryTake', 'after', Infinity),
	'before the library has the new weight': (f) => {
		f.fail('bags' as OnceName, 'before', Infinity);
		vi.spyOn(f.inbox, 'remove').mockRejectedValue(new Error('killed'));
	},
	'after the library has the new weight': (f) => { vi.spyOn(f.inbox, 'remove').mockRejectedValue(new Error('killed')); }
};
test.each(Object.keys(kills))('a page killed %s saves the shot once and debits it once', async (where) => {
	const f = await fixture();
	try {
		await f.open();
		bag(f);
		await armed(f);
		tap(f, 'start');
		tap(f, 'next');
		await settle();
		const capture = await pull(f, 3);
		kills[where](f);
		complete(f, capture);
		await settle();
		const ids = await inboxShots(f);
		expect(ids, 'still in the inbox').toHaveLength(1);
		await f.kill();
		vi.restoreAllMocks();
		f.heal();
		await f.open();
		expect(await f.inbox.entries()).toEqual([]);
		const rows = f.rows(ids);
		expect(rows).toHaveLength(1);
		expect(rows[0].run).toBeTruthy();
		expect(rows[0].bagDebit).toBe(18);
		expect(left(f)).toBe(42);
		expect(await f.held()).toBe(42);
	} finally { vi.restoreAllMocks(); await f.close(); }
});

test.each([['recipeUnownedRow', 'before'], ['recipeUnownedRow', 'after']] as const)('a claimless shot killed at %s (%s) is saved once and debited once', async (name, when) => {
	const f = await fixture();
	try {
		await f.open();
		bag(f, 40);
		f.fail(name, when, Infinity);
		complete(f, await pull(f, 3));
		await settle();
		const ids = await inboxShots(f);
		// Its row and its grams land together.
		expect(await f.held()).toBe(when === 'before' ? 40 : 22);
		await f.kill();
		f.heal();
		await f.open();
		expect(f.rows(ids).map((r) => r.bagDebit)).toEqual([18]);
		expect(left(f)).toBe(22);
		expect(await f.held()).toBe(22);
		expect(await f.inbox.entries()).toEqual([]);
	} finally { await f.close(); }
});

test('a lost core acknowledgement stores the shot once, delivers it only once acknowledged, and debits it once', async () => {
	const f = await fixture();
	try {
		await f.open();
		bag(f);
		const capture = await pull(f, 3);
		const kept: KeptCapture[] = [];
		const ack = vi.spyOn(f.core, 'recipe_ack_entry_json').mockImplementationOnce(() => { throw new Error('lost acknowledgement'); });
		complete(f, capture, kept);
		await vi.waitFor(() => expect(ack).toHaveBeenCalled());
		await settle();
		await pass(3_000);
		ack.mockRestore();
		expect(kept).toHaveLength(1);
		expect(f.rows(kept.map(idOf))).toHaveLength(1);
		expect(left(f)).toBe(42);
		expect(await f.inbox.entries()).toEqual([]);
	} finally { await f.close(); }
});

test('an entry whose head the core still holds is never delivered', async () => {
	const f = await fixture();
	try {
		await f.open();
		bag(f);
		const capture = await pull(f, 3);
		vi.spyOn(f.core, 'recipe_ack_entry_json').mockImplementation(() => { throw new Error('lost acknowledgement'); });
		complete(f, capture);
		await settle();
		expect((await f.inbox.entries()).map((e) => e.id)).toEqual([f.core.recipe_pending_head_id()]);
		expect(left(f)).toBe(60);
		expect(f.names).not.toContain('recipeUnownedRow');
	} finally { vi.restoreAllMocks(); await f.close(); }
});

test('a shot whose completion hasn\'t come waits in the core, and is taken only with its own', async () => {
	const f = await fixture();
	try {
		await f.open();
		const capture = await pull(f, 3);
		const kept: KeptCapture[] = [];
		complete(f, capture + 1, kept);
		await settle();
		expect(f.core.recipe_pending_capture()).toBe(capture);
		expect(await f.inbox.entries()).toEqual([]);
		complete(f, capture, kept);
		await settle();
		expect(kept).toHaveLength(1);
	} finally { await f.close(); }
});

/** #1040 review 3: a full inbox refuses the next head, which waits in the
 * core; delivery makes room for it. */
test('a full inbox is delivered first, then takes the shot that waited', async () => {
	const f = await fixture(1);
	try {
		await f.open();
		bag(f);
		f.fail('recipeUnownedRow', 'before', Infinity);
		const kept: KeptCapture[] = [];
		await shot(f, 3, kept);
		const second = await pull(f, 4);
		complete(f, second, kept);
		await settle();
		expect(f.core.recipe_pending_capture(), 'left in the core').toBe(second);
		f.heal();
		f.coordinator.retryNow();
		await settle();
		expect(kept).toHaveLength(2);
		expect(left(f)).toBe(24);
		expect(f.core.recipe_pending_kind()).toBeUndefined();
	} finally { await f.close(); }
});

/** #1047 R4: an unowned shot under a run and the checkpoint behind it are
 * stored in one inbox write and released together. */
test('a claimless shot under a run and its checkpoint are stored in one write, or neither', async () => {
	const f = await fixture();
	try {
		await f.open();
		await armed(f);
		await pass(100);
		// A pull already flowing at a reconnect: no step claims it.
		f.core.on_notification(NotificationSource.De1State, new Uint8Array([4, 5]), performance.now());
		f.core.reset();
		const capture = await pull(f, 4);
		const append = vi.spyOn(f.inbox, 'append');
		f.failInbox();
		complete(f, capture);
		await f.coordinator.take();
		expect(await f.inbox.entries()).toEqual([]);
		expect(f.core.recipe_pending_capture()).toBe(capture);
		await pass(3_000);
		expect(append.mock.calls.at(-1)).toHaveLength(2);
		expect(await f.inbox.entries()).toEqual([]);
		expect(await f.revision()).toBe(2);
	} finally { vi.restoreAllMocks(); await f.close(); }
});

test('a claimless shot and its checkpoint, killed once stored, are both written at the next start', async () => {
	const f = await fixture();
	try {
		await f.open();
		await armed(f);
		await pass(100);
		f.core.on_notification(NotificationSource.De1State, new Uint8Array([4, 5]), performance.now());
		f.core.reset();
		const capture = await pull(f, 4);
		vi.spyOn(f.core, 'recipe_ack_pair_json').mockImplementation(() => { throw new Error('killed'); });
		complete(f, capture);
		await settle();
		expect((await f.inbox.entries()).map((e) => (JSON.parse(e.core) as { kind: string }).kind)).toEqual(['unowned', 'session']);
		const ids = await inboxShots(f);
		const before = await f.revision();
		await f.kill();
		await f.open();
		expect(f.rows(ids)).toHaveLength(1);
		expect(await f.revision()).toBeGreaterThan(before);
		expect(await f.inbox.entries()).toEqual([]);
	} finally { vi.restoreAllMocks(); await f.close(); }
});

test.each(['before', 'after'] as const)('an aborted shot killed %s its ground is written is debited once', async (when) => {
	const f = await fixture();
	try {
		await onShotStep(f);
		f.fail('recipeEntryTake', when, Infinity);
		complete(f, await pull(f, 3, 1_000), [], aborted);
		await settle();
		expect(await f.held()).toBe(when === 'before' ? 60 : 42);
		expect(await f.inbox.entries(), 'kept until answered').not.toEqual([]);
		await f.kill();
		f.heal();
		await f.open();
		expect(await f.inbox.entries()).toEqual([]);
		expect(left(f)).toBe(42);
		// The ground is settled: the next change is written.
		const before = await f.revision();
		f.coordinator.checkpoint(mono());
		f.coordinator.wake();
		await settle();
		expect(await f.revision()).toBe(before + 1);
	} finally { await f.close(); }
});

test('closing stores what the last tap queued, and the next start writes it', async () => {
	const f = await fixture();
	try {
		await f.open();
		await armed(f);
		tap(f, 'start');
		await f.kill();
		expect(await f.inbox.entries()).toHaveLength(1);
		expect(await f.revision()).toBe(1);
		await f.open();
		expect(await f.revision()).toBeGreaterThan(1);
		expect(f.coordinator.view?.current).toBe('s_setup001');
	} finally { await f.close(); }
});

// ── Two tabs, and the store's verdicts ─────────────────────────────────────

/** Another tab with the same run writes the next number behind this one's back. */
async function anotherTabWrites(f: Fixture): Promise<void> {
	const { core, coordinator } = f.page();
	const authority = await f.history.once('recipeCaptureAuthority');
	core.recipe_open_route_json(JSON.stringify({ authority, checkpoint: await f.checkpoint(), at: mono() }));
	if (!core.recipe_pending_kind()) core.recipe_checkpoint_local_json(JSON.stringify({ at: mono() }));
	const entry = core.recipe_head_entry_json(undefined, undefined);
	const commit = JSON.parse(recipeEntrySessionCaptureJson(entry, JSON.stringify({ marker: null, bags: [], fallbackDoseG: null }))) as CaptureCommit;
	expect(await f.history.once('recipeEntryWrite', commit)).toMatchObject({ state: 'written' });
	await Promise.all([coordinator.close(), settle()]);
	core.free();
}

/** A run on its Shot step, all written. */
async function onShotStep(f: Fixture, remaining = 60): Promise<void> {
	await f.open();
	bag(f, remaining);
	await armed(f);
	tap(f, 'start');
	tap(f, 'next');
	await settle();
	expect(f.coordinator.view?.current).toBe('s_shot0001');
	expect(await f.inbox.entries()).toEqual([]);
}

test('a tab whose run another tab moved on keeps its shot as a plain one, debits it once, and reopens from history', async () => {
	const f = await fixture();
	try {
		await onShotStep(f);
		const kept: KeptCapture[] = [];
		const capture = await pull(f, 3);
		await anotherTabWrites(f);
		complete(f, capture, kept);
		await settle();
		expect(kept).toHaveLength(1);
		expect(kept[0].capture).toBeNull();
		const [row] = f.rows(kept.map(idOf));
		expect(row.run).toBeUndefined();
		expect(row.bagDebit).toBe(18);
		expect(left(f)).toBe(42);
		// The shot, and the checkpoint its own start queued.
		expect(f.log).toEqual(['Recipe capture refused: Its number was already used', 'Recipe capture refused: Its number was already used', 'Recipe route reopened from history after a change it refused']);
		// The next change lands on the store's own numbers.
		expect(f.coordinator.holdsChanges).toBe(false);
		const before = await f.revision();
		f.coordinator.checkpoint(mono());
		f.coordinator.wake();
		await settle();
		expect(await f.revision()).toBe(before + 1);
	} finally { await f.close(); }
});

test('a refused shot is saved without its recipe, debited once, set aside for a report, and the next one is saved with it', async () => {
	const f = await fixture();
	try {
		await onShotStep(f);
		const kept: KeptCapture[] = [];
		const capture = await pull(f, 3);
		f.refuseWrite('Example refusal');
		complete(f, capture, kept);
		await settle();
		const [row] = f.rows(kept.map(idOf));
		expect(row.run).toBeUndefined();
		expect(left(f)).toBe(42);
		expect(kept[0].unowned?.present).toMatchObject({ beanId: 'bean:example', doseG: 18, content: { duration: 12_000 } });
		expect(await f.refused.entries()).toMatchObject([{ reason: 'Example refusal', stateOnly: false }]);
		// The person is told, in the core's words (#1323).
		expect(f.told).toEqual(['The recipe’s record couldn’t be saved. What it made is in History']);
		expect(await f.inbox.entries()).toEqual([]);
		// Reopened from history, the run is on the step history last had.
		await shot(f, 4, kept);
		expect(kept).toHaveLength(2);
		expect(f.rows([idOf(kept[1])])).toHaveLength(1);
		expect(left(f)).toBe(24);
	} finally { await f.close(); }
});

test('a page killed while a refused shot is being kept saves it once at the next start', async () => {
	const f = await fixture();
	try {
		await onShotStep(f);
		const capture = await pull(f, 3);
		f.refuseWrite('Example refusal');
		f.fail('recipeUnownedRow', 'before', Infinity);
		complete(f, capture);
		await settle();
		const ids = await inboxShots(f);
		await f.kill();
		f.heal();
		await f.open();
		expect(f.rows(ids)).toHaveLength(1);
		expect(left(f)).toBe(42);
		expect(await f.inbox.entries()).toEqual([]);
	} finally { await f.close(); }
});

test.each(['before', 'after'] as const)('a refused close keeps its espresso and its hand brew, each debited once, through a kill %s each row', async (when) => {
	const f = await fixture();
	try {
		await onLastShot(f);
		const capture = await pull(f, 3);
		f.refuseWrite('Example refusal');
		f.fail('recipeUnownedRow', when, Infinity);
		complete(f, capture);
		await settle();
		const [{ progress }] = await f.inbox.entries();
		const { unowned } = progress as { unowned: { rowJson: string; then: { rowJson: string }[] } };
		const ids = [unowned, ...unowned.then].map((p) => (JSON.parse(p.rowJson) as { id: string }).id);
		expect(ids).toHaveLength(2);
		// The first row lands, and the page dies on the second.
		await f.kill();
		f.heal();
		const once = f.history.once;
		let rows = 0;
		const dying = vi.spyOn(f.history, 'once').mockImplementation(async (name: OnceName, arg?: unknown) => {
			if (name !== 'recipeUnownedRow' || ++rows < 2) return once(name, arg) as never;
			if (when === 'after') await once(name, arg);
			throw new Error('killed');
		});
		await expect(f.open()).rejects.toThrow('killed');
		dying.mockRestore();
		await f.kill();
		await f.open();
		expect(f.rows(ids).map((r) => [r.run, r.bagDebit])).toEqual([[undefined, 18], [undefined, 15]]);
		expect(left(f)).toBe(27);
		expect(await f.inbox.entries()).toEqual([]);
	} finally { vi.restoreAllMocks(); await f.close(); }
});

test('an older version\'s entry the core can\'t prepare is set aside, its shot kept, and the app starts (#1187)', async () => {
	const f = await fixture();
	try {
		await onShotStep(f);
		const capture = await pull(f, 3);
		f.fail('recipeEntryTake', 'before', Infinity);
		vi.spyOn(f.inbox, 'update').mockRejectedValue(new Error('killed'));
		complete(f, capture);
		await settle();
		const [entry] = await f.inbox.entries();
		const ids = await inboxShots(f);
		// As that version stored it, with no number, and already debited.
		const core = JSON.parse(entry.core) as { revision?: unknown; capture: { wasDiscarded: boolean } };
		delete core.revision;
		core.capture.wasDiscarded = true;
		await f.kill();
		vi.restoreAllMocks();
		f.heal();
		await f.inbox.remove(entry.id);
		await f.inbox.append({ ...entry, core: JSON.stringify(core) });
		await f.open();
		expect(await f.inbox.entries()).toEqual([]);
		expect(f.rows(ids).map((r) => r.run)).toEqual([undefined]);
		expect(await f.refused.entries()).toMatchObject([{ id: entry.id, stateOnly: false }]);
		expect(left(f)).toBe(42);
	} finally { vi.restoreAllMocks(); await f.close(); }
});

test('a shot worked out from another weight is worked out again, and takes from the bag as it is', async () => {
	const f = await fixture();
	try {
		await onShotStep(f);
		const capture = await pull(f, 3);
		// Written down, then the store is out for a moment while another shot lands.
		f.fail('recipeEntryTake', 'before');
		const kept: KeptCapture[] = [];
		complete(f, capture, kept);
		await settle();
		const ids = await inboxShots(f);
		await f.history.capture(JSON.stringify({ ...ordinary, debitNow: { kind: 'new', doseG: null } }));
		expect(await f.held()).toBe(50);
		await pass(3_000);
		expect(kept).toHaveLength(1);
		expect(f.rows(ids).map((r) => r.bagDebit)).toEqual([18]);
		expect(f.names.filter((n) => n === 'recipeEntryTake').length).toBeGreaterThan(4);
		expect(await f.held()).toBe(32);
		expect(left(f)).toBe(32);
	} finally { await f.close(); }
});

test('a change from an erased history is discarded, and brings no shot back', async () => {
	const f = await fixture();
	try {
		await onShotStep(f);
		const capture = await pull(f, 3);
		f.fail('recipeEntryTake', 'before');
		const kept: KeptCapture[] = [];
		complete(f, capture, kept);
		await settle();
		const ids = await inboxShots(f);
		await f.eraseHistory();
		await pass(3_000);
		expect(f.log).toContain('Recipe change from a history that is gone was discarded');
		expect(f.rows(ids)).toEqual([]);
		expect(kept).toEqual([]);
		expect(left(f)).toBe(60);
		expect(await f.inbox.entries()).toEqual([]);
	} finally { await f.close(); }
});

test.each(['startEmpty', 'oldCopy', 'snapshot'] as const)('a recipe change waiting when the history is lost completes after "%s", its shot kept and charged once (#1343)', async (choice) => {
	const f = await fixture();
	try {
		await onShotStep(f);
		await f.snapshot();
		const capture = await pull(f, 3);
		f.fail('recipeEntryTake', 'before', Infinity);
		complete(f, capture);
		await settle();
		const ids = await inboxShots(f);
		expect(ids).toHaveLength(1);
		await f.kill();
		f.heal();
		await f.loseHistory(choice);
		// The store keeps it, and the page dies before the inbox lets go of it.
		const update = vi.spyOn(f.inbox, 'update').mockRejectedValue(new Error('killed'));
		await expect(f.open()).rejects.toThrow('killed');
		update.mockRestore();
		await f.kill();
		await f.open();
		const [row, ...more] = f.rows(ids);
		expect(more).toEqual([]);
		expect([row.run, row.recipeName, row.bagDebit]).toEqual([undefined, undefined, 18]);
		expect((row.record as { samples: unknown[] }).samples.length, 'its curve').toBeGreaterThan(0);
		expect([await f.held(), left(f)]).toEqual([42, 42]);
		expect(await f.inbox.entries()).toEqual([]);
		// The run isn't restored, and the next recipe works.
		expect(f.coordinator.view?.runId ?? null).toBeNull();
		await armed(f);
		expect(await f.revision()).toBe(1);
	} finally { vi.restoreAllMocks(); await f.close(); }
});

test('refused entries are kept up to a limit, the session\'s own going first (#1187)', async () => {
	let text: string | null = null;
	const refused = createRecipeRefused({ read: async () => text, write: async (next) => { text = next; } });
	const keep = (id: string, stateOnly: boolean) => refused.keep({ id, at: 1, reason: 'Example refusal', entry: {}, stateOnly });
	const ids = async () => (await refused.entries()).map((e) => e.id);
	await keep('shot:0', false);
	for (let i = 0; i < RECIPE_REFUSED_LIMIT + 5; i++) await keep(`state:${i}`, true);
	expect(await ids()).toHaveLength(RECIPE_REFUSED_LIMIT);
	expect((await ids()).slice(0, 2)).toEqual(['shot:0', 'state:6']);
	for (let i = 1; i <= RECIPE_REFUSED_LIMIT; i++) await keep(`shot:${i}`, false);
	expect(await ids()).toEqual(Array.from({ length: RECIPE_REFUSED_LIMIT }, (_, i) => `shot:${i + 1}`));
});

// ── What an older version left ─────────────────────────────────────────────

test.each([[false, false], [true, false], [true, true]])('an older version\'s journal is written once, before the rest of the inbox (already in history: %s, bag already debited: %s)', async (landed, paid) => {
	const f = await fixture();
	try {
		await onShotStep(f);
		const capture = await pull(f, 3);
		f.fail('recipeEntryTake', 'before', Infinity);
		complete(f, capture);
		await settle();
		const [entry] = await f.inbox.entries();
		const ids = await inboxShots(f);
		const { commit } = entry.progress as { commit: CaptureCommit };
		await f.kill();
		f.heal();
		// That version cut the entry into its journal and left the source.
		if (landed) expect(await f.history.once('recipeEntryWrite', commit)).toMatchObject({ state: 'written' });
		olderBuildSaves(paid ? 42 : 60);
		f.plantJournal({ tab: `recipe:${entry.id}`, seq: 1, atMs: Date.now(), capture: commit });
		await f.open();
		expect(f.journal).toBeNull();
		expect(await f.inbox.entries()).toEqual([]);
		expect(f.rows(ids)).toHaveLength(1);
		expect(left(f)).toBe(42);
		expect(await f.held()).toBe(42);
	} finally { await f.close(); }
});

test.each([[100], [82], [64]])('what an older version set aside is charged once, its bag left at %s g', async (weight) => {
	const f = await fixture();
	try {
		await olderLibrary(f, 60);
		localStorage.setItem(LIBRARY, localStorage.getItem(LIBRARY)!.replace('"bagSize":60', '"bagSize":100').replace('"remaining":60', `"remaining":${weight}`));
		// That version pays its parts one by one: an aborted pull, with no row, and a shot.
		const row = { ...ordinary, id: 'shot:second', metadata: { dose: 18 }, bagDebit: 18 };
		await f.inbox.adopt('entry:old', { unowned: {
			rowJson: null, debit: { beanId: 'bean:example', before: 100, remaining: 82 }, present: { shotJson: JSON.stringify({ id: 'shot:first' }) },
			then: [{ rowJson: JSON.stringify(row), debit: { beanId: 'bean:example', before: 82, remaining: 64 } }]
		} } as never);
		await f.kill();
		await f.open();
		expect([left(f), await f.held()]).toEqual([64, 64]);
		expect(f.rows(['shot:second'])).toMatchObject([{ bagDebit: 18 }]);
		expect(await f.inbox.entries()).toEqual([]);
	} finally { await f.close(); }
});

// ── Edits of written rows, and Undo ────────────────────────────────────────

test('a detach and an Undo are refused while anything is being saved, and the Undo stays good', async () => {
	const f = await fixture();
	try {
		await onShotStep(f);
		const kept: KeptCapture[] = [];
		complete(f, await pull(f, 3, 1_000), kept, aborted);
		await settle();
		const { undo } = kept.find((k) => k.undo)!;
		expect(f.rows([String(kept[0].physical!.id)])).toEqual([]);
		expect(left(f), 'an aborted ground is spent').toBe(42);
		f.failInbox(Infinity);
		f.coordinator.checkpoint(mono());
		f.coordinator.wake();
		await settle();
		const undone: KeptCapture[] = [];
		const keep = () => f.coordinator.keepDiscard(undo!, mono(), (k) => { undone.push(k); });
		expect(keep()).toEqual({ refused: recipeStillSaving() });
		expect(f.coordinator.detach(mono(), step(f, 'detach'), 'shot:example')).toHaveProperty('refused');
		f.heal();
		f.coordinator.retryNow();
		await settle();
		expect(keep()).not.toHaveProperty('refused');
		// The kept shot is itself a change not yet saved.
		expect(f.coordinator.detach(mono(), step(f, 'detach'), 'shot:example')).toEqual({ refused: recipeStillSaving() });
		f.coordinator.wake();
		await settle();
		expect(undone).toHaveLength(1);
		expect(f.rows([String(kept[0].physical!.id)])).toHaveLength(1);
		expect(left(f), 'not debited again').toBe(42);
	} finally { await f.close(); }
});

/** On the last step of [mixed], its hand brew poured, all written. */
async function onLastShot(f: Fixture): Promise<void> {
	await f.open();
	bag(f);
	expect(f.coordinator.arm(mono(), mixed, {}, {} as RecipeFacts)).toBeNull();
	expect(tap(f, 'start')).not.toHaveProperty('refused');
	await pass(5_000);
	expect(tap(f, 'next')).not.toHaveProperty('refused');
	await settle();
	expect(f.coordinator.view?.current).toBe('s_shot0001');
	expect(await f.inbox.entries()).toEqual([]);
}

test.each([false, true])('an Undo that also closes a hand brew debits it once, and nothing waits behind it (killed once it is stored: %s)', async (killed) => {
	const f = await fixture();
	try {
		await onLastShot(f);
		const kept: KeptCapture[] = [];
		complete(f, await pull(f, 3, 1_000), kept, aborted);
		await settle();
		const { undo, physical } = kept.find((k) => k.undo)!;
		expect(left(f), 'the aborted ground is spent').toBe(42);
		if (killed) f.fail('recipeEntryTake', 'after', Infinity);
		const result = f.coordinator.keepDiscard(undo!, mono(), (k) => { kept.push(k); });
		expect(result).not.toHaveProperty('refused');
		f.coordinator.wake();
		await settle();
		if (killed) {
			await f.kill();
			f.heal();
			await f.open();
		}
		expect(f.log).toEqual(killed ? ['Recipe capture outage: lost acknowledgement'] : []);
		expect(await f.inbox.entries()).toEqual([]);
		expect(f.rows([String(physical!.id)])).toHaveLength(1);
		expect(left(f), 'and the hand brew\'s 15 g').toBe(27);
		// The next change is saved too.
		const before = await f.revision();
		expect(arm(f)).toBeNull();
		f.coordinator.wake();
		await settle();
		expect(await f.revision()).toBe(before + 1);
	} finally { await f.close(); }
});

test('an Undo is refused while a change waits in the inbox, and is good once it is saved', async () => {
	const f = await fixture();
	try {
		await onLastShot(f);
		const kept: KeptCapture[] = [];
		complete(f, await pull(f, 3, 1_000), kept, aborted);
		await settle();
		const { undo, physical } = kept.find((k) => k.undo)!;
		f.fail('recipeEntryTake', 'before', Infinity);
		f.coordinator.checkpoint(mono());
		f.coordinator.wake();
		await settle();
		expect(f.core.recipe_waiting(), 'the core holds nothing').toBe(0);
		expect(await f.inbox.entries()).toHaveLength(1);
		const keep = () => f.coordinator.keepDiscard(undo!, mono(), () => {});
		expect(keep()).toEqual({ refused: recipeStillSaving() });
		f.heal();
		f.coordinator.retryNow();
		await settle();
		expect(keep()).not.toHaveProperty('refused');
		f.coordinator.wake();
		await settle();
		expect(f.rows([String(physical!.id)])).toHaveLength(1);
		expect(left(f)).toBe(27);
	} finally { await f.close(); }
});

test('a detach of a shot whose own entry still waits is written after it, in order', async () => {
	const f = await fixture();
	try {
		await f.open();
		bag(f);
		const doc = JSON.parse(recipe) as { steps: unknown[] };
		doc.steps.push({ id: 's_serve001', kind: 'instruction', body: 'Serve' });
		expect(f.coordinator.arm(mono(), JSON.stringify(doc), {}, {} as RecipeFacts)).toBeNull();
		tap(f, 'start');
		tap(f, 'next');
		await settle();
		const capture = await pull(f, 3);
		f.fail('recipeEntryTake', 'before', Infinity);
		complete(f, capture);
		await settle();
		const [shotId] = await inboxShots(f);
		const waiting = (await f.inbox.entries()).length;
		const { runId } = f.coordinator.view!;
		const detached = f.coordinator.detach(mono(), { runId, stepId: 's_shot0001', action: 'detach' } as unknown as RunAction, shotId);
		expect(detached).toBeNull();
		f.coordinator.wake();
		await settle();
		expect(await f.inbox.entries()).toHaveLength(waiting + 1);
		expect(f.rows([shotId]), 'neither is written').toEqual([]);
		f.heal();
		f.coordinator.retryNow();
		await settle();
		expect(await f.inbox.entries()).toEqual([]);
		const [row] = f.rows([shotId]);
		expect(row.run, 'the shot landed, then left the run').toBeUndefined();
		expect(row.bagDebit).toBe(18);
		expect(left(f)).toBe(42);
		expect(await f.refused.entries()).toEqual([]);
	} finally { await f.close(); }
});

test('an Undo whose run has moved on keeps the shot as a plain row, with no second debit', async () => {
	const f = await fixture();
	try {
		await onShotStep(f);
		const kept: KeptCapture[] = [];
		complete(f, await pull(f, 3, 1_000), kept, aborted);
		await settle();
		const { undo, physical } = kept.find((k) => k.undo)!;
		await pass(100);
		f.core.on_notification(NotificationSource.De1State, new Uint8Array([4, 5]), performance.now());
		f.core.on_notification(NotificationSource.De1ShotSample, sample, performance.now());
		// Not stored, it isn't let go of: the same Undo works again.
		f.failInbox();
		const refused = f.coordinator.keepDiscard(undo!, mono(), () => {}) as { ordinary: Promise<unknown> };
		await expect(refused.ordinary).rejects.toThrow('inbox write failed');
		await settle();
		const result = f.coordinator.keepDiscard(undo!, mono(), () => {}) as { ordinary: Promise<Record<string, unknown>> | null };
		expect((await result.ordinary)?.run).toBeUndefined();
		expect(f.rows([String(physical!.id)]), 'with what it took').toMatchObject([{ bagDebit: 18 }]);
		expect(left(f)).toBe(42);
	} finally { await f.close(); }
});

// ── A core that restarted after an internal error (#1361) ─────────────────
/** An internal error in the core: the bridge has a new one, and the app hears.
 * The app gives it Brew's bag again (`local-recipe-shot-kept`); here it has none. */
function restart(f: Fixture): void {
	expect(() => f.core.debug_trap()).toThrow();
	f.coordinator.noticeRestart();
	f.core.on_notification(NotificationSource.De1State, new Uint8Array([2, 0]), performance.now());
}

test.each([false, true])('a restarted core\'s shot 1 is never the old shot 1, still waiting (reload: %s)', async (reload) => {
	const f = await fixture();
	try {
		await f.open();
		bag(f);
		f.fail('recipeUnownedRow', 'before', Infinity);
		const first = await pull(f, 3);
		const old: KeptCapture[] = [];
		complete(f, first, old);
		await settle();
		const [oldId] = await inboxShots(f);

		restart(f);
		const second = await pull(f, 4);
		expect(second, 'the same number').toBe(first);
		// Its completion hasn't come: it isn't stored with the old one's facts.
		await f.coordinator.take();
		expect(f.core.recipe_pending_capture()).toBe(second);
		const fresh: KeptCapture[] = [];
		complete(f, second, fresh, { duration: 9_000, disposition: 'Record' });
		await settle();
		const ids = await inboxShots(f);
		expect(ids).toHaveLength(2);
		expect(new Set(ids).size).toBe(2);
		expect(ids[0]).toBe(oldId);
		expect(f.core.recipe_pending_kind(), 'the core let go of it').toBeUndefined();
		expect((await f.inbox.entries()).map((e) => e.content?.duration)).toEqual([12_000, 9_000]);

		if (reload) await f.kill();
		f.heal();
		if (reload) {
			await f.open();
			select(f);
			// The new page's own shot 1.
			await shot(f, 5, fresh);
		} else {
			f.coordinator.retryNow();
			await settle();
			expect(old.map(idOf)).toEqual([ids[0]]);
		}
		expect(f.rows(ids).map(frameOf).sort()).toEqual([3, 4]);
		expect(fresh, 'shown as itself').toHaveLength(1);
		expect(fresh.map((k) => frameOf(f.rows([idOf(k)])[0]))).toEqual([reload ? 5 : 4]);
		expect(left(f), 'the new core\'s shot names no bag here').toBe(reload ? 24 : 42);
		expect(await f.inbox.entries()).toEqual([]);
	} finally { await f.close(); }
});

test('an acknowledgement for the old core\'s shot 1 never drops the new core\'s', async () => {
	const f = await fixture();
	try {
		await f.open();
		bag(f);
		const capture = await pull(f, 3);
		// The core restarts, and pulls its own shot 1, while the first is being stored.
		const append = f.inbox.append.bind(f.inbox);
		let again: () => void = () => {};
		const pulled = new Promise<void>((resolve) => { again = resolve; });
		vi.spyOn(f.inbox, 'append').mockImplementationOnce(async (...heads) => {
			await append(...heads);
			restart(f);
			expect(await pull(f, 4)).toBe(capture);
			again();
		});
		const kept: KeptCapture[] = [];
		complete(f, capture, kept);
		await pulled;
		await settle();
		expect(f.core.recipe_pending_capture(), 'still in the core').toBe(capture);
		complete(f, capture, kept);
		await settle();
		await pass(3_000);
		expect(kept.map((k) => frameOf(f.rows([idOf(k)])[0]))).toEqual([3, 4]);
		expect(left(f), 'the new core\'s shot names no bag here').toBe(42);
	} finally { vi.restoreAllMocks(); await f.close(); }
});

test('no recipe carries on after a restart: not by an arm, a pick or a reopened route', async () => {
	const f = await fixture();
	try {
		await f.open();
		await armed(f);
		tap(f, 'start');
		await settle();
		expect(f.coordinator.view).not.toBeNull();
		// One more change waits, which history will refuse.
		f.fail('recipeEntryTake', 'before', Infinity);
		tap(f, 'next');
		await settle();
		expect((await f.inbox.entries()).length).toBeGreaterThan(0);
		restart(f);
		expect(f.coordinator.view).toBeNull();
		f.heal();
		f.refuseWrite('refused here');
		const reopen = vi.spyOn(f.core, 'recipe_reopen_route_json');
		f.coordinator.retryNow();
		await settle();
		expect(await f.inbox.entries()).toEqual([]);
		expect(f.log.some((l) => l.includes('refused here'))).toBe(true);
		expect(reopen).not.toHaveBeenCalled();
		expect(f.coordinator.attributed).toBe(false);
		expect(f.coordinator.view).toBeNull();
		expect(() => arm(f)).toThrow('Missing local recipe authority');
		expect(f.coordinator.view).toBeNull();
	} finally { vi.restoreAllMocks(); await f.close(); }
});

// ── An aborted pull's Undo with no recipe (#1361) ─────────────────────────
/** An aborted pull, its shot as the Undo has it. `lands`: its debit did. */
async function abortedPull(f: Fixture, lands: boolean): Promise<Record<string, unknown>> {
	const kept: KeptCapture[] = [];
	if (!lands) f.fail('recipeUnownedDebit', 'before', Infinity);
	complete(f, await pull(f, 3, 1_000), kept, aborted);
	await settle();
	expect(await f.held()).toBe(lands ? 42 : 60);
	const [entry] = await f.inbox.entries();
	const unowned = lands ? kept[0].unowned! : (entry.progress as { unowned: KeptCapture['unowned'] }).unowned!;
	return JSON.parse((unowned.present as { shotJson: string }).shotJson) as Record<string, unknown>;
}

test.each([true, false])('an Undo takes its coffee once (its debit landed first: %s), over a kill too', async (lands) => {
	const f = await fixture();
	try {
		await f.open();
		bag(f);
		const pulled = await abortedPull(f, lands);
		f.fail('recipeUnownedRow', 'after', Infinity);
		void f.coordinator.keepPlain(pulled, 18);
		await settle();
		expect((await f.inbox.entries()).at(-1)?.id).toBe(`keep-${String(pulled.id)}`);
		await f.kill();
		f.heal();
		await f.open();
		expect(f.rows([String(pulled.id)]), 'kept, with what it took').toMatchObject([{ bagDebit: 18 }]);
		expect(await f.held()).toBe(42);
		expect(left(f)).toBe(42);
		expect(await f.inbox.entries()).toEqual([]);
	} finally { await f.close(); }
});

test('an Undo\'s row that lands before the pull\'s own debit pays for both', async () => {
	const f = await fixture();
	try {
		await f.open();
		bag(f);
		const pulled = await abortedPull(f, false);
		const [waiting] = await f.inbox.entries();
		await f.inbox.remove(waiting.id);
		f.heal();
		await f.coordinator.keepPlain(pulled, 18);
		expect(await f.held()).toBe(42);
		await f.history.once('recipeUnownedDebit', { shotId: String(pulled.id), beanId: 'bean:example', doseG: 18 });
		expect(await f.held()).toBe(42);
		expect(f.rows([String(pulled.id)])).toMatchObject([{ bagDebit: 18 }]);
	} finally { await f.close(); }
});

test('an Undo the storage can\'t take is refused, and taken once there is room', async () => {
	const f = await fixture();
	try {
		await f.open();
		bag(f);
		const pulled = await abortedPull(f, true);
		f.failInbox();
		await expect(f.coordinator.keepPlain(pulled, 18)).rejects.toThrow('inbox write failed');
		await settle();
		expect(f.coordinator.waits).toBe(false);
		expect(f.rows([String(pulled.id)])).toEqual([]);
		const again = f.coordinator.keepPlain(pulled, 18);
		expect(f.coordinator.holdsChanges, 'only in memory: no reload').toBe(true);
		await again;
		expect(f.rows([String(pulled.id)])).toHaveLength(1);
		expect(await f.held()).toBe(42);
	} finally { await f.close(); }
});

// ── The library and other writers ──────────────────────────────────────────

test('the library changes at once while a change is written, and its weights stay history\'s', async () => {
	const f = await fixture();
	try {
		await f.open();
		bag(f, 40);
		const free = f.stick();
		arm(f);
		f.coordinator.wake();
		await settle();
		expect(f.coordinator.holdingIdle).toBe(false);
		f.library.storeBagFromCore({ ...f.library.getBean('bean:example')!, name: 'Renamed bag', remaining: 22 });
		f.library.toggleFavourite('bean:example');
		const changed = { name: 'Renamed bag', favourite: true, remaining: 40 };
		expect(stored().beans[0]).toMatchObject(changed);
		free();
		await settle();
		expect(stored().beans[0]).toMatchObject(changed);
	} finally { await f.close(); }
});

test('a change the inbox can\'t take keeps the history owner\'s writes out until it is stored, and never the library', async () => {
	const f = await fixture();
	try {
		await f.open();
		bag(f, 40);
		await settle();
		expect(f.coordinator.holdingIdle).toBe(true);
		f.failInbox(Infinity);
		let refuse: () => void = () => {};
		vi.spyOn(f.inbox, 'append').mockImplementationOnce(() => new Promise((_, no) => { refuse = () => no(new Error('disk full')); }));
		arm(f);
		f.coordinator.wake();
		await settle();
		expect(f.coordinator.holdingIdle, 'before the inbox has answered').toBe(false);
		expect(ordinaryLibraryWritable()).toBe(true);
		refuse();
		await settle();
		expect(f.coordinator.holdsChanges).toBe(true);
		expect(await f.inbox.entries()).toEqual([]);
		expect(ordinaryLibraryWritable()).toBe(true);
		expect(f.coordinator.holdingIdle).toBe(false);
		const other = await locks.forCtx('history-owner').request(RECIPE_CAPTURE_LOCK, { mode: 'shared', ifAvailable: true }, async (lock) => lock !== null);
		expect(other, 'the history owner is kept out by the lock').toBe(false);
		f.heal();
		await pass(3_000);
		expect(f.coordinator.holdsChanges).toBe(false);
		expect(f.coordinator.holdingIdle).toBe(true);
		expect(ordinaryLibraryWritable()).toBe(true);
	} finally { await f.close(); }
});

test('a backup waits for a change that is only in this page\'s memory', async () => {
	const f = await fixture();
	Object.defineProperty(navigator, 'storage', { configurable: true, value: { getDirectory: async () => ({ getFileHandle: async () => { throw new DOMException('missing', 'NotFoundError'); } }) } });
	try {
		await f.open();
		expect(await recipeCapturePending()).toBe(false);
		f.failInbox(Infinity);
		arm(f);
		f.coordinator.wake();
		await settle();
		expect(await recipeCapturePending()).toBe(true);
	} finally {
		await f.close();
		Reflect.deleteProperty(navigator, 'storage');
	}
});

// ── The library as a copy of history's weights (X70) ───────────────────────

test('a library that can\'t be saved takes its bags from history at each start, and is saved once it can be', async () => {
	const f = await fixture();
	try {
		await onShotStep(f);
		const heal = fullStorage();
		await shot(f, 3);
		expect(left(f), 'shown').toBe(42);
		expect(stored().beans[0].remaining, 'not saved').toBe(60);
		await f.kill();
		await f.open();
		expect(left(f)).toBe(42);
		select(f);
		await shot(f, 4);
		expect(left(f)).toBe(24);
		heal();
		await f.kill();
		await f.open();
		expect(left(f)).toBe(24);
		expect(stored().beans[0].remaining).toBe(24);
		expect(await f.held()).toBe(24);
	} finally { vi.restoreAllMocks(); await f.close(); }
});

test('storage full from the first start on: a shot is still charged once through restarts', async () => {
	const f = await fixture();
	try {
		await olderLibrary(f, 60);
		const heal = fullStorage();
		await f.open();
		select(f);
		await shot(f, 3);
		expect(await f.held()).toBe(42);
		for (let i = 0; i < 2; i++) {
			await f.kill();
			await f.open();
			expect(left(f)).toBe(42);
			expect(stored().bagsId, 'history\'s id was never saved').toBeUndefined();
		}
		heal();
		await f.kill();
		await f.open();
		expect(stored()).toMatchObject({ bagsId: expect.any(String), beans: [{ remaining: 42 }] });
		expect(await f.held()).toBe(42);
	} finally { vi.restoreAllMocks(); await f.close(); }
});

test.each(['before', 'after'] as const)('a page killed %s the first reconcile is answered keeps each weight', async (when) => {
	const f = await fixture();
	try {
		await olderLibrary(f, 40);
		f.fail('reconcileBags', when, Infinity);
		await expect(f.open()).rejects.toThrow(/lost/);
		expect(stored().beans[0].remaining).toBe(40);
		await f.kill();
		f.heal();
		await f.open();
		expect([left(f), await f.held(), stored().beans[0].remaining]).toEqual([40, 40, 40]);
		select(f);
		await shot(f, 3);
		expect(await f.held()).toBe(22);
	} finally { await f.close(); }
});

test('an older version run in between is right about the bags it saved', async () => {
	const f = await fixture();
	try {
		await onShotStep(f);
		await shot(f, 3);
		expect(left(f)).toBe(42);
		await f.kill();
		olderBuildSaves(30);
		await f.open();
		expect([left(f), await f.held()]).toEqual([30, 30]);
		expect(stored().bagsId).toEqual(expect.any(String));
	} finally { await f.close(); }
});

test('an older version that brought a bag back to its first weight is right too', async () => {
	const f = await fixture();
	try {
		await olderLibrary(f, 60);
		await f.open();
		select(f);
		await shot(f, 3);
		expect(stored().beans[0].remaining).toBe(42);
		await f.kill();
		olderBuildSaves(60);
		await f.open();
		expect([left(f), await f.held()]).toEqual([60, 60]);
	} finally { await f.close(); }
});

test('a new bag history could not be told of is told before a shot takes from it', async () => {
	const f = await fixture();
	try {
		await f.open();
		f.fail('setBags', 'before');
		bag(f);
		await settle();
		expect(await f.held()).toBeUndefined();
		await shot(f, 3);
		expect([left(f), await f.held()]).toEqual([42, 42]);
	} finally { await f.close(); }
});

test('a new bag the library couldn\'t be saved with is still there after a shot from it, which lands', async () => {
	const f = await fixture();
	let room = () => {};
	try {
		await onShotStep(f);
		room = fullStorage();
		f.library.upsertBean({ ...blankBean('bean:new'), name: 'New bag', bagSize: 100, remaining: 100 });
		f.core.set_shot_selections(JSON.stringify({ bean: { beanId: 'bean:new', name: 'New bag' } }));
		await settle();
		expect(stored().beans.map((b) => b.id)).toEqual(['bean:example']);
		await shot(f, 3);
		expect(await f.inbox.entries()).toEqual([]);
		expect(f.library.getBean('bean:new')?.remaining).toBe(82);
		room();
		// The next save has it all.
		f.library.toggleFavourite('bean:new');
		expect(stored().beans.find((b) => b.id === 'bean:new')?.remaining).toBe(82);
	} finally {
		room();
		await f.close();
	}
});

test('an older version that debited nothing leaves history\'s weights as they were', async () => {
	const f = await fixture();
	try {
		await onShotStep(f);
		await shot(f, 3);
		await f.kill();
		olderBuildSaves();
		await f.open();
		expect([left(f), await f.held()]).toEqual([42, 42]);
	} finally { await f.close(); }
});

test('a library that can\'t be read stops the start, and nothing takes', async () => {
	const f = await fixture();
	try {
		await onShotStep(f);
		const text = localStorage.getItem(LIBRARY)!;
		await f.kill();
		localStorage.setItem(LIBRARY, '{broken');
		await expect(f.open()).rejects.toThrow('Cannot read');
		expect(await f.held()).toBe(60);
		await f.kill();
		localStorage.setItem(LIBRARY, text);
		await f.open();
		expect(left(f)).toBe(60);
	} finally { await f.close(); }
});

test('a bag that comes and one that goes are told to history before a shot takes', async () => {
	const f = await fixture();
	try {
		await f.open();
		await settle();
		const free = f.stick();
		bag(f);
		const capture = await pull(f, 3);
		complete(f, capture);
		await settle();
		free();
		await settle();
		expect([left(f), await f.held()]).toEqual([42, 42]);
		f.library.deleteBean('bean:example');
		await settle();
		expect(await f.held()).toBeUndefined();
	} finally { await f.close(); }
});

test('a rename, a sync and a grind change move no weight', async () => {
	const f = await fixture();
	try {
		await onShotStep(f);
		const old = f.library.getBean('bean:example')!;
		await shot(f, 3);
		f.library.upsertBean({ ...old, name: 'Renamed bag' });
		f.library.storeBagFromCore({ ...old, name: 'Synced bag' });
		await settle();
		expect([left(f), await f.held(), stored().beans[0].remaining]).toEqual([42, 42, 42]);
	} finally { await f.close(); }
});

test('a typed weight is history\'s first, and waits for no shot to be charged after it', async () => {
	const f = await fixture();
	try {
		await onShotStep(f);
		const set = (remaining: number, waiting = false) => setBags(
			f.library,
			() => [{ beanId: 'bean:example', weight: { remaining, bagSize: 60 } }],
			() => void f.library.saveEditedBean({ ...f.library.getBean('bean:example')!, remaining }, true),
			{ landTakes: async () => !waiting, takesWaiting: waiting }
		);
		expect(await set(50, true)).toBe('waiting');
		expect([left(f), await f.held()]).toEqual([60, 60]);
		expect(await set(50)).toBe('set');
		expect([left(f), await f.held(), stored().beans[0].remaining]).toEqual([50, 50, 50]);
		// An answer that was lost: it landed, and the copy shows it.
		f.fail('setBags', 'after');
		expect(await set(45)).toBe('unavailable');
		await settle();
		expect([left(f), await f.held()]).toEqual([45, 45]);
		f.fail('setBags', 'before');
		expect(await set(10)).toBe('unavailable');
		await settle();
		expect([left(f), await f.held()]).toEqual([45, 45]);
	} finally { await f.close(); }
});
