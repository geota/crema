import { beforeEach, expect, test, vi } from 'vitest';
import { CremaBridge, NotificationSource } from '#lib/wasm/de1_wasm.js';
import { historyWasm, type WasmDb } from '#lib/history-source/sqlite-kit.js';
import { blankBean } from '#lib/bean/model.js';
import { BeanLibraryStore } from '#lib/bean/store.svelte.js';
import { RECIPE_CAPTURE_LOCK, RECIPE_REFUSED_LIMIT, createRecipeInbox, createRecipeRefused, isUnownedItem, recipeBacklog, type CaptureCommit, type CaptureItem, type LocalFacts, type UnownedItem } from '#lib/history-db/recipe-capture.js';
import type { OnceName } from '#lib/history-db/protocol.js';
import { FakeLocks } from '#lib/history-db/test-kit.js';
import { RecipeCaptureCoordinator, RecipeInputUnsaved, STILL_SAVING, type KeptCapture } from './recipe-capture.js';

// The history test bundle (`pnpm wasm:history:test`), loaded at run time
// so type-checking never needs it built.
type Db = WasmDb & {
	apply(json: string): Promise<string>;
	get(json: string): string;
	upsert(json: string): Promise<unknown>;
};
beforeEach(() => {
	localStorage.clear();
	Object.defineProperty(navigator, 'locks', { configurable: true, value: new FakeLocks().forCtx('recipe-test') });
});
let id = 0;
const names: OnceName[] = [];

async function fixture(capacity?: number) {
	const { HistoryDb } = await historyWasm();
	const file = `web-recipe-${++id}.db`;
	const open = async () => await HistoryDb.open(JSON.stringify({ place: 'memory', file, role: 'authority', journal: 'exclusiveWal' }));
	let db = await HistoryDb.createRecovery(JSON.stringify({ place: 'memory', file, generation: 0, journal: 'exclusiveWal', recovery: { migrationSource: [], lateBaseline: '{}' } })) as Db;
	let item: CaptureItem | null = null;
	const journal = {
		read: async () => item ? structuredClone(item) : null,
		save: async (next: CaptureItem) => { item = structuredClone(next); },
		retire: async () => { item = null; },
		replace: async (_: unknown, next: UnownedItem) => { item = structuredClone(next) as unknown as CaptureItem; }
	};
	let aside: string | null = null;
	const refused = createRecipeRefused({ read: async () => aside, write: async (text) => { aside = text; } });
	let inboxText: string | null = null;
	let inboxDown = false;
	const inbox = createRecipeInbox({ read: async () => inboxText, write: async (text) => {
		if (inboxDown) { inboxDown = false; throw new Error('inbox write failed'); }
		inboxText = text;
	} }, capacity);
	let failAfter: OnceName | null = null;
	let failBefore: OnceName | null = null;
	let refuse: string | null = null;
	const consume = async ({ tab, seq, atMs }: CaptureItem) => {
		const applied = JSON.parse(await db.apply(JSON.stringify({ tab, seq, atMs, write: { kind: 'upsert', rows: [{ rowJson: '[]' }] } }))) as { outcome: string };
		expect(applied.outcome).toBe('refused');
	};
	const history = {
		async capture(rowJson: string): Promise<'written'> { await db.upsert(JSON.stringify([{ rowJson }])); return 'written'; },
		async once<T>(name: OnceName, arg?: unknown): Promise<T> {
			names.push(name);
			if (name === failBefore) { failBefore = null; throw new Error('lost request'); }
			if (name === 'recipeCaptureApply' && refuse) {
				// The store's refusal: rolled back, its sequence consumed.
				const reason = refuse;
				refuse = null;
				await consume(arg as CaptureItem);
				return { outcome: 'refused', reason } as T;
			}
			if (name === 'recipeUnownedRow') {
				// The owner's delivery: the envelope's own tab and sequence.
				const item = arg as UnownedItem;
				expect(await journal.read()).toEqual(item);
				const applied = JSON.parse(await db.apply(JSON.stringify({ tab: item.tab, seq: item.seq, atMs: item.atMs,
					write: { kind: 'upsert', rows: [{ rowJson: item.unowned.rowJson }] } }))) as { outcome: string };
				if (name === failAfter) { failAfter = null; throw new Error('lost acknowledgement'); }
				return applied.outcome as T;
			}
			const method = (db as unknown as Record<string, (arg?: string) => unknown>)[name];
			const result = await (arg === undefined ? method.call(db) : method.call(db, JSON.stringify(arg)));
			if (name === failAfter) { failAfter = null; throw new Error('lost acknowledgement'); }
			return (typeof result === 'string' ? JSON.parse(result) : result) as T;
		}
	};
	let core = new CremaBridge();
	let library = new BeanLibraryStore();
	let coordinator = new RecipeCaptureCoordinator(core, history, library, journal, inbox, refused);
	return { history, journal, inbox, refused, rows: (ids: string[]) => JSON.parse(db.get(JSON.stringify(ids))) as { rowJson: string }[], get core() { return core; }, get library() { return library; }, get coordinator() { return coordinator; },
		failAfter(name: OnceName) { failAfter = name; },
		failBefore(name: OnceName) { failBefore = name; },
		/** The store refuses the next capture, with this reason. */
		refuseApply(reason: string | null) { refuse = reason; },
		/** What an older version's refusal left: the item's sequence consumed. */
		consume,
		/** The next inbox file write fails: the process died before it landed. */
		failInboxWrite() { inboxDown = true; },
		async replaceAuthority() {
			db.close(); db.free();
			// Reuse the generation: only the fresh epoch distinguishes the authority.
			db = await HistoryDb.createRecovery(JSON.stringify({ place: 'memory', file: `web-recipe-${++id}.db`, generation: 0, journal: 'exclusiveWal', recovery: { migrationSource: [], lateBaseline: '{}' } })) as Db;
		},
		async reopen() {
			db.close(); db.free(); db = await open() as Db;
			coordinator.dispose(); core.free(); core = new CremaBridge(); library = new BeanLibraryStore();
			coordinator = new RecipeCaptureCoordinator(core, history, library, journal, inbox, refused);
		},
		close() { coordinator.dispose(); core.free(); db.close(); db.free(); }
	};
}

const at = { monoMs: 0, wallMs: 100_000 };
const recipe = { v: 1, id: 'recipe:example', name: 'Example', createdAt: 1, updatedAt: 1, steps: [
	{ id: 's_shot0001', kind: 'shot', profile: { type: 'profile', id: 'profile:example', name: 'Example' }, doseG: 18, yieldTarget: { mode: 'grams', value: 36 } }
] };
function arm(core: CremaBridge, facts: LocalFacts) {
	return { capture: JSON.parse(core.recipe_arm_local_json(JSON.stringify({ facts, at, recipe, arm: {}, validation: {} }))) as CaptureCommit, output: null };
}

const sample = new Uint8Array([0x12, 0x34, 0x90, 0x00, 0x28, 0x00, 0x5C, 0x80, 0x00, 0x58, 0x00, 0x5A, 0x00, 0x5D, 0x00, 0x60, 0x40, 0x03, 0x96]);
/** The native handoff identity the core stamped on the completion. */
function completion(out: string): number | null {
	const event = (JSON.parse(out) as { events: { type: string; content?: { recipe_capture?: number | null } }[] }).events.find((e) => e.type === 'ShotCompleted');
	return event?.content?.recipe_capture ?? null;
}
function abort(core: CremaBridge): number | null {
	core.on_notification(NotificationSource.De1State, new Uint8Array([4, 5]), 1000);
	core.on_notification(NotificationSource.De1ShotSample, sample, 1250);
	return completion(core.on_notification(NotificationSource.De1State, new Uint8Array([2, 0]), 2000));
}

test('uncertain history delivery is reconciled by the original envelope after reopen', async () => {
	const f = await fixture();
	try {
		f.failAfter('recipeCaptureApply');
		await expect(f.coordinator.exclusive((lease) => lease.input(null, (facts) => arm(f.core, facts)))).rejects.toThrow('lost acknowledgement');
		const original = await f.journal.read();
		expect(original?.capture.checkpoint.stamp.revision).toBe(1);
		await f.reopen();
		names.length = 0;
		await f.coordinator.exclusive((lease) => lease.recover());
		expect(names).toEqual(['recipeCaptureDelivery', 'recipeCaptureEffects']);
		expect(await f.journal.read()).toBeNull();
		expect(await f.history.once('recipeCaptureCheckpoint')).toEqual(original?.capture.checkpoint);
	} finally { f.close(); }
});

test('abort without a bag saves the marker before ack and Undo uses the same actual row', async () => {
	const f = await fixture();
	try {
		f.core.on_notification(NotificationSource.De1State, new Uint8Array([2, 0]), 0);
		await f.coordinator.exclusive((lease) => lease.input(null, (facts) => arm(f.core, facts)));
		const capture = abort(f.core);
		const captures: KeptCapture[] = [];
		await f.coordinator.exclusive((lease) => lease.drain({ ctx: { completedAt: 102_000 }, capture }, 18, (c) => { captures.push(c); }));
		const discarded = captures.find((c) => c.undo);
		expect(discarded?.capture?.rows).toEqual([]);
		expect(discarded?.undo?.proof).toEqual(f.library.recipeCaptureFacts().marker);
		const result = await f.coordinator.exclusive((lease) => lease.keepDiscard(discarded!.undo!, { monoMs: 2100, wallMs: 102_100 }, 18));
		expect(result.capture?.rows).toHaveLength(1);
		expect(JSON.parse(result.capture!.rows[0].row_json).record.samples).not.toHaveLength(0);
		expect(f.library.recipeCaptureFacts().marker).toEqual(discarded!.undo!.proof);
	} finally { f.close(); }
});

test('a physical head is taken only by the completion carrying its native identity', async () => {
	const f = await fixture();
	try {
		f.core.on_notification(NotificationSource.De1State, new Uint8Array([2, 0]), 0);
		await f.coordinator.exclusive((lease) => lease.input(null, (facts) => arm(f.core, facts)));
		const capture = abort(f.core);
		expect(capture).not.toBeNull();
		expect(f.core.recipe_pending_capture()).toBe(capture);
		const committed = vi.fn();
		await expect(f.coordinator.exclusive((lease) => lease.drain({ ctx: { completedAt: 102_000 }, capture: capture! + 1 }, 18, committed))).rejects.toThrow('no matching completion');
		expect(committed).not.toHaveBeenCalled();
		expect(f.core.recipe_pending_kind()).toBe('shot');
		expect(f.core.recipe_pending_capture()).toBe(capture);
	} finally { f.close(); }
});

test('postcommit ground ack failure leaves the journal and the stored marker survives a fresh library', async () => {
	const f = await fixture();
	try {
		f.core.on_notification(NotificationSource.De1State, new Uint8Array([2, 0]), 0);
		await f.coordinator.exclusive((lease) => lease.input(null, (facts) => arm(f.core, facts)));
		const capture = abort(f.core);
		f.failAfter('recipeCaptureAckGround');
		await expect(f.coordinator.exclusive((lease) => lease.drain({ ctx: { completedAt: 102_000 }, capture }, 18, () => {}))).rejects.toThrow('lost acknowledgement');
		const original = await f.journal.read();
		expect(original?.capture.aborted_ground).toBeTruthy();
		const marker = f.library.recipeCaptureFacts().marker;
		expect(marker?.stamp).toEqual(original?.capture.checkpoint.stamp);
		await f.reopen();
		const save = vi.spyOn(f.library, 'saveRecipeCaptureEffects');
		await f.coordinator.exclusive((lease) => lease.recover());
		expect(save).not.toHaveBeenCalled();
		expect(f.library.recipeCaptureFacts().marker).toEqual(marker);
		expect(await f.journal.read()).toBeNull();
	} finally { f.close(); }
});


test('a physical abort with a bag is debited only once, even after lost ground ack', async () => {
	const f = await fixture();
	try {
		await f.coordinator.ordinaryLibraryEffect(() => f.library.upsertBean({ ...blankBean('bean:example'), name: 'Example bag', bagSize: 40, remaining: 40 }));
		f.core.set_shot_selections(JSON.stringify({ bean: { beanId: 'bean:example', name: 'Example bag' } }));
		f.core.on_notification(NotificationSource.De1State, new Uint8Array([2, 0]), 0);
		await f.coordinator.exclusive((lease) => lease.input(null, (facts) => arm(f.core, facts)));
		f.core.set_cup_dose_reading(18, 1, 100_001);
		const capture = abort(f.core);
		f.failAfter('recipeCaptureAckGround');
		await expect(f.coordinator.exclusive((lease) => lease.drain({ ctx: { completedAt: 102_000 }, capture }, 18, () => {}))).rejects.toThrow('lost acknowledgement');
		expect(f.library.getBean('bean:example')?.remaining).toBe(22);
		await f.reopen();
		await f.coordinator.exclusive((lease) => lease.recover());
		expect(f.library.getBean('bean:example')?.remaining).toBe(22);
	} finally { f.close(); }
});

test('failed atomic library storage leaves the committed journal and no debit in memory', async () => {
	const f = await fixture();
	try {
		await f.coordinator.ordinaryLibraryEffect(() => f.library.upsertBean({ ...blankBean('bean:example'), name: 'Example bag', bagSize: 40, remaining: 40 }));
		f.core.set_shot_selections(JSON.stringify({ bean: { beanId: 'bean:example', name: 'Example bag' } }));
		f.core.on_notification(NotificationSource.De1State, new Uint8Array([2, 0]), 0);
		await f.coordinator.exclusive((lease) => lease.input(null, (facts) => arm(f.core, facts)));
		const capture = abort(f.core);
		const store = vi.spyOn(localStorage, 'setItem').mockImplementationOnce(() => { throw new Error('unavailable'); });
		await expect(f.coordinator.exclusive((lease) => lease.drain({ ctx: { completedAt: 102_000 }, capture }, 18, () => {}))).rejects.toThrow('Local recipe library save failed');
		store.mockRestore();
		expect(f.library.getBean('bean:example')?.remaining).toBe(40);
		expect(f.library.recipeCaptureFacts().marker).toBeNull();
		expect((await f.journal.read())?.capture.aborted_ground).toBeTruthy();
		await f.reopen();
		await f.coordinator.exclusive((lease) => lease.recover());
		expect(f.library.getBean('bean:example')?.remaining).toBe(22);
	} finally { f.close(); }
});


test('Ready resends only the persisted original delivery; Blocked preserves without input', async () => {
	const f = await fixture();
	try {
		f.failBefore('recipeCaptureApply');
		await expect(f.coordinator.exclusive((lease) => lease.input(null, (facts) => arm(f.core, facts)))).rejects.toThrow('lost request');
		const original = (await f.journal.read())!;
		await f.reopen();
		await f.coordinator.exclusive((lease) => lease.recover());
		expect(await f.history.once('recipeCaptureDelivery', original)).toEqual({ state: 'committed' });
		await f.journal.save({ ...original, atMs: original.atMs + 1 });
		const input = vi.fn();
		await expect(f.coordinator.exclusive((lease) => lease.input(null, input))).rejects.toThrow('original RPC identity');
		expect(input).not.toHaveBeenCalled();
		expect(await f.journal.read()).toEqual({ ...original, atMs: original.atMs + 1 });
	} finally { f.close(); }
});

test('stale Undo during a newer pull keeps only the original ordinary row and does not debit again', async () => {
	const f = await fixture();
	try {
		await f.coordinator.ordinaryLibraryEffect(() => f.library.upsertBean({ ...blankBean('bean:example'), name: 'Example bag', bagSize: 40, remaining: 40 }));
		f.core.set_shot_selections(JSON.stringify({ bean: { beanId: 'bean:example', name: 'Example bag' } }));
		f.core.on_notification(NotificationSource.De1State, new Uint8Array([2, 0]), 0);
		await f.coordinator.exclusive((lease) => lease.input(null, (facts) => arm(f.core, facts)));
		const capture = abort(f.core);
		const captures: KeptCapture[] = [];
		await f.coordinator.exclusive((lease) => lease.drain({ ctx: { completedAt: 102_000 }, capture }, 18, (c) => { captures.push(c); }));
		const discarded = captures.find((c) => c.undo)!;
		f.core.on_notification(NotificationSource.De1State, new Uint8Array([4, 5]), 3000);
		f.core.on_notification(NotificationSource.De1ShotSample, sample, 3250);
		const marker = f.library.recipeCaptureFacts().marker;
		const historyCapture = vi.spyOn(f.history, 'capture');
		const result = await f.coordinator.exclusive((lease) => lease.keepDiscard(discarded.undo!, { monoMs: 3500, wallMs: 103_500 }, 18));
		expect(result.capture).toBeNull();
		expect(result.ordinaryRowJson).toBeTruthy();
		expect(JSON.parse(result.ordinaryRowJson!).id).toBe(discarded.physical?.id);
		expect(JSON.parse(result.ordinaryRowJson!).run).toBeUndefined();
		expect(historyCapture).toHaveBeenCalledOnce();
		expect(f.library.getBean('bean:example')?.remaining).toBe(22);
		expect(f.library.recipeCaptureFacts().marker).toEqual(marker);
	} finally { f.close(); }
});

test('a fresh tab cannot bind its stale core to the current predecessor without restore', async () => {
	const f = await fixture();
	try {
		await f.coordinator.exclusive((lease) => lease.input(null, (facts) => arm(f.core, facts)));
		await f.reopen();
		const edit = vi.fn();
		await expect(f.coordinator.exclusive((lease) => lease.input(null, edit))).rejects.toThrow('restore before input');
		expect(edit).not.toHaveBeenCalled();
		const lease = await f.coordinator.exclusive(async (lease) => lease);
		expect(() => lease.recover()).toThrow('lease expired');
	} finally { f.close(); }
});


test('ordinary bean writers cannot alter the envelope during the local lease; only an acknowledged effect has a permit', async () => {
	const f = await fixture();
	try {
		await f.coordinator.ordinaryLibraryEffect(() => f.library.upsertBean({ ...blankBean('bean:example'), name: 'Example bag', bagSize: 40, remaining: 40 }));
		f.core.on_notification(NotificationSource.De1State, new Uint8Array([2, 0]), 0);
		await f.coordinator.exclusive(async (lease) => {
			expect(() => f.library.updateBean('bean:example', { remaining: 3 })).toThrow('Local recipe capture is committing');
			expect(() => lease.libraryEffect(() => f.library.updateBean('bean:example', { remaining: 3 }))).toThrow('No acknowledged');
			expect(f.library.getBean('bean:example')?.remaining).toBe(40);
			await lease.input(null, (facts) => arm(f.core, facts));
			const capture = abort(f.core);
			await lease.drain({ ctx: { completedAt: 102_000 }, capture }, 18, (c) => {
				expect(() => f.library.clearAll()).toThrow('Local recipe capture is committing');
				lease.libraryEffect(() => f.library.updateBean('bean:example', { name: 'Updated bag' }));
				c.undo?.free();
			});
		});
		expect(f.library.getBean('bean:example')?.name).toBe('Updated bag');
		expect(() => f.library.updateBean('bean:example', { remaining: 39 })).toThrow('admission required');
		await f.coordinator.ordinaryLibraryEffect(() => f.library.updateBean('bean:example', { remaining: 39 }));
		expect(f.library.getBean('bean:example')?.remaining).toBe(39);
	} finally { f.close(); }
});

test.each(['delivery', 'save'] as const)('a second coordinator retires and advances after lost %s acknowledgement; stale retry never republishes', async (boundary) => {
	const f = await fixture();
	const other = new CremaBridge();
	const coordinator = new RecipeCaptureCoordinator(other, f.history, new BeanLibraryStore(), f.journal, f.inbox);
	const persist = f.journal.save;
	const save = vi.spyOn(f.journal, 'save');
	try {
		if (boundary === 'delivery') f.failAfter('recipeCaptureApply');
		else {
			save.mockImplementationOnce(async (item) => { await persist(item); throw new Error('lost acknowledgement'); });
		}
		await expect(f.coordinator.exclusive((lease) => lease.input(null, (facts) => arm(f.core, facts)))).rejects.toThrow('lost acknowledgement');
		const original = (await f.journal.read())!;
		await coordinator.exclusive((lease) => lease.recover());
		expect(await f.journal.read()).toBeNull();
		await coordinator.exclusive(async (lease) => {
			await lease.resume(at, null);
			await lease.input(null, (facts) => ({ capture: JSON.parse(other.recipe_checkpoint_local_json(JSON.stringify({ facts, at }))), output: null }));
		});
		const advanced = await f.history.once<CaptureCommit['checkpoint']>('recipeCaptureCheckpoint');
		expect(advanced.stamp.revision).toBeGreaterThan(original.capture.checkpoint.stamp.revision);
		save.mockClear();
		await expect(f.coordinator.exclusive((lease) => lease.retry())).rejects.toThrow('reload');
		expect(save).not.toHaveBeenCalled();
		expect(await f.journal.read()).toBeNull();
		expect(await f.history.once('recipeCaptureCheckpoint')).toEqual(advanced);
	} finally { save.mockRestore(); coordinator.dispose(); other.free(); f.close(); }
});

test('initial save failure can retry the identical unstored item only at its original predecessor', async () => {
	const f = await fixture();
	const save = vi.spyOn(f.journal, 'save').mockRejectedValueOnce(new Error('save failed'));
	try {
		await expect(f.coordinator.exclusive((lease) => lease.input(null, (facts) => arm(f.core, facts)))).rejects.toThrow('save failed');
		const original = save.mock.calls[0][0];
		expect(await f.journal.read()).toBeNull();
		await f.coordinator.exclusive((lease) => lease.retry());
		expect(save.mock.calls).toEqual([[original], [original]]);
		expect(await f.history.once('recipeCaptureDelivery', original)).toEqual({ state: 'committed' });
		expect(await f.journal.read()).toBeNull();
	} finally { save.mockRestore(); f.close(); }
});

test.each(['predecessor', 'authority'] as const)('initial save failure cannot publish after %s changes', async (changed) => {
	const f = await fixture();
	const other = new CremaBridge();
	const coordinator = new RecipeCaptureCoordinator(other, f.history, new BeanLibraryStore(), f.journal, f.inbox);
	const save = vi.spyOn(f.journal, 'save').mockRejectedValueOnce(new Error('save failed'));
	try {
		await expect(f.coordinator.exclusive((lease) => lease.input(null, (facts) => arm(f.core, facts)))).rejects.toThrow('save failed');
		const original = save.mock.calls[0][0];
		if (changed === 'predecessor') await coordinator.exclusive((lease) => lease.input(null, (facts) => arm(other, facts)));
		else {
			await f.replaceAuthority();
			const authority = await f.history.once('recipeCaptureAuthority');
			expect(authority).not.toEqual(original.capture.checkpoint.stamp.authority);
		}
		const checkpoint = await f.history.once('recipeCaptureCheckpoint');
		save.mockClear();
		await expect(f.coordinator.exclusive((lease) => lease.retry())).rejects.toThrow('reload');
		expect(save).not.toHaveBeenCalled();
		expect(await f.journal.read()).toBeNull();
		expect(await f.history.once('recipeCaptureCheckpoint')).toEqual(checkpoint);
		const input = vi.fn();
		await expect(f.coordinator.exclusive((lease) => lease.input(null, input))).rejects.toThrow('not yet durable');
		expect(input).not.toHaveBeenCalled();
	} finally { save.mockRestore(); coordinator.dispose(); other.free(); f.close(); }
});

test('no-checkpoint resume after authority reset rejects a live attributed core', async () => {
	const f = await fixture();
	try {
		await f.coordinator.exclusive((lease) => lease.input(null, (facts) => arm(f.core, facts)));
		expect(f.core.recipe_attributed_active()).toBe(true);
		expect(f.core.recipe_pending_kind()).toBeFalsy();
		await f.replaceAuthority();
		expect(await f.history.once('recipeCaptureCheckpoint')).toBeNull();
		await expect(f.coordinator.exclusive((lease) => lease.resume(at, null))).rejects.toThrow('fresh local session');
		const input = vi.fn();
		await expect(f.coordinator.exclusive((lease) => lease.input(null, input))).rejects.toThrow('Pending local recipe handoff');
		expect(input).not.toHaveBeenCalled();
		expect(await f.journal.read()).toBeNull();
	} finally { f.close(); }
});

test('ordinary Undo row awaits outside the exclusive lease; fresh admission preserves a newer ground marker and bag weight', async () => {
	const f = await fixture();
	const other = new CremaBridge();
	const otherLibrary = new BeanLibraryStore();
	const coordinator = new RecipeCaptureCoordinator(other, f.history, otherLibrary, f.journal, f.inbox);
	const write = f.history.capture;
	let release: () => void = () => {};
	const waiting = new Promise<void>((resolve) => { release = resolve; });
	let ready: () => void = () => {};
	const rowSaved = new Promise<void>((resolve) => { ready = resolve; });
	const capture = vi.spyOn(f.history, 'capture').mockImplementationOnce(async (row) => {
		const result = await write(row);
		ready();
		await waiting;
		return result;
	});
	let kept: Promise<unknown> | undefined;
	try {
		await f.coordinator.ordinaryLibraryEffect(() => f.library.upsertBean({ ...blankBean('bean:example'), name: 'Example bag', bagSize: 40, remaining: 40 }));
		f.core.set_shot_selections(JSON.stringify({ bean: { beanId: 'bean:example', name: 'Example bag' } }));
		f.core.on_notification(NotificationSource.De1State, new Uint8Array([2, 0]), 0);
		await f.coordinator.exclusive((lease) => lease.input(null, (facts) => arm(f.core, facts)));
		const capture = abort(f.core);
		const captures: KeptCapture[] = [];
		await f.coordinator.exclusive((lease) => lease.drain({ ctx: { completedAt: 102_000 }, capture }, 18, (c) => { captures.push(c); }));
		const discarded = captures.find((c) => c.undo)!;
		f.core.on_notification(NotificationSource.De1State, new Uint8Array([4, 5]), 3000);
		f.core.on_notification(NotificationSource.De1ShotSample, sample, 3250);
		kept = f.coordinator.exclusive((lease) => lease.keepDiscard(discarded.undo!, { monoMs: 3500, wallMs: 103_500 }, 18));
		await rowSaved;
		await vi.waitFor(async () => expect((await navigator.locks.query()).held?.some((l) => l.name === RECIPE_CAPTURE_LOCK)).toBe(false));
		const premature = vi.fn();
		await expect(f.coordinator.ordinaryLibraryEffect(premature)).rejects.toThrow('awaiting acknowledgement');
		expect(premature).not.toHaveBeenCalled();
		// Another attributed tab advances while the first tab waits for its
		// ordinary row reply (and could still be awaiting row adoption).
		await coordinator.exclusive(async (lease) => {
			other.on_notification(NotificationSource.De1State, new Uint8Array([2, 0]), 0);
			await lease.resume(at, null);
			other.set_shot_selections(JSON.stringify({ bean: { beanId: 'bean:example', name: 'Example bag' } }));
			const capture = abort(other);
			await lease.drain({ ctx: { completedAt: 104_000 }, capture }, 18, (c) => c.undo?.free());
		});
		const newer = otherLibrary.recipeCaptureFacts();
		expect(newer.bags[0].weight.remaining).toBe(4);
		expect(newer.marker).not.toEqual(discarded.undo!.proof);
		// No StorageEvent delivery to the waiting tab is needed for correctness.
		expect(f.library.getBean('bean:example')?.remaining).toBe(22);
		release();
		await kept;
		await f.coordinator.ordinaryLibraryEffect(() => {
			const bag = f.library.getBean('bean:example')!;
			expect(bag.remaining).toBe(4);
			// Same whole-envelope write used by autoSaveGrind, but no new debit.
			f.library.storeBagFromCore({ ...bag, name: 'Undo saved grind' });
		});
		expect(f.library.recipeCaptureFacts()).toEqual(newer);
		expect(f.library.getBean('bean:example')?.name).toBe('Undo saved grind');
	} finally { release(); await kept?.catch(() => {}); capture.mockRestore(); coordinator.dispose(); other.free(); f.close(); }
});

test('a refused exclusive lease and a pending journal leave attributed ordinary library edits unadmitted', async () => {
	const f = await fixture();
	try {
		await f.coordinator.ordinaryLibraryEffect(() => f.library.upsertBean({ ...blankBean('bean:example'), name: 'Example bag', bagSize: 40, remaining: 40 }));
		f.failBefore('recipeCaptureApply');
		await expect(f.coordinator.exclusive((lease) => lease.input(null, (facts) => arm(f.core, facts)))).rejects.toThrow('lost request');
		const original = await f.journal.read();
		await navigator.locks.request(RECIPE_CAPTURE_LOCK, { mode: 'exclusive' }, async () => {
			await expect(f.coordinator.exclusive((lease) => lease.recover())).rejects.toThrow('Another local writer');
			expect(() => f.library.updateBean('bean:example', { remaining: 1 })).toThrow('admission required');
			await expect(f.coordinator.ordinaryLibraryEffect(() => f.library.updateBean('bean:example', { remaining: 1 }))).rejects.toThrow('Another tab');
		});
		await expect(f.coordinator.ordinaryLibraryEffect(() => f.library.updateBean('bean:example', { remaining: 1 }))).rejects.toThrow('must be recovered');
		expect(() => f.library.clearAll()).toThrow('admission required');
		expect(f.library.getBean('bean:example')?.remaining).toBe(40);
		expect(await f.journal.read()).toEqual(original);
	} finally { f.close(); }
});

/** One claimless pull; `frame` tells the shots apart. */
function pull(core: CremaBridge, at: number, frame: number): number | null {
	core.on_notification(NotificationSource.De1State, new Uint8Array([4, 5]), at);
	const marked = sample.slice();
	marked[17] = frame;
	core.on_notification(NotificationSource.De1ShotSample, marked, at + 250);
	return completion(core.on_notification(NotificationSource.De1State, new Uint8Array([2, 0]), at + 12_000));
}
const recordContent = { duration: 12_000, disposition: 'Record' as const };

/** A taken-in entry's kind and native identity, in inbox order. */
async function inboxed(f: Awaited<ReturnType<typeof fixture>>): Promise<[string, number | null][]> {
	return (await f.inbox.entries()).map((e) => { const core = JSON.parse(e.core) as { kind: string; captureId?: number }; return [core.kind, core.captureId ?? null]; });
}

/** A's cut fails; B and C complete behind it. Every completion is taken in
 * from the core, and none is delivered until retry (or reload). */
async function blockedBehindA(f: Awaited<ReturnType<typeof fixture>>, keep: (k: KeptCapture) => void) {
	await f.coordinator.ordinaryLibraryEffect(() => f.library.upsertBean({ ...blankBean('bean:example'), name: 'Example bag', bagSize: 60, remaining: 60 }));
	f.core.set_shot_selections(JSON.stringify({ bean: { beanId: 'bean:example', name: 'Example bag' } }));
	f.core.on_notification(NotificationSource.De1State, new Uint8Array([2, 0]), 0);
	f.core.recipe_set_local_capture(true);
	expect(f.core.recipe_attributed_active()).toBe(false);
	f.core.set_cup_dose_reading(18, 1, 100_001);
	const a = pull(f.core, 1_000, 3);
	expect(a, 'a claimless completion with nothing queued still names its own head').not.toBeNull();
	await expect(f.coordinator.exclusive((lease) => lease.drain({ ctx: { completedAt: 113_000 }, capture: a, content: recordContent }, 18, keep))).rejects.toThrow('save failed');
	expect(await f.journal.read()).toBeNull();
	expect(await inboxed(f), 'A is durable before its cut').toEqual([['unowned', a]]);
	// B and C complete while A waits: each queues natively with its own
	// identity, so C never replaces B in the ordinary slot.
	f.core.set_cup_dose_reading(18, 20_001, 120_001);
	const b = pull(f.core, 20_000, 4);
	f.core.set_cup_dose_reading(18, 40_001, 140_001);
	const c = pull(f.core, 40_000, 5);
	expect(new Set([a, b, c]).size).toBe(3);
	await f.coordinator.exclusive((lease) => lease.drain([
		{ ctx: { completedAt: 132_000 }, capture: b, content: recordContent },
		{ ctx: { completedAt: 152_000 }, capture: c, content: recordContent }
	], 18, keep));
	expect(f.core.recipe_pending_kind(), 'the blocked consumer still takes every completion in').toBeUndefined();
	expect(await inboxed(f)).toEqual([['unowned', a], ['unowned', b], ['unowned', c]]);
	// Nothing runs past them but their delivery.
	const input = vi.fn();
	await expect(f.coordinator.exclusive((lease) => lease.input(null, input))).rejects.toThrow('Pending local recipe handoff');
	expect(input).not.toHaveBeenCalled();
	return [a, b, c];
}

function expectAllPersisted(f: Awaited<ReturnType<typeof fixture>>, ids: string[]) {
	expect(new Set(ids).size).toBe(3);
	const rows = f.rows(ids);
	expect(rows).toHaveLength(3);
	expect(rows.map((r) => (JSON.parse(r.rowJson) as { record: { samples: { sample: { frameNumber: number } }[] } }).record.samples[0].sample.frameNumber).sort()).toEqual([3, 4, 5]);
	expect(rows.map((r) => JSON.parse(r.rowJson).bagDebit)).toEqual([18, 18, 18]);
}

test('shots completing while the consumer is blocked on a failed cut keep their own identities and all persist', async () => {
	const f = await fixture();
	const save = vi.spyOn(f.journal, 'save').mockRejectedValueOnce(new Error('save failed'));
	try {
		const kept: KeptCapture[] = [];
		const [a, b, c] = await blockedBehindA(f, (k) => { kept.push(k); });
		expect(kept).toEqual([]);
		await f.coordinator.exclusive((lease) => lease.retry());
		await f.coordinator.exclusive((lease) => lease.drain(null, 18, (k) => { kept.push(k); }));
		const envelopes = save.mock.calls.map(([item]) => item);
		expect(envelopes).toHaveLength(4);
		expect(envelopes[1].tab, 'A is cut again from its own entry').toBe(envelopes[0].tab);
		expect(envelopes.every(isUnownedItem)).toBe(true);
		expect(kept.map((k) => k.completion)).toEqual([a, b, c]);
		expect(kept.map((k) => k.content)).toEqual([recordContent, recordContent, recordContent]);
		expectAllPersisted(f, kept.map((k) => String(JSON.parse(k.unowned!.rowJson!).id)));
		expect(f.library.getBean('bean:example')?.remaining).toBe(6);
		expect(await f.journal.read()).toBeNull();
		expect(await f.inbox.entries()).toEqual([]);
	} finally { save.mockRestore(); f.close(); }
});

test('a Start asks for no lease, and is refused while a capture waits to be saved (X62)', async () => {
	const f = await fixture();
	const save = vi.spyOn(f.journal, 'save').mockRejectedValueOnce(new Error('save failed'));
	const start = { runId: 'run:example', stepId: 's_shot0001', action: 'startMachine' } as unknown as Parameters<RecipeCaptureCoordinator['startMachine']>[1];
	try {
		// Nothing waits: no run, so the core's own refusal, with no lease asked for.
		expect(f.coordinator.startMachine(at, start)).toHaveProperty('refused');
		await blockedBehindA(f, () => {});
		expect(f.coordinator.blocked).toBe(true);
		// The shot couldn't be kept: refused before the core is asked.
		expect(() => f.coordinator.startMachine(at, start)).toThrow('Recipe capture is waiting to be saved');
		await f.coordinator.exclusive((lease) => lease.retry());
		await f.coordinator.exclusive((lease) => lease.drain(null, 18, () => {}));
		expect(f.coordinator.blocked).toBe(false);
		expect(f.coordinator.startMachine(at, start)).toHaveProperty('refused');
	} finally { save.mockRestore(); f.close(); }
});

test('a Start is refused while the core still holds a completion this page hasn\'t stored (X62)', async () => {
	const f = await fixture();
	const start = { runId: 'run:example', stepId: 's_shot0001', action: 'startMachine' } as unknown as Parameters<RecipeCaptureCoordinator['startMachine']>[1];
	try {
		await f.coordinator.ordinaryLibraryEffect(() => f.library.upsertBean({ ...blankBean('bean:example'), name: 'Example bag', bagSize: 60, remaining: 60 }));
		f.core.set_shot_selections(JSON.stringify({ bean: { beanId: 'bean:example', name: 'Example bag' } }));
		f.core.on_notification(NotificationSource.De1State, new Uint8Array([2, 0]), 0);
		f.core.recipe_set_local_capture(true);
		f.core.set_cup_dose_reading(18, 1, 100_001);
		// A shot ends and its intake hasn't run (its read refused, say): the
		// shell's own flags are clear, the core still holds it.
		const a = pull(f.core, 1_000, 3);
		expect(f.core.recipe_pending_kind()).toBeTruthy();
		expect(f.coordinator.blocked || f.coordinator.halted).toBe(false);
		expect(f.coordinator.startMachine(at, start)).toEqual({ refused: STILL_SAVING });
		await f.coordinator.exclusive((lease) => lease.drain({ ctx: { completedAt: 113_000 }, capture: a, content: recordContent }, 18, () => {}));
		expect(f.core.recipe_pending_kind()).toBeUndefined();
		// Stored: the Start reaches the core again (no run here: its refusal).
		expect(f.coordinator.startMachine(at, start)).not.toEqual({ refused: STILL_SAVING });
	} finally { f.close(); }
});

test('shots queued behind a blocked consumer survive a process kill', async () => {
	const f = await fixture();
	const save = vi.spyOn(f.journal, 'save').mockRejectedValueOnce(new Error('save failed'));
	try {
		await blockedBehindA(f, () => {});
		const stored = (await f.inbox.entries()).map((e) => String((JSON.parse(e.core) as { shot: { id: string } }).shot.id));
		// Kill before any retry: the core, its contexts and every retained
		// head are gone; only the history file, the journal and the inbox remain.
		await f.reopen();
		await f.coordinator.exclusive((lease) => lease.resume(at, null));
		expectAllPersisted(f, stored);
		expect(f.library.getBean('bean:example')?.remaining).toBe(6);
		expect(await f.journal.read()).toBeNull();
		expect(await f.inbox.entries()).toEqual([]);
	} finally { save.mockRestore(); f.close(); }
});

test('a lost core acknowledgement stores the completion once and debits it once', async () => {
	const f = await fixture();
	const ack = vi.spyOn(f.core, 'recipe_ack_entry_json').mockImplementationOnce(() => { throw new Error('lost acknowledgement'); });
	try {
		await f.coordinator.ordinaryLibraryEffect(() => f.library.upsertBean({ ...blankBean('bean:example'), name: 'Example bag', bagSize: 60, remaining: 60 }));
		f.core.set_shot_selections(JSON.stringify({ bean: { beanId: 'bean:example', name: 'Example bag' } }));
		f.core.on_notification(NotificationSource.De1State, new Uint8Array([2, 0]), 0);
		f.core.recipe_set_local_capture(true);
		f.core.set_cup_dose_reading(18, 1, 100_001);
		const a = pull(f.core, 1_000, 3);
		const kept: KeptCapture[] = [];
		const completion = { ctx: { completedAt: 113_000 }, capture: a, content: recordContent };
		await expect(f.coordinator.exclusive((lease) => lease.drain(completion, 18, (k) => { kept.push(k); }))).rejects.toThrow('lost acknowledgement');
		expect(f.core.recipe_pending_capture(), 'the core still holds it').toBe(a);
		expect(await inboxed(f)).toEqual([['unowned', a]]);
		// Filed under the head's native id, and not delivered while the core
		// still holds that head (#1040 review 6).
		const [stored] = await f.inbox.entries();
		expect(stored.id).toBe(f.core.recipe_pending_head_id());
		expect(kept).toEqual([]);
		// Intake again: storing the same head is a no-op, and only then is it
		// acknowledged. Its delivery fails, so the inbox shows one entry.
		const save = vi.spyOn(f.journal, 'save').mockRejectedValueOnce(new Error('save failed'));
		await expect(f.coordinator.exclusive((lease) => lease.drain(null, 18, (k) => { kept.push(k); }))).rejects.toThrow('save failed');
		save.mockRestore();
		expect(f.core.recipe_pending_kind()).toBeUndefined();
		expect((await f.inbox.entries()).map((e) => e.id)).toEqual([stored.id]);
		await f.coordinator.exclusive((lease) => lease.retry());
		await f.coordinator.exclusive((lease) => lease.drain(null, 18, (k) => { kept.push(k); }));
		expect(f.core.recipe_pending_kind()).toBeUndefined();
		expect(kept.map((k) => k.completion)).toEqual([a]);
		expect(f.library.getBean('bean:example')?.remaining).toBe(42);
		expect(await f.inbox.entries()).toEqual([]);
	} finally { ack.mockRestore(); f.close(); }
});

test('each queued completion keeps the fallback dose frozen at its own completion', async () => {
	const f = await fixture();
	try {
		await f.coordinator.ordinaryLibraryEffect(() => f.library.upsertBean({ ...blankBean('bean:example'), name: 'Example bag', bagSize: 60, remaining: 60 }));
		f.core.set_shot_selections(JSON.stringify({ bean: { beanId: 'bean:example', name: 'Example bag' } }));
		f.core.on_notification(NotificationSource.De1State, new Uint8Array([2, 0]), 0);
		f.core.recipe_set_local_capture(true);
		const a = pull(f.core, 1_000, 3);
		const b = pull(f.core, 20_000, 4);
		const kept: KeptCapture[] = [];
		await f.coordinator.exclusive((lease) => lease.drain([
			{ ctx: { completedAt: 113_000 }, capture: a, content: recordContent, fallbackDoseG: 16 },
			{ ctx: { completedAt: 132_000 }, capture: b, content: recordContent, fallbackDoseG: 20 }
		], 18, (k) => { kept.push(k); }));
		expect(kept.map((k) => JSON.parse(k.unowned!.rowJson!).bagDebit)).toEqual([16, 20]);
		expect(f.library.getBean('bean:example')?.remaining).toBe(24);
	} finally { f.close(); }
});

test('an unowned shot during an attributed recipe is followed by its own session checkpoint', async () => {
	const f = await fixture();
	try {
		f.core.on_notification(NotificationSource.De1State, new Uint8Array([2, 0]), 0);
		await f.coordinator.exclusive((lease) => lease.input(null, (facts) => arm(f.core, facts)));
		const before = await f.history.once<CaptureCommit['checkpoint']>('recipeCaptureCheckpoint');
		expect(f.core.recipe_attributed_active()).toBe(true);
		// A pull already flowing at a reconnect: no step claims it.
		f.core.on_notification(NotificationSource.De1State, new Uint8Array([4, 5]), 1_000);
		f.core.reset();
		f.core.set_cup_dose_reading(17, 1_501, 101_501);
		const unowned = pull(f.core, 2_000, 4);
		const kept: KeptCapture[] = [];
		await f.coordinator.exclusive((lease) => lease.drain({ ctx: { completedAt: 132_000 }, capture: unowned, content: recordContent }, 18, (k) => { kept.push(k); }));
		expect(kept.map((k) => [k.unowned ? 'unowned' : 'session', k.completion])).toEqual([['unowned', unowned], ['session', null]]);
		const after = await f.history.once<CaptureCommit['checkpoint']>('recipeCaptureCheckpoint');
		expect(after.stamp.revision).toBeGreaterThan(before.stamp.revision);
		expect(after.sessionJson).not.toEqual(before.sessionJson);
	} finally { f.close(); }
});

/** An attributed run's unowned shot, completed and not yet taken in: the
 * core holds it and its sealed checkpoint behind it. */
async function unownedUnderRun(f: Awaited<ReturnType<typeof fixture>>) {
	f.core.on_notification(NotificationSource.De1State, new Uint8Array([2, 0]), 0);
	await f.coordinator.exclusive((lease) => lease.input(null, (facts) => arm(f.core, facts)));
	const before = await f.history.once<CaptureCommit['checkpoint']>('recipeCaptureCheckpoint');
	f.core.on_notification(NotificationSource.De1State, new Uint8Array([4, 5]), 1_000);
	f.core.reset();
	f.core.set_cup_dose_reading(17, 1_501, 101_501);
	const unowned = pull(f.core, 2_000, 4);
	expect(f.core.recipe_pending_head_id()).toMatch(/^shot:/);
	return { before, unowned, completion: { ctx: { completedAt: 132_000 }, capture: unowned, content: recordContent } };
}

/** #1047 R4: an unowned shot and the checkpoint behind it are stored in one
 * inbox write and released together. A write that never lands keeps
 * neither, and both still wait in the core for the next turn. */
test('an unowned shot and its checkpoint are stored in one write, or neither', async () => {
	const f = await fixture();
	try {
		const { before, unowned, completion } = await unownedUnderRun(f);
		f.failInboxWrite();
		const kept: KeptCapture[] = [];
		await expect(f.coordinator.exclusive((lease) => lease.drain(completion, 18, (k) => { kept.push(k); }))).rejects.toThrow('inbox write failed');
		expect(await f.inbox.entries(), 'neither stored').toEqual([]);
		expect(f.core.recipe_pending_capture(), 'both wait in the core').toBe(unowned);
		expect(f.core.recipe_head_companion_json()).not.toBe('null');
		expect(kept).toEqual([]);
		await f.coordinator.exclusive((lease) => lease.drain(null, 18, (k) => { kept.push(k); }));
		expect(kept.map((k) => [k.unowned ? 'unowned' : 'session', k.completion])).toEqual([['unowned', unowned], ['session', null]]);
		const after = await f.history.once<CaptureCommit['checkpoint']>('recipeCaptureCheckpoint');
		expect(after.sessionJson).not.toEqual(before.sessionJson);
		expect(f.core.recipe_pending_kind()).toBeUndefined();
		expect(await f.inbox.entries()).toEqual([]);
	} finally { f.close(); }
});

/** #1047 R4: killed after the pair's write and before the core let it go,
 * the inbox holds both, and recovery delivers both. */
test('an unowned shot and its checkpoint both survive a kill after their write', async () => {
	const f = await fixture();
	const ack = vi.spyOn(f.core, 'recipe_ack_pair_json').mockImplementationOnce(() => { throw new Error('killed'); });
	try {
		const { before, completion } = await unownedUnderRun(f);
		await expect(f.coordinator.exclusive((lease) => lease.drain(completion, 18, () => {}))).rejects.toThrow('killed');
		const stored = await inboxed(f);
		expect(stored.map(([kind]) => kind)).toEqual(['unowned', 'session']);
		const shot = (await f.inbox.entries())[0].id;
		await f.reopen();
		await f.coordinator.exclusive((lease) => lease.resume(at, null));
		expect(f.rows([shot])).toHaveLength(1);
		const after = await f.history.once<CaptureCommit['checkpoint']>('recipeCaptureCheckpoint');
		expect(after.stamp.revision).toBeGreaterThan(before.stamp.revision);
		expect(after.sessionJson).not.toEqual(before.sessionJson);
		expect(await f.inbox.entries()).toEqual([]);
		expect(await f.journal.read()).toBeNull();
	} finally { ack.mockRestore(); f.close(); }
});

/** #1047 R1: this coordinator's own committed capture whose library save
 * failed moves the checkpoint; that advance is its own, so the next
 * completion is still taken in, and a reload lands both. */
test('a failed library save doesn\'t refuse the next completion, and both survive a reload', async () => {
	const f = await fixture();
	try {
		await f.coordinator.ordinaryLibraryEffect(() => f.library.upsertBean({ ...blankBean('bean:example'), name: 'Example bag', bagSize: 40, remaining: 40 }));
		f.core.set_shot_selections(JSON.stringify({ bean: { beanId: 'bean:example', name: 'Example bag' } }));
		f.core.on_notification(NotificationSource.De1State, new Uint8Array([2, 0]), 0);
		await f.coordinator.exclusive((lease) => lease.input(null, (facts) => arm(f.core, facts)));
		const before = await f.history.once<CaptureCommit['checkpoint']>('recipeCaptureCheckpoint');
		const first = abort(f.core);
		const store = vi.spyOn(localStorage, 'setItem').mockImplementationOnce(() => { throw new Error('unavailable'); });
		await expect(f.coordinator.exclusive((lease) => lease.drain({ ctx: { completedAt: 102_000 }, capture: first }, 18, () => {}))).rejects.toThrow('Local recipe library save failed');
		store.mockRestore();
		const advanced = await f.history.once<CaptureCommit['checkpoint']>('recipeCaptureCheckpoint');
		expect(advanced.stamp.revision, 'its own capture moved the checkpoint').toBeGreaterThan(before.stamp.revision);
		const journaled = await f.journal.read();
		expect(journaled?.capture.aborted_ground).toBeTruthy();
		const second = pull(f.core, 20_000, 4);
		expect(second).not.toBeNull();
		await f.coordinator.exclusive((lease) => lease.drain({ ctx: { completedAt: 132_000 }, capture: second, content: recordContent }, 18, () => {}));
		expect(f.coordinator.halted).toBe(false);
		expect(f.core.recipe_pending_capture(), 'taken in').toBeUndefined();
		const shots = (await f.inbox.entries()).filter((e) => (JSON.parse(e.core) as { kind: string }).kind !== 'session').map((e) => e.id);
		expect(shots).toHaveLength(1);
		await f.reopen();
		await f.coordinator.exclusive((lease) => lease.resume(at, null));
		expect(f.library.getBean('bean:example')?.remaining, 'the first capture\'s debit').toBeLessThan(40);
		expect(f.rows(shots), 'the second completion').toHaveLength(1);
		expect(await f.journal.read()).toBeNull();
		expect(await f.inbox.entries()).toEqual([]);
	} finally { f.close(); }
});

/** #1040 review 3: a full inbox refuses the next head, which waits in the
 * core. The retry delivers first, then takes the head that waited, until
 * neither moves. */
test('a full inbox delivers first and then takes the head that waited', async () => {
	const f = await fixture(1);
	const save = vi.spyOn(f.journal, 'save').mockRejectedValueOnce(new Error('save failed'));
	try {
		await f.coordinator.ordinaryLibraryEffect(() => f.library.upsertBean({ ...blankBean('bean:example'), name: 'Example bag', bagSize: 60, remaining: 60 }));
		f.core.set_shot_selections(JSON.stringify({ bean: { beanId: 'bean:example', name: 'Example bag' } }));
		f.core.on_notification(NotificationSource.De1State, new Uint8Array([2, 0]), 0);
		f.core.recipe_set_local_capture(true);
		f.core.set_cup_dose_reading(18, 1, 100_001);
		const kept: KeptCapture[] = [];
		const a = pull(f.core, 1_000, 3);
		await expect(f.coordinator.exclusive((lease) => lease.drain({ ctx: { completedAt: 113_000 }, capture: a, content: recordContent }, 18, (k) => { kept.push(k); }))).rejects.toThrow('save failed');
		f.core.set_cup_dose_reading(18, 20_001, 120_001);
		const b = pull(f.core, 20_000, 4);
		await expect(f.coordinator.exclusive((lease) => lease.drain({ ctx: { completedAt: 132_000 }, capture: b, content: recordContent }, 18, (k) => { kept.push(k); }))).rejects.toThrow('full');
		expect(f.core.recipe_pending_capture(), 'the full inbox leaves it in the core').toBe(b);
		expect(await inboxed(f)).toEqual([['unowned', a]]);
		await f.coordinator.exclusive((lease) => lease.retry());
		await f.coordinator.exclusive((lease) => lease.drain(null, 18, (k) => { kept.push(k); }));
		expect(kept.map((k) => k.completion)).toEqual([a, b]);
		expect(f.core.recipe_pending_kind()).toBeUndefined();
		expect(await f.inbox.entries()).toEqual([]);
		expect(f.library.getBean('bean:example')?.remaining).toBe(24);
	} finally { save.mockRestore(); f.close(); }
});

/** #1040 review 2: an inbox-only backlog fences ordinary writers, as a
 * journal does: one predicate. */
test('an inbox-only backlog fences ordinary library writers', async () => {
	const f = await fixture();
	const save = vi.spyOn(f.journal, 'save').mockRejectedValueOnce(new Error('save failed'));
	try {
		await f.coordinator.ordinaryLibraryEffect(() => f.library.upsertBean({ ...blankBean('bean:example'), name: 'Example bag', bagSize: 40, remaining: 40 }));
		f.core.set_shot_selections(JSON.stringify({ bean: { beanId: 'bean:example', name: 'Example bag' } }));
		f.core.on_notification(NotificationSource.De1State, new Uint8Array([2, 0]), 0);
		f.core.recipe_set_local_capture(true);
		const a = pull(f.core, 1_000, 3);
		await expect(f.coordinator.exclusive((lease) => lease.drain({ ctx: { completedAt: 113_000 }, capture: a, content: recordContent }, 18, () => {}))).rejects.toThrow('save failed');
		expect(await f.journal.read()).toBeNull();
		expect(await inboxed(f)).toEqual([['unowned', a]]);
		const edit = vi.fn();
		await expect(f.coordinator.ordinaryLibraryEffect(edit)).rejects.toThrow('must be recovered');
		expect(edit).not.toHaveBeenCalled();
		expect(await recipeBacklog(f.journal.read, f.inbox.entries)).toBe(true);
		await f.coordinator.exclusive((lease) => lease.retry());
		await f.coordinator.exclusive((lease) => lease.drain(null, 18, () => {}));
		expect(await recipeBacklog(f.journal.read, f.inbox.entries)).toBe(false);
		await f.coordinator.ordinaryLibraryEffect(edit);
		expect(edit).toHaveBeenCalledOnce();
	} finally { save.mockRestore(); f.close(); }
});

/** #1040 review 5: a core whose run another coordinator has moved on is
 * stale; its completion is refused before it is stored or acknowledged. */
test('a stale core\'s completion is refused at intake', async () => {
	const f = await fixture();
	const other = new CremaBridge();
	const coordinator = new RecipeCaptureCoordinator(other, f.history, new BeanLibraryStore(), f.journal, f.inbox);
	try {
		f.core.on_notification(NotificationSource.De1State, new Uint8Array([2, 0]), 0);
		await f.coordinator.exclusive((lease) => lease.input(null, (facts) => arm(f.core, facts)));
		// Another tab restores the run and moves its checkpoint on.
		other.on_notification(NotificationSource.De1State, new Uint8Array([2, 0]), 0);
		await coordinator.exclusive(async (lease) => {
			await lease.resume(at, null);
			await lease.input(null, (facts) => ({ capture: JSON.parse(other.recipe_checkpoint_local_json(JSON.stringify({ facts, at }))), output: null }));
		});
		const advanced = await f.history.once<CaptureCommit['checkpoint']>('recipeCaptureCheckpoint');
		// This tab's stale core completes a shot.
		const capture = abort(f.core);
		expect(capture).not.toBeNull();
		const kept: KeptCapture[] = [];
		await expect(f.coordinator.exclusive((lease) => lease.drain({ ctx: { completedAt: 102_000 }, capture }, 18, (k) => { kept.push(k); }))).rejects.toThrow('checkpoint changed');
		expect(f.core.recipe_pending_capture(), 'not acknowledged').toBe(capture);
		expect(await f.inbox.entries(), 'not stored').toEqual([]);
		expect(kept).toEqual([]);
		expect(await f.history.once('recipeCaptureCheckpoint')).toEqual(advanced);
		await expect(f.coordinator.exclusive((lease) => lease.drain(null, 18, () => {}))).rejects.toThrow('Pending local recipe handoff');
		// Its page stops recipe input and saves the shot without the recipe
		// (#1187), while the other tab holds its idle admission.
		expect(await coordinator.holdWhileIdle()).toBe(true);
		const saved: Record<string, unknown>[] = [];
		await f.coordinator.saveStopped(() => ({ ctx: { completedAt: 102_000 }, capture }), (_, shot) => {
			f.library.upsertBean({ ...blankBean('bean:example'), name: 'Written under the same admission', bagSize: 40, remaining: 40 });
			saved.push(shot);
		});
		expect(saved).toHaveLength(1);
		expect(saved[0].id).toBeTruthy();
		expect(saved[0].run).toBeUndefined();
		expect(f.core.recipe_pending_kind() ?? null).toBeNull();
		expect(await f.inbox.entries()).toEqual([]);
		expect(await f.history.once('recipeCaptureCheckpoint'), 'the other tab\'s run goes on').toEqual(advanced);
	} finally { coordinator.dispose(); other.free(); f.close(); }
});

/** #1187: a shot that ends while an earlier capture is still undelivered. */
test('a stopped page\'s shots wait behind an undelivered capture, and land plain at the next start', async () => {
	const f = await fixture();
	try {
		await f.coordinator.ordinaryLibraryEffect(() => f.library.upsertBean({ ...blankBean('bean:example'), name: 'Example bag', bagSize: 40, remaining: 40 }));
		f.core.set_shot_selections(JSON.stringify({ bean: { beanId: 'bean:example', name: 'Example bag' } }));
		f.core.recipe_set_local_capture(true);
		f.core.on_notification(NotificationSource.De1State, new Uint8Array([2, 0]), 0);
		await f.coordinator.exclusive((lease) => lease.input(null, (facts) => arm(f.core, facts)));
		expect(await f.coordinator.holdWhileIdle()).toBe(true);
		f.failAfter('recipeCaptureApply');
		await expect(checkpoint(f, 500)).rejects.toThrow('lost acknowledgement');
		const captures = [pull(f.core, 1_000, 3), pull(f.core, 21_000, 4)];
		const save = vi.fn();
		await f.coordinator.saveStopped((capture) => ({ ctx: { completedAt: 113_000 }, capture, content: recordContent, fallbackDoseG: 18 }), save);
		expect(captures).not.toContain(null);
		expect(save).not.toHaveBeenCalled();
		const waiting = await f.inbox.entries();
		expect(waiting).toMatchObject([{ plain: true }, { plain: true }]);
		const ids = waiting.map((e) => { const core = JSON.parse(e.core) as { shot?: { id: string }; capture?: { shot: { id: string } } }; return (core.shot ?? core.capture!.shot).id; });
		await f.reopen();
		await f.coordinator.exclusive((lease) => lease.resume(at, null));
		const rows = f.rows(ids).map((r) => JSON.parse(r.rowJson) as Record<string, unknown>);
		expect(rows.map((r) => r.run)).toEqual([undefined, undefined]);
		expect(f.library.getBean('bean:example')?.remaining).toBe(4);
		expect(await f.inbox.entries()).toEqual([]);
	} finally { f.close(); }
});

/** #1187: a refused close with an espresso and a hand brew from one bag. */
test.each(['before', 'after'] as const)('a refused close keeps its espresso and its hand brew, each debited once, through a kill %s each row', async (when) => {
	const f = await fixture();
	const said = vi.spyOn(console, 'error').mockImplementation(() => {});
	const row = (id: string, bagDebit: number, brewMethod?: string) => ({ heavy: null, pulled: false, row_json: JSON.stringify({ formatVersion: 1, id, completedAt: 100_500, bagDebit, brewMethod,
		bean: { beanId: 'bean:example', name: 'Example bag' }, run: { runId: 'run:example', stepId: 's_shot0001', stepNo: 1, stepCount: 1 }, record: { duration: 1000, samples: [] } }) });
	const plan = (rowId: string, before: number, remaining: number) => ({ rowId, bag: { beanId: 'bean:example', weight: { remaining: before, bagSize: 40 } },
		debit: { remaining, bagDebit: before - remaining, emptied: false } });
	const fail = (name: OnceName) => when === 'before' ? f.failBefore(name) : f.failAfter(name);
	try {
		await f.coordinator.ordinaryLibraryEffect(() => f.library.upsertBean({ ...blankBean('bean:example'), name: 'Example bag', bagSize: 40, remaining: 40 }));
		f.refuseApply('Example refusal');
		fail('recipeUnownedRow');
		await expect(f.coordinator.exclusive((lease) => lease.input(null, (facts) => {
			const armed = arm(f.core, facts);
			Object.assign(armed.capture, { rows: [row('shot:example', 18), row('brew:example', 12, 'v60')],
				component_debit: { ...plan('shot:example', 40, 22), doseG: 18 }, brew_debit: plan('brew:example', 22, 10) });
			return armed;
		}))).rejects.toThrow('lost');
		// The espresso's own row, then the hand brew's.
		await f.reopen();
		const replace = f.journal.replace;
		f.journal.replace = async (...args) => { await replace(...args); fail('recipeUnownedRow'); };
		await expect(f.coordinator.exclusive((lease) => lease.recover())).rejects.toThrow('lost');
		f.journal.replace = replace;
		await f.reopen();
		await f.coordinator.exclusive((lease) => lease.recover());
		const rows = f.rows(['shot:example', 'brew:example']).map((r) => JSON.parse(r.rowJson) as Record<string, unknown>);
		expect(rows.map((r) => [r.id, r.bagDebit, r.run])).toEqual([['shot:example', 18, undefined], ['brew:example', 12, undefined]]);
		expect(f.library.getBean('bean:example')?.remaining).toBe(10);
		expect(await f.journal.read()).toBeNull();
	} finally { said.mockRestore(); f.close(); }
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

test('an unowned envelope whose delivery reply was lost lands once after reopen', async () => {
	const f = await fixture();
	try {
		await f.coordinator.ordinaryLibraryEffect(() => f.library.upsertBean({ ...blankBean('bean:example'), name: 'Example bag', bagSize: 40, remaining: 40 }));
		f.core.set_shot_selections(JSON.stringify({ bean: { beanId: 'bean:example', name: 'Example bag' } }));
		f.core.on_notification(NotificationSource.De1State, new Uint8Array([2, 0]), 0);
		f.core.recipe_set_local_capture(true);
		f.core.set_cup_dose_reading(18, 1, 100_001);
		const a = pull(f.core, 1_000, 3);
		f.failAfter('recipeUnownedRow');
		await expect(f.coordinator.exclusive((lease) => lease.drain({ ctx: { completedAt: 113_000 }, capture: a, content: recordContent }, 18, () => {}))).rejects.toThrow('lost acknowledgement');
		const envelope = (await f.journal.read()) as unknown as UnownedItem;
		expect(envelope.unowned.debit).toEqual({ beanId: 'bean:example', before: 40, remaining: 22 });
		expect(f.library.getBean('bean:example')?.remaining).toBe(22);
		await f.reopen();
		names.length = 0;
		await f.coordinator.exclusive((lease) => lease.recover());
		expect(names).toEqual(['recipeUnownedRow']);
		expect(await f.journal.read()).toBeNull();
		expect(f.library.getBean('bean:example')?.remaining).toBe(22);
		const id = String(JSON.parse(envelope.unowned.rowJson!).id);
		expect(JSON.parse(f.rows([id])[0].rowJson).bagDebit).toBe(18);
	} finally { f.close(); }
});

const checkpoint = (f: Awaited<ReturnType<typeof fixture>>, monoMs: number) =>
	f.coordinator.exclusive((lease) => f.coordinator.checkpoint(lease, { monoMs, wallMs: 100_000 + monoMs }, null));

test('a capture an older version had refused is sent again after a restart (#1187)', async () => {
	const f = await fixture();
	try {
		f.failBefore('recipeCaptureApply');
		await expect(f.coordinator.exclusive((lease) => lease.input(null, (facts) => arm(f.core, facts)))).rejects.toThrow('lost request');
		const stuck = (await f.journal.read())!;
		await f.consume(stuck);
		expect(await f.history.once('recipeCaptureDelivery', stuck)).toMatchObject({ state: 'blocked', reason: 'Capture RPC sequence consumed without exact receipt' });
		await f.reopen();
		await f.coordinator.exclusive((lease) => lease.recover());
		expect(await f.journal.read()).toBeNull();
		expect(await f.history.once('recipeCaptureDelivery', stuck)).toEqual({ state: 'committed' });
	} finally { f.close(); }
});

test('a refused session checkpoint is let go, and input goes on from the old one (#1187)', async () => {
	const f = await fixture();
	const said = vi.spyOn(console, 'error').mockImplementation(() => {});
	try {
		await f.coordinator.exclusive((lease) => lease.input(null, (facts) => arm(f.core, facts)));
		const before = await f.history.once('recipeCaptureCheckpoint');
		f.refuseApply('Example refusal');
		await checkpoint(f, 100);
		expect(said).toHaveBeenCalledWith('[Crema]', 'Recipe capture refused: Example refusal');
		expect(f.coordinator.halted).toBe(false);
		expect(f.coordinator.settled).toBe(true);
		expect(await f.journal.read()).toBeNull();
		expect(await f.history.once('recipeCaptureCheckpoint')).toEqual(before);
		await checkpoint(f, 200);
		expect(await f.history.once('recipeCaptureCheckpoint')).not.toEqual(before);
	} finally { said.mockRestore(); f.close(); }
});

/** A 13 s shot on the armed recipe, and the refusal of its capture. */
async function shootRefused(f: Awaited<ReturnType<typeof fixture>>, kept: KeptCapture[]) {
	await f.coordinator.ordinaryLibraryEffect(() => f.library.upsertBean({ ...blankBean('bean:example'), name: 'Example bag', bagSize: 40, remaining: 40 }));
	f.core.set_shot_selections(JSON.stringify({ bean: { beanId: 'bean:example', name: 'Example bag' } }));
	f.core.recipe_set_local_capture(true);
	f.core.on_notification(NotificationSource.De1State, new Uint8Array([2, 0]), 0);
	await f.coordinator.exclusive((lease) => lease.input(null, (facts) => arm(f.core, facts)));
	f.core.on_notification(NotificationSource.De1State, new Uint8Array([4, 5]), 1000);
	f.core.on_notification(NotificationSource.De1ShotSample, sample, 1250);
	const capture = completion(f.core.on_notification(NotificationSource.De1State, new Uint8Array([2, 0]), 14_000));
	expect(capture).not.toBeNull();
	f.refuseApply('Example refusal');
	return () => f.coordinator.exclusive((lease) => lease.drain({ ctx: { completedAt: 114_000 }, capture, content: { duration: 13_000, disposition: 'Record' } }, 18, (k) => { kept.push(k); }));
}

test('a refused shot is saved without its recipe, its bag debited once, and the capture set aside (#1187)', async () => {
	const f = await fixture();
	const said = vi.spyOn(console, 'error').mockImplementation(() => {});
	try {
		const kept: KeptCapture[] = [];
		await (await shootRefused(f, kept))();
		expect(f.coordinator.halted).toBe(false);
		expect(f.coordinator.settled).toBe(true);
		expect(await f.journal.read()).toBeNull();
		expect(await f.inbox.entries()).toEqual([]);
		const [{ id, reason, entry }, ...others] = await f.refused.entries();
		expect(others).toEqual([]);
		expect([id.split(':')[0], reason]).toEqual(['recipe', 'Example refusal']);
		const original = JSON.parse((entry as CaptureItem).capture.rows[0].row_json) as Record<string, unknown>;
		expect(original.run).toBeTruthy();
		// The very shot, without its recipe; presented as any plain shot.
		const row = JSON.parse(f.rows([String(original.id)])[0].rowJson) as Record<string, unknown>;
		expect(row.run).toBeUndefined();
		expect(row.record).toEqual(original.record);
		expect(f.library.getBean('bean:example')?.remaining).toBe(22);
		expect(kept).toHaveLength(1);
		expect(kept[0].capture).toBeNull();
		expect(kept[0].unowned?.present).toMatchObject({ beanId: 'bean:example', doseG: 18, content: { duration: 13_000 } });
		// The store and the session go on.
		await checkpoint(f, 15_000);
		expect(f.coordinator.halted).toBe(false);
	} finally { said.mockRestore(); f.close(); }
});

test('after a refused shot the next one is kept too (#1187)', async () => {
	const f = await fixture();
	const said = vi.spyOn(console, 'error').mockImplementation(() => {});
	try {
		const kept: KeptCapture[] = [];
		await (await shootRefused(f, kept))();
		// The store still holds the run the refused capture closed: what
		// follows it can't land either, and says so before it is sent.
		const reasons: string[] = [];
		f.coordinator.onRefused = (e) => { reasons.push(e.message); };
		f.core.on_notification(NotificationSource.De1State, new Uint8Array([4, 5]), 21_000);
		f.core.on_notification(NotificationSource.De1ShotSample, sample, 21_250);
		const capture = completion(f.core.on_notification(NotificationSource.De1State, new Uint8Array([2, 0]), 34_000));
		await f.coordinator.exclusive((lease) => lease.drain({ ctx: { completedAt: 134_000 }, capture, content: { duration: 13_000, disposition: 'Record' } }, 18, (k) => { kept.push(k); }));
		const ids = kept.filter((k) => k.physical).map((k) => String(k.physical!.id));
		expect(ids).toHaveLength(2);
		expect(f.rows(ids)).toHaveLength(2);
		expect(reasons).toEqual(['Recipe capture refused: Close the previous active run before replacing its ownership']);
		expect(f.library.getBean('bean:example')?.remaining).toBe(4);
		expect(f.coordinator.halted).toBe(false);
		// A start reads the store's own checkpoint: the two agree again.
		await f.reopen();
		await f.coordinator.exclusive((lease) => lease.resume({ monoMs: 40_000, wallMs: 140_000 }, null));
		expect(f.coordinator.halted).toBe(false);
	} finally { said.mockRestore(); f.close(); }
});

test('a kill while a refused shot is being saved leaves it to the next start, once (#1187)', async () => {
	const f = await fixture();
	const said = vi.spyOn(console, 'error').mockImplementation(() => {});
	try {
		const kept: KeptCapture[] = [];
		const drain = await shootRefused(f, kept);
		f.failBefore('recipeUnownedRow');
		await expect(drain()).rejects.toThrow('lost request');
		expect(kept).toEqual([]);
		const pending = (await f.journal.read()) as unknown as UnownedItem;
		expect(isUnownedItem(pending)).toBe(true);
		const id = String((JSON.parse(pending.unowned.rowJson!) as { id: string }).id);
		expect(f.rows([id])).toHaveLength(0);
		await f.reopen();
		await f.coordinator.exclusive((lease) => lease.resume(at, null));
		expect(f.rows([id])).toHaveLength(1);
		expect(f.library.getBean('bean:example')?.remaining).toBe(22);
		expect(await f.journal.read()).toBeNull();
	} finally { said.mockRestore(); f.close(); }
});

test('a refused shot whose bag has another weight by then is kept, and the bag left alone (#1187)', async () => {
	const f = await fixture();
	const said = vi.spyOn(console, 'error').mockImplementation(() => {});
	try {
		const drain = await shootRefused(f, []);
		f.failBefore('recipeCapturePlain');
		await expect(drain()).rejects.toThrow('lost request');
		const item = (await f.journal.read()) as CaptureItem;
		const moved = structuredClone(item);
		(moved.capture.component_debit as { bag: { weight: { remaining: number } } }).bag.weight.remaining = 30;
		await f.journal.retire();
		await f.journal.save(moved);
		await f.reopen();
		f.refuseApply('Example refusal');
		await f.coordinator.exclusive((lease) => lease.resume(at, null));
		const [row] = f.rows([String((JSON.parse(item.capture.rows[0].row_json) as { id: string }).id)]);
		// Nothing was taken from the bag, and the row doesn't claim it was.
		expect(JSON.parse(row.rowJson)).toMatchObject({ bagDebit: 0 });
		expect(said.mock.calls.some(([, line]) => String(line).includes('without its bag update'))).toBe(true);
		expect(f.library.getBean('bean:example')?.remaining).toBe(40);
		expect(await f.journal.read()).toBeNull();
	} finally { said.mockRestore(); f.close(); }
});

test('a start the store refuses to save goes on, and its shot is kept without the recipe (#1187)', async () => {
	const f = await fixture();
	const said = vi.spyOn(console, 'error').mockImplementation(() => {});
	try {
		f.core.recipe_set_local_capture(true);
		f.core.on_notification(NotificationSource.De1State, new Uint8Array([2, 0]), 0);
		f.refuseApply('Example refusal');
		await f.coordinator.exclusive((lease) => lease.input(null, (facts) => arm(f.core, facts)));
		expect(f.coordinator.halted).toBe(false);
		f.core.on_notification(NotificationSource.De1State, new Uint8Array([4, 5]), 1000);
		f.core.on_notification(NotificationSource.De1ShotSample, sample, 1250);
		const capture = completion(f.core.on_notification(NotificationSource.De1State, new Uint8Array([2, 0]), 14_000));
		const kept: KeptCapture[] = [];
		await f.coordinator.exclusive((lease) => lease.drain({ ctx: { completedAt: 114_000 }, capture, content: { duration: 13_000, disposition: 'Record' } }, 18, (k) => { kept.push(k); }));
		const physical = kept.find((k) => k.physical)!;
		expect(f.rows([String(physical.physical!.id)])).toHaveLength(1);
		expect(f.coordinator.settled).toBe(true);
	} finally { said.mockRestore(); f.close(); }
});

test('an inbox entry the core cannot cut is set aside, its shot kept, and the app starts (#1187)', async () => {
	const f = await fixture();
	const said = vi.spyOn(console, 'error').mockImplementation(() => {});
	try {
		const drain = await shootRefused(f, []);
		// Its inbox entry says it was already debited: the core won't cut it.
		const append = f.inbox.append;
		f.inbox.append = async (...heads) => append(...heads.map((h) => {
			const entry = JSON.parse(h.core) as { capture: { wasDiscarded: boolean } };
			entry.capture.wasDiscarded = true;
			return { ...h, core: JSON.stringify(entry) };
		}));
		f.failBefore('recipeCaptureAuthority'); // killed before the cut
		await expect(drain()).rejects.toThrow('lost request');
		f.inbox.append = append;
		f.refuseApply(null);
		const [entry] = await f.inbox.entries();
		const { shot } = (JSON.parse(entry.core) as { capture: { shot: { id: string } } }).capture;
		await f.reopen();
		await f.coordinator.exclusive((lease) => lease.resume(at, null));
		expect(f.coordinator.halted).toBe(false);
		expect(await f.inbox.entries()).toEqual([]);
		const row = JSON.parse(f.rows([shot.id])[0].rowJson) as Record<string, unknown>;
		expect(row.run).toBeUndefined();
		expect(await f.refused.entries()).toMatchObject([{ id: entry.id, reason: 'Component debit was already planned or is not a fresh kept shot', entry: { id: entry.id } }]);
		expect(f.library.getBean('bean:example')?.remaining).toBe(22);
	} finally { said.mockRestore(); f.close(); }
});

test('what the core answered reaches the app even when the save fails (#1187)', async () => {
	const f = await fixture();
	try {
		f.failBefore('recipeCaptureApply');
		const answer = { events: ['example'] };
		const failed = await f.coordinator.exclusive((lease) => lease.input(null, (facts) => ({ capture: arm(f.core, facts).capture, output: answer }))).catch((e: unknown) => e);
		expect(failed).toBeInstanceOf(RecipeInputUnsaved);
		expect((failed as RecipeInputUnsaved).message).toBe('lost request');
		expect((failed as RecipeInputUnsaved).output).toBe(answer);
	} finally { f.close(); }
});
