/**
 * A web restore through the core's plan (restore-safety PR7w): the tab rules
 * a restoring tab must keep, the plan written per store with nothing cleared,
 * and the marker that owns its deletes.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { blankBean, blankRoaster, getBeanStore } from '#lib/bean/index.js';
import { getHistoryStore, type StoredShot } from '#lib/history/index.js';
import { getProfileStore } from '#lib/profiles/index.js';
import { getSettingsStore } from '#lib/settings/index.js';
import { getRecipeStore } from '#lib/brew/recipes.svelte.js';
import { getCustomMethodStore } from '#lib/brew/custom-methods.svelte.js';
import { readQueue, enqueueEntry } from '#lib/services/queue-store.js';
import { buildBackupJsonl, webSingletons } from '#lib/backup/index.js';
import { FakeLocks } from '#lib/testing/fake-locks.js';
import { BackupDestination, PlanCode, RestoreMode, Verdict } from '#lib/core/crema-core.js';
import {
	MACHINE_BUSY_LOCK,
	RESTORE_LOCK,
	TAB_ID,
	resetTabSafetyForTest,
	type RestoreMessage
} from './tab-safety';
import { decodeRows, planNow, prepareBackup, runRestore, type RestoreDeps } from './engine';
import {
	OLDER_PICK,
	PICK_AGAIN,
	RestorePicks,
	restoreFlow,
	type RestoreFlowDeps,
	type RestorePick
} from './flow';
import { choiceText, gatedOptions, gateFor, type ConfirmChoice } from '#lib/components/shared/confirm-dialog.svelte.js';
import type { ConfirmLevel } from '#lib/core/crema-core.js';
import { readStore } from '#lib/utils/storage.js';
import { resetFlowCalibrationStoreForTest, seedFlowCalibration } from '#lib/state/flow-calibration-store.js';
import { coerceBean } from '#lib/bean/model.js';
import { DELETE_AFTER_MS, MARKER_KEY, beginMarker, checkMarkerAtBoot, readMarker } from './marker';
import { confirmText, outcomeMessage, refusalMessage } from './report';
import { p3RowsOf } from '#lib/history/p3-rows.js';
import {
	DELETED_SHOT_PREFIX,
	deletedShots,
	recordDeletedShots,
	resetDeletedShotsForTest
} from '#lib/history/deleted-shots.js';

const samples = [
	{
		elapsed: 100,
		sample: {
			sampleTime: 10,
			groupPressure: 9,
			groupFlow: 2,
			headTemp: 92,
			mixTemp: 93,
			setMixTemp: 93,
			setHeadTemp: 92,
			setGroupPressure: 9,
			setGroupFlow: 0,
			frameNumber: 1,
			steamTemp: 140
		}
	}
] as StoredShot['record']['samples'];

const metadata = {
	dose: 18,
	yieldOut: 36,
	beans: null,
	grinderSetting: null,
	notes: '',
	rating: 4,
	tds: null,
	extractionYield: null
};

function shot(id: string, extra: Partial<StoredShot> = {}): StoredShot {
	return {
		formatVersion: 3,
		id,
		completedAt: 1_700_000_000_000 + Number(id.replace(/\D/g, '') || 0),
		profileName: 'Test',
		profile: null,
		stopReason: null,
		metadata,
		record: { duration: 30_000, samples },
		...extra
	} as StoredShot;
}

function resetAll(): void {
	getBeanStore().clearAll();
	getHistoryStore().clearAllShots();
	getProfileStore().clearAllCustom();
	getSettingsStore().reset();
	getRecipeStore().applyBackup([], null, true);
	getCustomMethodStore().applyBackup([], true);
	localStorage.clear();
	resetDeletedShotsForTest();
}

/** A backup of beans `beanIds` and shots `shotIds`, then the device emptied. */
async function backupOf(beanIds: string[], shotIds: string[], bean: (id: string) => string = () => 'b1') {
	resetAll();
	getBeanStore().bulkAdd(
		beanIds.map((id) => ({ ...blankBean(id), name: `Bean ${id}` })),
		[]
	);
	for (const id of shotIds) {
		getHistoryStore().insertPulled(shot(id, { bean: { beanId: bean(id), name: 'x', roasterName: null, roastedOn: null, roastLevel: null, tags: [], grinderSetting: null } as never, bagDebit: 18 }));
	}
	const built = (await buildBackupJsonl())!;
	resetAll();
	return prepareBackup(built.jsonl, 'test backup');
}

/** Every message this tab posts, with what the locks held at that moment. */
function captureMessages(locks: FakeLocks, onPost?: (m: RestoreMessage) => void) {
	const posts: { message: RestoreMessage; restoreHeld: boolean; marker: string | null }[] = [];
	vi.stubGlobal(
		'BroadcastChannel',
		class {
			postMessage(m: RestoreMessage) {
				posts.push({
					message: m,
					restoreHeld: locks.held.some((l) => l.name === RESTORE_LOCK),
					marker: readMarker()?.phase ?? null
				});
				onPost?.(m);
			}
			close() {}
		}
	);
	return posts;
}

function deps(locks: FakeLocks | undefined, more: Partial<RestoreDeps> = {}): RestoreDeps {
	return { singletons: webSingletons().sink, locks, machineWaitMs: 200, progressMs: 5, ...more };
}

const settle = (ms = 0) => new Promise((r) => setTimeout(r, ms));

beforeEach(() => {
	resetAll();
	resetTabSafetyForTest();
});
afterEach(() => {
	vi.unstubAllGlobals();
	vi.useRealTimers();
});

describe('the restoring tab and the others (PR7w rules)', () => {
	it('holds crema-restore from before started until after done, and posts done after the last write', async () => {
		const prepared = await backupOf(['b1'], ['s1']);
		const locks = new FakeLocks();
		const posts = captureMessages(locks);
		const out = await runRestore(prepared, 'merge', {}, deps(locks));
		expect(out.kind).toBe('done');
		const types = posts.map((p) => p.message.type);
		expect(types[0]).toBe('started');
		expect(types.at(-1)).toBe('done');
		expect(posts.every((p) => p.restoreHeld)).toBe(true);
		// The last write, the marker's finishing phase, comes before `done`.
		expect(posts.at(-1)?.marker).toBe('finishing');
		expect(locks.held).toEqual([]);
	});

	it('tags every message with this tab', async () => {
		const prepared = await backupOf(['b1'], ['s1']);
		const locks = new FakeLocks();
		const posts = captureMessages(locks);
		await runRestore(prepared, 'merge', {}, deps(locks));
		expect(posts.length).toBeGreaterThan(1);
		expect(posts.every((p) => p.message.from === TAB_ID)).toBe(true);
	});

	it('posts done from a finally when a step fails', async () => {
		const prepared = await backupOf(['b1'], ['s1']);
		const locks = new FakeLocks();
		const posts = captureMessages(locks);
		const out = await runRestore(prepared, 'merge', {}, deps(locks, { failAt: 'beans' }));
		expect(out).toMatchObject({ kind: 'stopped', at: 'beans', landed: ['marker', 'tombstones', 'photos', 'recipes'] });
		expect(posts.at(-1)?.message.type).toBe('done');
		expect(readMarker()?.phase).toBe('applying');
	});

	it('sends progress inside a long step: step 8 waiting on a shot', async () => {
		const prepared = await backupOf(['b1'], ['s1']);
		const locks = new FakeLocks();
		let shotOver: (() => void) | null = null;
		// Step 8 queues for the machine: only the posts made while it waits count.
		const waiting = async () => (await locks.query()).pending.some((l) => l.name === MACHINE_BUSY_LOCK);
		let during = 0;
		let enough!: () => void;
		const threePosts = new Promise<void>((r) => (enough = r));
		const posts = captureMessages(locks, (m) => {
			// A shot starts in another tab just as the restore begins.
			if (m.type === 'started') void locks.hold(MACHINE_BUSY_LOCK, 'shared').then((r) => (shotOver = r));
			if (m.type === 'progress') void waiting().then((w) => w && ++during === 3 && enough());
		});
		const running = runRestore(prepared, 'merge', {}, deps(locks, { machineWaitMs: 5_000 }));
		// The posts themselves, not a time they should fit in: a busy machine is slower (#1015).
		await threePosts;
		expect(posts.some((p) => p.message.type === 'done')).toBe(false);
		shotOver!();
		await running;
		expect(posts.at(-1)?.message.type).toBe('done');
	});

	it('another tab restoring: nothing runs', async () => {
		const prepared = await backupOf(['b1'], ['s1']);
		const locks = new FakeLocks();
		const release = await locks.hold(RESTORE_LOCK);
		const posts = captureMessages(locks);
		expect((await runRestore(prepared, 'merge', {}, deps(locks))).kind).toBe('busy');
		expect(posts).toEqual([]);
		expect(getBeanStore().beans).toEqual([]);
		release();
	});

	it('a shot or flash in any tab refuses at step 0, before started', async () => {
		const prepared = await backupOf(['b1'], ['s1']);
		const locks = new FakeLocks();
		const release = await locks.hold(MACHINE_BUSY_LOCK, 'shared');
		const posts = captureMessages(locks);
		const out = await runRestore(prepared, 'merge', {}, deps(locks));
		expect(out.kind).toBe('refused');
		if (out.kind === 'refused') expect(out.plan.refusals[0].code).toBe(PlanCode.MachineBusy);
		expect(posts).toEqual([]);
		expect(getBeanStore().beans).toEqual([]);
		expect(readMarker()).toBeNull();
		release();
	});

	it('the busy lock itself refuses at step 0, even where a query missed the shot', async () => {
		const prepared = await backupOf(['b1'], ['s1']);
		const locks = new FakeLocks();
		// A shot that took the lock after the plan's look at it.
		locks.query = async () => ({ held: [], pending: [] });
		const release = await locks.hold(MACHINE_BUSY_LOCK, 'shared');
		const posts = captureMessages(locks);
		const out = await runRestore(prepared, 'merge', {}, deps(locks));
		expect(out.kind).toBe('refused');
		expect(posts).toEqual([]);
		expect(getBeanStore().beans).toEqual([]);
		release();
	});

	it('a shot that outlasts step 8 skips settings and says so', async () => {
		const prepared = await backupOf(['b1'], ['s1']);
		const locks = new FakeLocks();
		captureMessages(locks, (m) => {
			if (m.type === 'started') void locks.hold(MACHINE_BUSY_LOCK, 'shared');
		});
		const expected = await planNow(prepared, 'wipe', false, new FakeLocks());
		const out = await runRestore(prepared, 'wipe', { expected }, deps(locks, { machineWaitMs: 30 }));
		expect(out).toMatchObject({ kind: 'done', singletonsSkipped: true, settingsApplied: false });
		expect(outcomeMessage(out)).toContain("settings and maintenance weren't changed");
		expect(getBeanStore().beans.map((b) => b.id)).toEqual(['b1']);
	});

	it('without Web Locks a restore still runs, one at a time', async () => {
		const prepared = await backupOf(['b1'], ['s1']);
		captureMessages(new FakeLocks());
		const first = runRestore(prepared, 'merge', {}, deps(undefined));
		const second = await runRestore(prepared, 'merge', {}, deps(undefined));
		expect(second.kind).toBe('busy');
		expect((await first).kind).toBe('done');
	});
});

describe('the plan, written per store', () => {
	it('Merge adds what is missing and keeps every local row as it is', async () => {
		const prepared = await backupOf(['b1', 'b2'], ['s1']);
		getBeanStore().bulkAdd([{ ...blankBean('b1'), name: 'Mine' }, { ...blankBean('b9'), name: 'Only here' }], []);
		captureMessages(new FakeLocks());
		const out = await runRestore(prepared, 'merge', {}, deps(new FakeLocks()));
		expect(out.kind).toBe('done');
		const beans = getBeanStore();
		expect(beans.getBean('b1')?.name).toBe('Mine');
		expect(beans.getBean('b2')?.name).toBe('Bean b2');
		expect(beans.getBean('b9')).not.toBeNull();
	});

	it('Replace removes by name and leaves the deletes to the marker', async () => {
		const prepared = await backupOf(['b1'], ['s1']);
		getHistoryStore().insertPulled(shot('s7'));
		captureMessages(new FakeLocks());
		const plan = await planNow(prepared, 'wipe', false, new FakeLocks());
		expect(plan.verdict).toBe(Verdict.Confirm);
		expect(plan.shots.remove).toEqual(['s7']);
		const out = await runRestore(prepared, 'wipe', { expected: plan }, deps(new FakeLocks()));
		expect(out.kind).toBe('done');
		expect(p3RowsOf(getHistoryStore()).raw.map((s) => s.id)).toEqual(['s1']);
		expect(readMarker()).toMatchObject({ phase: 'finishing', mode: 'replace', deletes: { shots: ['s7'] } });
	});

	it('a bag deleted here stays deleted through Replace, and no report counts a tombstone (#488 review S5)', async () => {
		resetAll();
		const beans = getBeanStore();
		beans.bulkAdd([{ ...blankBean('b1'), name: 'Bean b1' }, { ...blankBean('b2'), name: 'Gone there', visualizerId: 'v2' }], []);
		beans.deleteBean('b2');
		const built = (await buildBackupJsonl())!;
		resetAll();
		const prepared = await prepareBackup(built.jsonl, 'test backup');
		getBeanStore().bulkAdd([{ ...blankBean('b3'), name: 'Gone here', visualizerId: 'v3' }], []);
		getBeanStore().deleteBean('b3');
		captureMessages(new FakeLocks());
		const plan = await planNow(prepared, 'wipe', false, new FakeLocks());
		expect(plan.beans.remove).toEqual([]);
		expect(confirmText(plan).message).toContain('Sets up 1 bag.');
		const out = await runRestore(prepared, 'wipe', { expected: plan }, deps(new FakeLocks()));
		expect(out.kind).toBe('done');
		const after = getBeanStore();
		expect(after.beans.map((b) => b.id)).toEqual(['b1']);
		expect(after.allBeans.filter((b) => b.deletedAt != null).map((b) => b.id).sort()).toEqual(['b2', 'b3']);
	});

	it('a roaster deleted here stays deleted through Replace, and no report counts its tombstone (#488 review SF1)', async () => {
		resetAll();
		const beans = getBeanStore();
		beans.bulkAdd([], [
			{ ...blankRoaster('Kept'), id: 'roaster:1' },
			{ ...blankRoaster('Gone there'), id: 'roaster:2', visualizerId: 'v2' }
		]);
		beans.deleteRoaster('roaster:2', { localOnly: true });
		const built = (await buildBackupJsonl())!;
		resetAll();
		const prepared = await prepareBackup(built.jsonl, 'test backup');
		getBeanStore().bulkAdd([], [{ ...blankRoaster('Gone here'), id: 'roaster:3', visualizerId: 'v3' }]);
		getBeanStore().deleteRoaster('roaster:3', { localOnly: true });
		captureMessages(new FakeLocks());
		const merge = await planNow(prepared, 'merge', false, new FakeLocks());
		expect(merge.roasterCounts?.add).toBe(1);
		expect(confirmText(merge).message).toContain('1 roaster');
		expect(confirmText(merge).message).not.toContain('2 roasters');
		const plan = await planNow(prepared, 'wipe', false, new FakeLocks());
		expect(plan.roasters.remove).toEqual([]);
		const out = await runRestore(prepared, 'wipe', { expected: plan }, deps(new FakeLocks()));
		expect(out.kind).toBe('done');
		const after = getBeanStore();
		expect(after.roasters.map((r) => r.id)).toEqual(['roaster:1']);
		expect(after.allRoasters.filter((r) => r.deletedAt != null).map((r) => r.id).sort()).toEqual(['roaster:2', 'roaster:3']);
	});

	it('a shot from elsewhere on a bean already here pays nothing from this bag', async () => {
		const prepared = await backupOf(['b1', 'b2'], ['s1', 's2'], (id) => (id === 's1' ? 'b1' : 'b2'));
		getBeanStore().bulkAdd([{ ...blankBean('b1'), name: 'Mine' }], []);
		captureMessages(new FakeLocks());
		await runRestore(prepared, 'merge', {}, deps(new FakeLocks()));
		expect(getHistoryStore().get('s1')?.bagDebit).toBe(0);
		expect(getHistoryStore().get('s2')?.bagDebit).toBe(18);
	});

	it('Merge fills a curve this device lost, and nothing else of the row', async () => {
		const prepared = await backupOf(['b1'], ['s1']);
		getHistoryStore().insertPulled(shot('s1', { record: { duration: 0, samples: [] }, metadata: { ...metadata, dose: 20 } }));
		captureMessages(new FakeLocks());
		const plan = await planNow(prepared, 'merge', false, new FakeLocks());
		expect(plan.shots.fill).toEqual(['s1']);
		await runRestore(prepared, 'merge', { expected: plan }, deps(new FakeLocks()));
		const s1 = (await getHistoryStore().loadShot('s1'))!;
		expect(s1.record.samples).toHaveLength(1);
		expect(getHistoryStore().get('s1')?.summary.sampleCount).toBe(1);
		expect(s1.metadata.dose).toBe(20);
	});

	it('a shot deleted here stays deleted, unless the user brings it back', async () => {
		const prepared = await backupOf(['b1'], ['s1']);
		getHistoryStore().insertPulled(shot('s1', { visualizerId: 'v1' } as never));
		getHistoryStore().delete('s1', { deleteRemote: true });
		enqueueEntry({ entity: 'shot', id: 's1', op: 'delete', visualizerId: 'v1' });
		captureMessages(new FakeLocks());
		const kept = await planNow(prepared, 'merge', false, new FakeLocks());
		expect(kept.shots.deletedHere).toEqual(['s1']);
		expect(confirmText(kept).message).toContain('deleted here and stays deleted');
		await runRestore(prepared, 'merge', { expected: kept }, deps(new FakeLocks()));
		expect(getHistoryStore().get('s1')?.deletedAt).toBeTypeOf('number');

		const back = await planNow(prepared, 'merge', true, new FakeLocks());
		await runRestore(prepared, 'merge', { reviveDeleted: true, expected: back }, deps(new FakeLocks()));
		expect(getHistoryStore().get('s1')?.deletedAt ?? null).toBeNull();
		expect(readQueue().entries.some((e) => e.id === 's1' && e.op === 'delete')).toBe(false);
	});

	it('Merge leaves out a shot deleted here with no row left (#956), in Beans import’s words; Replace brings it back', async () => {
		// A second apart: the ledger knows a shot by its second and its bag.
		const prepared = await backupOf(['b1'], ['s1000', 's3000']);
		const bean = { beanId: 'b1', name: 'x', roasterName: null, roastedOn: null, roastLevel: null, tags: [], grinderSetting: null } as never;
		// Never offered to Visualizer: the row goes outright, and only the ledger remembers it.
		getHistoryStore().insertPulled(shot('s1000', { bean }));
		getHistoryStore().delete('s1000');
		expect(getHistoryStore().get('s1000')).toBeUndefined();
		expect(deletedShots()).toHaveLength(1);
		captureMessages(new FakeLocks());
		const plan = await planNow(prepared, 'merge', false, new FakeLocks());
		expect(plan.shots.deletedLeftOut).toEqual(['s1000']);
		expect(plan.shots.add).toEqual(['s3000']);
		expect(plan.verdict).toBe(Verdict.Ok);
		expect(confirmText(plan).message).toContain('1 deleted shot left out.');
		const out = await runRestore(prepared, 'merge', { expected: plan }, deps(new FakeLocks()));
		expect(out.kind).toBe('done');
		expect(outcomeMessage(out)).toContain('1 deleted shot left out.');
		expect(getHistoryStore().get('s1000')).toBeUndefined();
		expect(getHistoryStore().get('s3000')?.deletedAt ?? null).toBeNull();
		// Bringing back deleted shots is for tombstones; the ledger's stay out.
		const back = await planNow(prepared, 'merge', true, new FakeLocks());
		expect(back.shots.deletedLeftOut).toEqual(['s1000']);
		// Replace makes this device the backup.
		const wipe = await planNow(prepared, 'wipe', false, new FakeLocks());
		expect(wipe.shots.deletedLeftOut).toEqual([]);
		expect(wipe.shots.add).toContain('s1000');
	});

	it('Merge keeps a shot in the same second and bag as one deleted here (#1013): the ledger knows that one by id', async () => {
		const prepared = await backupOf(['b1'], ['s100', 's900']);
		const bean = { beanId: 'b1', name: 'x', roasterName: null, roastedOn: null, roastLevel: null, tags: [], grinderSetting: null } as never;
		getHistoryStore().insertPulled(shot('s100', { bean }));
		getHistoryStore().delete('s100');
		expect(deletedShots().map((e) => e.shotId)).toEqual(['s100']);
		for (const revive of [false, true]) {
			const plan = await planNow(prepared, 'merge', revive, new FakeLocks());
			expect(plan.shots.deletedLeftOut, `revive ${revive}`).toEqual(['s100']);
			expect(plan.shots.add, `revive ${revive}`).toEqual(['s900']);
		}
	});

	it('Merge is refused while the deleted-shots ledger can’t be read (#1013); Replace still runs', async () => {
		const prepared = await backupOf(['b1'], ['s1000']);
		localStorage.setItem(`${DELETED_SHOT_PREFIX}1700000000000|x`, 'not json');
		const plan = await planNow(prepared, 'merge', false, new FakeLocks());
		expect(plan.verdict).toBe(Verdict.Refused);
		expect(plan.refusals[0]?.code).toBe(PlanCode.DeletedShotsUnavailable);
		expect(refusalMessage(plan)).toBe(
			"Couldn't read the list of shots deleted on this device, so Merge could bring them back. Nothing was changed. Replace still works."
		);
		// The unreadable entry goes at the next delete; the refusal stays this load.
		recordDeletedShots([{ completedAt: 1_700_000_500_000, shotId: 's-other' }]);
		expect((await planNow(prepared, 'merge', false, new FakeLocks())).verdict).toBe(Verdict.Refused);
		const wipe = await planNow(prepared, 'wipe', false, new FakeLocks());
		expect(wipe.refusals.map((n) => n.code)).not.toContain(PlanCode.DeletedShotsUnavailable);
		expect(wipe.shots.add).toContain('s1000');
	});

	it('a device that changed while the report was open runs nothing and shows the new numbers', async () => {
		const prepared = await backupOf(['b1'], ['s1']);
		captureMessages(new FakeLocks());
		const seen = await planNow(prepared, 'merge', false, new FakeLocks());
		getBeanStore().bulkAdd([{ ...blankBean('b1'), name: 'Added meanwhile' }], []);
		const out = await runRestore(prepared, 'merge', { expected: seen }, deps(new FakeLocks()));
		expect(out.kind).toBe('changed');
		expect(getBeanStore().getBean('b1')?.name).toBe('Added meanwhile');
		expect(p3RowsOf(getHistoryStore()).live).toEqual([]);
		expect(readMarker()).toBeNull();
	});

	it('Replace refuses a backup with nothing in it on a device that has rows', async () => {
		resetAll();
		const prepared = prepareBackup('{"kind":"crema-backup/v1","createdAt":1,"beanCount":0}\n', 'empty');
		getBeanStore().bulkAdd([{ ...blankBean('b1'), name: 'Mine' }], []);
		const plan = await planNow(prepared, 'wipe', false, new FakeLocks());
		expect(plan.verdict).toBe(Verdict.Refused);
		expect(refusalMessage(plan)).toContain('Replace would empty this device');
		expect(plan.mode).toBe(RestoreMode.Replace);
	});
});

describe('the #363 review', () => {
	it('a curve the recompute finds is written before step 7 returns, and its failure counted', async () => {
		const history = getHistoryStore();
		const late = shot('late');
		let calls = 0;
		const writes: string[][] = [];
		const r = await history.restoreRows(
			(rows) => (calls++ === 0 ? { next: [...rows], series: [] } : { next: [late, ...rows], series: [late] }),
			async (rows) => {
				writes.push(rows.map((s) => s.id));
				if (rows.length > 0) throw new Error('quota');
			}
		);
		expect(writes).toEqual([[], ['late']]);
		expect(r).toEqual({ stored: true, curvesFailed: 1 });
	});

	/** A pull's stub of the backup's own shot lands while step 7 writes its series. */
	async function stubDuringStep7(mode: 'merge' | 'wipe') {
		const prepared = await backupOf(['b1'], ['shot:remote:9']);
		const history = getHistoryStore();
		captureMessages(new FakeLocks());
		const plan = await planNow(prepared, mode, false, new FakeLocks());
		expect(plan.shots.add).toEqual(['shot:remote:9']);
		const written: string[][] = [];
		await runRestore(
			prepared,
			mode,
			{ expected: plan },
			deps(new FakeLocks(), {
				writeSeries: async (rows) => {
					written.push(rows.map((r) => r.id));
					if (written.length === 1) {
						history.insertPulled(
							shot('shot:remote:9', {
								record: { duration: 0, samples: [] },
								metadata: { ...metadata, notes: 'stub' },
								bagDebit: 3
							})
						);
					}
				}
			})
		);
		const rows = p3RowsOf(history).live.filter((s) => s.id === 'shot:remote:9');
		expect(rows).toHaveLength(1);
		return { row: (await history.loadShot(rows[0].id))!, written };
	}

	it('a stub of a backup row landing in step 7, on Merge: the stub stays and its curve is filled', async () => {
		const { row, written } = await stubDuringStep7('merge');
		expect(row.metadata.notes).toBe('stub');
		expect(row.bagDebit).toBe(3);
		expect(row.record.samples).toHaveLength(1);
		// The curve in memory is the one written under its id.
		expect(written.flat()).toContain('shot:remote:9');
	});

	it('a stub of a backup row landing in step 7, on Replace: the backup\u2019s copy overwrites it', async () => {
		const { row } = await stubDuringStep7('wipe');
		expect(row.metadata.notes).not.toBe('stub');
		expect(row.bagDebit).toBe(18);
		expect(row.record.samples).toHaveLength(1);
	});

	it('step 7 keeps a shot recorded and a rating changed while its series were written', async () => {
		const prepared = await backupOf(['b1'], ['s1']);
		const history = getHistoryStore();
		history.insertPulled(shot('s2'));
		captureMessages(new FakeLocks());
		const plan = await planNow(prepared, 'merge', false, new FakeLocks());
		const out = await runRestore(
			prepared,
			'merge',
			{ expected: plan },
			deps(new FakeLocks(), {
				writeSeries: async () => {
					// This tab goes on while the series land.
					history.insertPulled(shot('s3', { bagDebit: 17 }));
					history.setRating('s2', 5);
					await settle();
				}
			})
		);
		expect(out.kind).toBe('done');
		expect(p3RowsOf(history).live.map((s) => s.id).sort()).toEqual(['s1', 's2', 's3']);
		expect(history.get('s2')?.metadata.rating).toBe(5);
		expect(history.get('s3')?.bagDebit).toBe(17);
		const stored = JSON.parse(localStorage.getItem('crema.history.v2')!) as StoredShot[];
		expect(stored.map((s) => s.id).sort()).toEqual(['s1', 's2', 's3']);
	});

	it('a plan that needs a yes does nothing without one', async () => {
		const prepared = await backupOf(['b1'], ['s1']);
		getBeanStore().bulkAdd([{ ...blankBean('b9'), name: 'Only here' }], []);
		captureMessages(new FakeLocks());
		const out = await runRestore(prepared, 'wipe', {}, deps(new FakeLocks()));
		expect(out.kind).toBe('unconfirmed');
		expect(getBeanStore().getBean('b9')).not.toBeNull();
		expect(readMarker()).toBeNull();
	});

	it('an unreadable settings store refuses the restore up front', async () => {
		const prepared = await backupOf(['b1'], ['s1']);
		const proto = Object.getPrototypeOf(localStorage) as Storage;
		const real = proto.getItem;
		const spy = vi.spyOn(proto, 'getItem').mockImplementation(function (this: Storage, key: string) {
			if (key === 'crema.settings.v1') throw new Error('read failed');
			return real.call(this, key);
		});
		readStore('crema.settings.v1', { what: 'settings' });
		spy.mockRestore();
		try {
			const plan = await planNow(prepared, 'merge', false, new FakeLocks());
			expect(plan.verdict).toBe(Verdict.Refused);
			expect(plan.refusals.map((r) => r.store)).toContain('settings');
		} finally {
			readStore('crema.settings.v1', { what: 'settings' });
		}
	});

	it('a finish that can not be written takes the marker away, so no boot says it did not finish', async () => {
		const prepared = await backupOf(['b1'], ['s1']);
		const proto = Object.getPrototypeOf(localStorage) as Storage;
		const real = proto.setItem;
		const spy = vi.spyOn(proto, 'setItem').mockImplementation(function (this: Storage, key: string, value: string) {
			if (key === MARKER_KEY && value.includes('"finishing"')) throw new DOMException('full', 'QuotaExceededError');
			return real.call(this, key, value);
		});
		captureMessages(new FakeLocks());
		try {
			const out = await runRestore(prepared, 'merge', {}, deps(new FakeLocks()));
			expect(out).toMatchObject({ kind: 'done', markerDropped: true });
			expect(outcomeMessage(out)).toContain("couldn't be cleaned up");
		} finally {
			spy.mockRestore();
		}
		expect(readMarker()).toBeNull();
		expect(
			(await checkMarkerAtBoot({
				restoreRunning: async () => false,
				listedShots: () => new Set(),
				listedBeans: () => new Set(),
				deleteSeries: async () => {},
				deleteCapture: async () => {},
				deletePhoto: async () => {}
			})).kind
		).toBe('none');
	});

	it('a row the shell can not take refuses the whole restore before any write', () => {
		expect(decodeRows([{ id: 'b1', name: 'ok' }], 'bean', coerceBean)).toHaveLength(1);
		expect(() => decodeRows([{ id: 'b1', name: 'ok' }, { nope: true }], 'bean', coerceBean)).toThrow(
			/bean in this backup can't be read/
		);
	});

	it('bringing deleted shots back shows those numbers before it runs', async () => {
		const prepared = await backupOf(['b1'], ['s1']);
		getHistoryStore().insertPulled(shot('s1', { visualizerId: 'v1' } as never));
		getHistoryStore().delete('s1', { deleteRemote: true });
		const seen: { off: string; on: string; check: string | undefined }[] = [];
		const runs: boolean[] = [];
		const { outcome } = await restoreFlow('merge', {
			plan: (revive) => planNow(prepared, 'merge', revive, new FakeLocks()),
			run: (revive, expected) => {
				runs.push(revive);
				captureMessages(new FakeLocks());
				return runRestore(prepared, 'merge', { reviveDeleted: revive, expected }, deps(new FakeLocks()));
			},
			confirm: async (o) => {
				seen.push({
					off: choiceText(o.message, { revive: 'false' }),
					on: choiceText(o.message, { revive: 'true' }),
					check: o.choices?.[0]?.options[0]?.label
				});
				return { revive: 'true' };
			},
			backUp: async () => ({ ok: true, line: '' }),
			backUpTo: () => BackupDestination.File,
			say: () => {}
		});
		// One dialog (X44): the checkbox brings them back, and the numbers follow it.
		expect(seen).toHaveLength(1);
		expect(seen[0].off).toContain('stays deleted');
		expect(seen[0].on).toMatch(/^Adds 1 shot/);
		expect(seen[0].check).toBe('Also bring back 1 shot deleted on this device');
		expect(runs).toEqual([true]);
		expect(outcome?.kind).toBe('done');
	});

	it('a changed re-report for an older pick never replaces a newer pick’s report (#413)', async () => {
		const prepared = await backupOf(['b1'], ['s1']);
		/** Pick 1's flow, whose run finds the device changed; with `newer`, pick 2 starts meanwhile. */
		const pickOne = async (newer: boolean) => {
			let picks = 1;
			const asked: string[] = [];
			const runs: number[] = [];
			const result = await restoreFlow('wipe', {
				plan: (revive) => planNow(prepared, 'wipe', revive, new FakeLocks()),
				run: async (_revive, expected) => {
					runs.push(runs.length);
					if (newer) picks = 2; // a newer pick, its report open
					return { kind: 'changed', plan: expected };
				},
				confirm: async (o) => {
					asked.push(o.title);
					// Replace without a backup, then dismiss the re-report.
					return asked.length === 1 ? { backup: 'no' } : null;
				},
				backUp: async () => ({ ok: true, line: '' }),
				backUpTo: () => BackupDestination.File,
				say: () => {},
				superseded: () => picks !== 1
			});
			return { ...result, asked, runs };
		};
		// No newer pick: the new numbers are asked about again, as before.
		const alone = await pickOne(false);
		expect(alone.asked).toHaveLength(2);
		expect(alone.line).toBe('Nothing was changed.');
		// A newer pick: no second dialog to replace its report, and a short notice.
		const older = await pickOne(true);
		expect(older.asked).toHaveLength(1);
		expect(older.runs).toEqual([0]);
		expect(older.line).toBe(PICK_AGAIN);
		expect(older.outcome).toBeNull();
	});

	/**
	 * A flow for `pick`, its dialogs and runs counted: `answer` gives each
	 * dialog's answer, and every run finds the device changed.
	 */
	async function flowFor(
		pick: RestorePick,
		mode: 'wipe' | 'merge',
		prepared: Awaited<ReturnType<typeof backupOf>>,
		o: {
			/** Each dialog's answer: back up first, replace (or bring back) without, or dismiss. */
			answer?: (asked: number) => 'backup' | 'go' | null;
			run?: () => void;
			backUp?: () => void;
		} = {}
	) {
		const asked: string[] = [];
		/** The typed gates the dialogs asked for. */
		const gates: ConfirmLevel[] = [];
		let runs = 0;
		const result = await restoreFlow(mode, {
			plan: (revive) => planNow(prepared, mode, revive, new FakeLocks()),
			run: async (_revive, expected) => {
				runs++;
				o.run?.();
				return { kind: 'changed', plan: expected };
			},
			confirm: async (c) => {
				asked.push(c.title);
				const { level } = gateFor(c.action);
				if (level.type === 'typed') gates.push(level);
				const a = o.answer?.(asked.length) ?? null;
				return a === null ? null : { backup: a === 'backup' ? 'yes' : 'no', revive: a === 'go' ? 'true' : 'false' };
			},
			backUp: async () => {
				o.backUp?.();
				return { ok: true, line: '' };
			},
			backUpTo: () => BackupDestination.File,
			say: () => {},
			superseded: pick.superseded,
			reported: pick.reported
		});
		pick.end();
		return { ...result, asked, gates, runs };
	}

	it('an older pick never opens its first report, or runs, over a newer pick’s (#425)', async () => {
		const prepared = await backupOf(['b1'], ['s1']);
		// A newer pick's report is open as the older pick's plan comes back.
		for (const mode of ['wipe', 'merge'] as const) {
			const picks = new RestorePicks();
			const older = picks.start();
			picks.start().reported();
			const got = await flowFor(older, mode, prepared, { answer: () => 'go' });
			expect(got.asked, mode).toEqual([]);
			expect(got.runs, mode).toBe(0);
			expect(got.line, mode).toBe(OLDER_PICK);
			expect(got.outcome, mode).toBeNull();
		}
		// A newer pick still being read hasn't taken over: the older one's report opens.
		{
			const picks = new RestorePicks();
			const older = picks.start();
			picks.start();
			const got = await flowFor(older, 'wipe', prepared);
			expect(got.asked).toHaveLength(1);
			expect(got.line).toBe('Nothing was changed.');
		}
		// Back up first, and a newer pick's report opens meanwhile: no second dialog over it.
		{
			const picks = new RestorePicks();
			const older = picks.start();
			const got = await flowFor(older, 'wipe', prepared, {
				answer: () => 'backup',
				backUp: () => picks.start().reported()
			});
			expect(got.asked).toHaveLength(1);
			expect(got.runs).toBe(0);
			expect(got.line).toBe(OLDER_PICK);
		}
	});

	it('a newer pick still being read, then refused, never ends an older changed run (#425)', async () => {
		const prepared = await backupOf(['b1'], ['s1']);
		const picks = new RestorePicks();
		const older = picks.start();
		let newer: RestorePick | null = null;
		const got = await flowFor(older, 'wipe', prepared, {
			// Replace, then the re-report: by then the newer pick was refused.
			answer: (n) => {
				if (n === 2) {
					expect(older.superseded()).toBe(false);
					newer!.end();
				}
				return n === 1 ? 'go' : null;
			},
			// A newer pick starts, and is still being read as this run comes back changed.
			run: () => (newer = picks.start())
		});
		expect(got.asked).toHaveLength(2);
		expect(got.gates).toEqual([
			{ type: 'typed', content: 'ERASE' },
			{ type: 'typed', content: 'ERASE' }
		]);
		expect(got.runs).toBe(1);
		expect(got.line).toBe('Nothing was changed.');

		// It counts once its plan stands, and stops when its flow ends.
		const later = picks.start();
		const newest = picks.start();
		expect(later.superseded()).toBe(false);
		newest.reported();
		expect(later.superseded()).toBe(true);
		expect(newest.superseded()).toBe(false);
		newest.end();
		expect(later.superseded()).toBe(false);
	});
});

describe('the confirm gate comes from the plan (#608)', () => {
	/** What one Replace dialog showed. */
	interface Shown {
		message: string;
		/** The action's label with Back up first on, and off. */
		labels: [string, string];
		choice: ConfirmChoice | undefined;
		level: ConfirmLevel;
	}
	/**
	 * A wipe flow over a real plan, every dialog recorded. `answers` gives
	 * each dialog's answer in turn: back up first, replace without, or
	 * dismiss (a word not typed can't confirm, so it dismisses too).
	 */
	async function wipe(o: {
		answers: ('backup' | 'replace' | null)[];
		backedUp?: { ok: boolean; line: string };
		more?: Partial<RestoreFlowDeps>;
	}) {
		const prepared = await backupOf(['b1'], ['s1']);
		// Rows here for Replace to wipe.
		getBeanStore().bulkAdd([{ ...blankBean('here'), name: 'Here' }], []);
		const shown: Shown[] = [];
		const runs: boolean[] = [];
		let backUps = 0;
		const result = await restoreFlow('wipe', {
			plan: (revive) => planNow(prepared, 'wipe', revive, new FakeLocks()),
			run: (revive, expected) => {
				runs.push(revive);
				captureMessages(new FakeLocks());
				return runRestore(prepared, 'wipe', { reviveDeleted: revive, expected }, deps(new FakeLocks()));
			},
			confirm: async (c) => {
				shown.push({
					message: choiceText(c.message, {}),
					labels: [choiceText(c.confirmLabel, { backup: 'yes' }), choiceText(c.confirmLabel, { backup: 'no' })],
					choice: c.choices?.[0],
					level: gateFor(c.action).level
				});
				const a = o.answers[shown.length - 1] ?? null;
				return a === null ? null : { backup: a === 'backup' ? 'yes' : 'no' };
			},
			backUp: async () => {
				backUps++;
				return o.backedUp ?? { ok: true, line: 'Backed up.' };
			},
			backUpTo: () => BackupDestination.File,
			say: () => {},
			...o.more
		});
		return { ...result, shown, runs, backUps };
	}

	it('Replace is one dialog: Back up first on by default, and the plan’s typed word', async () => {
		const got = await wipe({ answers: [null] });
		expect(got.shown).toHaveLength(1);
		const [d] = got.shown;
		expect(d.level).toEqual({ type: 'typed', content: 'ERASE' });
		expect(d.choice).toMatchObject({ id: 'backup', label: 'Back up first', value: 'yes' });
		expect(d.choice?.options.map((x) => x.label)).toEqual(['To a file', 'Don’t back up']);
		expect(d.labels).toEqual(['Back up, then replace', 'Replace everything']);
		// The body never repeats the typed word: the field says it.
		expect(d.message).not.toContain('ERASE');
	});

	it('Replace without a backup runs once the word is typed', async () => {
		const got = await wipe({ answers: ['replace'] });
		expect(got.backUps).toBe(0);
		expect(got.runs).toEqual([false]);
		expect(got.outcome?.kind).toBe('done');
		expect(getBeanStore().beans.map((b) => b.id)).toEqual(['b1']);
	});

	it('dismissing runs nothing and changes nothing', async () => {
		const got = await wipe({ answers: [null] });
		expect(got.runs).toEqual([]);
		expect(got.outcome).toBeNull();
		expect(got.line).toBe('Nothing was changed.');
		expect(getBeanStore().beans.map((b) => b.id)).toEqual(['here']);
	});

	it('Back up, then replace backs up first and replaces after a saved backup, with no second dialog', async () => {
		const got = await wipe({ answers: ['backup'] });
		expect(got.backUps).toBe(1);
		expect(got.shown).toHaveLength(1);
		expect(got.runs).toEqual([false]);
		expect(getBeanStore().beans.map((b) => b.id)).toEqual(['b1']);
	});

	it('a backup that failed or made nothing replaces nothing, and the report says so', async () => {
		for (const line of ['Backup failed: nothing was saved.', 'Nothing to back up yet.']) {
			const got = await wipe({ answers: ['backup', null], backedUp: { ok: false, line } });
			expect(got.runs, line).toEqual([]);
			expect(got.shown, line).toHaveLength(2);
			expect(got.shown[0].message, line).not.toContain(line);
			expect(got.shown[1].message.startsWith(`${line}\n\n`), line).toBe(true);
			expect(got.shown[1].level, 'and the word is still asked').toEqual({ type: 'typed', content: 'ERASE' });
			expect(getBeanStore().beans.map((b) => b.id)).toContain('here');
		}
	});

	it('with Drive connected, Back up first goes to Drive', async () => {
		const got = await wipe({ answers: [null], more: { backUpTo: () => BackupDestination.Drive } });
		expect(got.shown[0].choice?.options[0]?.label).toBe('To Drive');
	});

	it('a newer pick whose report opened over the gate ends this one (#425)', async () => {
		let newer = false;
		const got = await wipe({
			answers: [],
			more: {
				superseded: () => newer,
				confirm: async () => {
					newer = true;
					return { backup: 'no' };
				}
			}
		});
		expect(got.runs).toEqual([]);
		expect(got.line).toBe(OLDER_PICK);
	});

	it('a clean Merge asks nothing and runs at once', async () => {
		const prepared = await backupOf(['b1'], ['s1']);
		const asked: string[] = [];
		const { outcome } = await restoreFlow('merge', {
			plan: (revive) => planNow(prepared, 'merge', revive, new FakeLocks()),
			run: (revive, expected) => {
				captureMessages(new FakeLocks());
				return runRestore(prepared, 'merge', { reviveDeleted: revive, expected }, deps(new FakeLocks()));
			},
			confirm: async () => {
				asked.push('confirm');
				return null;
			},
			backUp: async () => ({ ok: true, line: '' }),
			backUpTo: () => BackupDestination.File,
			say: () => {}
		});
		expect(asked).toEqual([]);
		expect(outcome?.kind).toBe('done');
	});

	it('the adapter gives Replace, Erase all and a merge the core table’s gates', () => {
		const base = { title: 't', message: 'm', confirmLabel: 'Go' };
		const typed = { ...base, armMs: undefined, cancelLabel: undefined, danger: true, requireTyped: 'ERASE', typedIgnoreCase: false };
		expect(gatedOptions({ type: 'restoreReplace' }, base)).toEqual({ ...typed, gate: gateFor({ type: 'restoreReplace' }) });
		expect(gatedOptions({ type: 'eraseAll' }, base)).toEqual({ ...typed, gate: gateFor({ type: 'eraseAll' }) });
		const merge = gatedOptions({ type: 'restoreMerge' }, base);
		expect(merge.requireTyped).toBeUndefined();
		expect(merge.danger).toBe(false);
	});

	it('the plan asks at the table’s gate for its mode', async () => {
		getBeanStore().bulkAdd([{ ...blankBean('here'), name: 'Here' }], []);
		const prepared = await backupOf(['b1'], ['s1']);
		const plan = await planNow(prepared, 'wipe', false, new FakeLocks());
		expect(plan.confirm).toEqual(gateFor({ type: 'restoreReplace' }).level);
	});
});

describe('added beans, only for the same backup (DECISIONS §7)', () => {
	it('an interrupted restore A carries to A again, from a file or Drive, and not to backup B', async () => {
		const a = await backupOf(['n1'], ['s1'], () => 'n1');
		captureMessages(new FakeLocks());
		const clean = await planNow(a, 'merge', false, new FakeLocks());
		expect(clean.beans.add).toEqual(['n1']);
		const stopped = await runRestore(a, 'merge', { expected: clean }, deps(new FakeLocks(), { failAt: 'profiles' }));
		expect(stopped.kind).toBe('stopped');
		expect(readMarker()?.addedBeans).toEqual(['n1']);

		// A re-run of A: the bean it added isn't the device's own bag.
		expect((await planNow(a, 'merge', false, new FakeLocks())).shots.zeroDebit).toEqual([]);
		// The same backup from Drive: still the same backup, by its header.
		const fromDrive = prepareBackup(a.jsonl, 'crema-backup-tablet-20261108-0800.crema.zip');
		const again = await planNow(fromDrive, 'merge', false, new FakeLocks());
		expect(again.shots.zeroDebit).toEqual([]);
		// Backup B, made at another time, with that bean: for B the bag is here.
		const text = new TextDecoder().decode(a.jsonl).split('\n');
		const header = JSON.parse(text[0]) as Record<string, unknown>;
		const b = prepareBackup([JSON.stringify({ ...header, createdAt: 42 }), ...text.slice(1)].join('\n'), 'another backup');
		const forB = await planNow(b, 'merge', false, new FakeLocks());
		expect(forB.shots.zeroDebit).toEqual(['s1']);
		await runRestore(b, 'merge', { expected: forB }, deps(new FakeLocks(), { failAt: 'profiles' }));
		expect(readMarker()?.backupName).toBe('another backup');
		expect(readMarker()?.addedBeans).toEqual([]);
	});

	it('a backup is known by its header, exactly, and by its file name only without one', async () => {
		const text = new TextDecoder().decode((await backupOf(['n1'], ['s1'])).jsonl).split('\n');
		const header = JSON.parse(text[0]) as Record<string, unknown>;
		const withHeader = (over: Record<string, unknown>) =>
			[JSON.stringify({ ...header, createdAt: 1790000000000, deviceLabel: 'Tablet', appVersion: '1.2', ...over }), ...text.slice(1)].join('\n');
		const a = prepareBackup(withHeader({}), 'one name');
		expect(a.identity).toBe('[1790000000000,"Tablet","1.2"]');
		expect(prepareBackup(withHeader({}), 'another name').identity).toBe(a.identity);
		// Each field counts, not `createdAt` alone.
		expect(prepareBackup(withHeader({ createdAt: 42 }), 'one name').identity).not.toBe(a.identity);
		expect(prepareBackup(withHeader({ deviceLabel: 'Phone' }), 'one name').identity).not.toBe(a.identity);
		expect(prepareBackup(withHeader({ appVersion: '1.3' }), 'one name').identity).not.toBe(a.identity);
		// No header: the file name, and it tells two files apart.
		const headless = ['{ not a header', ...text.slice(1)].join('\n');
		expect(prepareBackup(headless, 'x.zip').identity).toBe('["file","x.zip"]');
		expect(prepareBackup(headless, 'y.zip').identity).toBe('["file","y.zip"]');
	});

	it('a restore of A from a file, cut off, then run again from Drive, keeps its debits', async () => {
		const a = await backupOf(['n1'], ['s1'], () => 'n1');
		captureMessages(new FakeLocks());
		const fromFile = prepareBackup(a.jsonl, 'crema-backup.crema.zip');
		const first = await planNow(fromFile, 'merge', false, new FakeLocks());
		await runRestore(fromFile, 'merge', { expected: first }, deps(new FakeLocks(), { failAt: 'profiles' }));
		const fromDrive = prepareBackup(a.jsonl, 'crema-backup-tablet-20261108-0800.crema.zip');
		const again = await planNow(fromDrive, 'merge', false, new FakeLocks());
		expect((await runRestore(fromDrive, 'merge', { expected: again }, deps(new FakeLocks()))).kind).toBe('done');
		expect(getHistoryStore().get('s1')?.bagDebit).toBe(18);
	});
});

describe('a damaged first line or a BOM (REVIEW-378)', () => {
	async function damagedBackup(bom: boolean) {
		const prepared = await backupOf(['b1'], ['s1']);
		const text = new TextDecoder().decode(prepared.jsonl);
		const lines = text.split('\n');
		return prepareBackup(bom ? '\uFEFF' + text : ['{ not a header', ...lines.slice(1)].join('\n'), 'damaged');
	}

	for (const bom of [false, true]) {
		it(`${bom ? 'a BOM' : 'a damaged header'}: Merge goes ahead, Replace refuses`, async () => {
			const prepared = await damagedBackup(bom);
			getBeanStore().bulkAdd([{ ...blankBean('b9'), name: 'Mine' }], []);
			const replace = await planNow(prepared, 'wipe', false, new FakeLocks());
			expect(replace.verdict).toBe(Verdict.Refused);
			const merge = await planNow(prepared, 'merge', false, new FakeLocks());
			expect(merge.verdict).toBe(Verdict.Confirm);
			captureMessages(new FakeLocks());
			const out = await runRestore(prepared, 'merge', { expected: merge }, deps(new FakeLocks()));
			expect(out.kind).toBe('done');
			expect(getBeanStore().getBean('b1')).not.toBeNull();
			expect(getHistoryStore().get('s1')).toBeDefined();
		});
	}
});

describe('the marker', () => {
	const bootDeps = (over: Partial<Parameters<typeof checkMarkerAtBoot>[0]> = {}) => {
		const deleted: string[] = [];
		return {
			deleted,
			deps: {
				restoreRunning: async () => false,
				listedShots: () => new Set(['kept']),
				listedBeans: () => new Set<string>(),
				shotsHealth: () => 'ok',
				beansHealth: () => 'ok',
				deleteSeries: async (id: string) => void deleted.push(`series:${id}`),
				deleteCapture: async (id: string) => void deleted.push(`capture:${id}`),
				deletePhoto: async (id: string) => void deleted.push(`photo:${id}`),
				...over
			}
		};
	};

	function finishing(at: number, shots: string[], photos: string[] = []): void {
		beginMarker('replace', 'b', { shots, photos }, at);
		const m = readMarker()!;
		localStorage.setItem(MARKER_KEY, JSON.stringify({ ...m, phase: 'finishing', finishingAt: at }));
	}

	it('waits an hour after finishing, then deletes only what the rows no longer list', async () => {
		finishing(1_000, ['gone', 'kept'], ['bean-gone']);
		const early = bootDeps({ now: 1_000 + DELETE_AFTER_MS - 1 });
		expect((await checkMarkerAtBoot(early.deps)).kind).toBe('waiting');
		expect(early.deleted).toEqual([]);

		const late = bootDeps({ now: 1_000 + DELETE_AFTER_MS });
		expect(await checkMarkerAtBoot(late.deps)).toEqual({ kind: 'deleted', shots: 1, photos: 1 });
		expect(late.deleted).toEqual(['series:gone', 'capture:gone', 'photo:bean-gone']);
		expect(readMarker()).toBeNull();
	});

	it('runs no deletes while the rows did not load ok, or a restore runs', async () => {
		finishing(1_000, ['gone']);
		const corrupt = bootDeps({ now: 1_000 + DELETE_AFTER_MS, shotsHealth: () => 'damaged' });
		await checkMarkerAtBoot(corrupt.deps);
		expect(corrupt.deleted).toEqual([]);
		expect(readMarker()).not.toBeNull();
		const running = bootDeps({ now: 1_000 + DELETE_AFTER_MS, restoreRunning: async () => true });
		expect((await checkMarkerAtBoot(running.deps)).kind).toBe('waiting');
		expect(running.deleted).toEqual([]);
	});

	it('an interrupted restore says so; a re-run keeps the deletes the first one owed', async () => {
		beginMarker('replace', 'Pixel backup', { shots: ['a'], photos: [] }, 1);
		expect(await checkMarkerAtBoot(bootDeps().deps)).toEqual({ kind: 'interrupted', backupName: 'Pixel backup' });
		beginMarker('replace', 'Pixel backup', { shots: ['b'], photos: [] }, 2);
		expect(readMarker()?.deletes.shots).toEqual(['a', 'b']);
	});
});

describe('nothing to back up', () => {
	it('a fresh install has nothing to back up, though its first boot filled the hot-water fields', async () => {
		resetAll();
		expect(await buildBackupJsonl()).toBeNull();
		getSettingsStore().set('weightUnit', 'oz' as never);
		expect(await buildBackupJsonl()).not.toBeNull();
	});
});

describe('the flow-calibration ledger (#673)', () => {
	const LEDGER = { machines: { '1790': { rows: [{ shotId: 'shot:1' }], nextSeq: 1, checks: {} } } };
	const MINE = { machines: { '7': { rows: [{ shotId: 'mine' }], nextSeq: 1, checks: {} } } };
	const KEY = 'crema.flow-calibration.v1';
	const KEPT = 'Flow calibration wasn’t merged. Your device kept its calibration. Try Merge again.';

	beforeEach(resetFlowCalibrationStoreForTest);
	afterEach(() => {
		resetFlowCalibrationStoreForTest();
		vi.restoreAllMocks();
	});

	async function preparedLedger() {
		getBeanStore().bulkAdd([{ ...blankBean('b1'), name: 'Bean b1' }], []);
		localStorage.setItem(KEY, JSON.stringify(LEDGER));
		const built = (await buildBackupJsonl())!;
		expect(built.jsonl).toContain('"kind":"flowCalibration"');
		resetAll();
		return prepareBackup(built.jsonl, 'test backup');
	}

	it('rides a backup and lands on an empty device, without a kept warning', async () => {
		const prepared = await preparedLedger();
		const out = await runRestore(prepared, 'merge', {}, deps(new FakeLocks()));
		expect(out).toMatchObject({ kind: 'done', flowCalibrationKept: false });
		expect(outcomeMessage(out)).not.toContain(KEPT);
		expect(JSON.parse(localStorage.getItem(KEY)!)).toEqual(LEDGER);
	});

	it('with no held seed, a merge keeps the rows, restores the other data and reports it', async () => {
		const prepared = await preparedLedger();
		vi.spyOn(console, 'warn').mockImplementation(() => undefined);
		localStorage.setItem(KEY, JSON.stringify(MINE));
		const out = await runRestore(prepared, 'merge', {}, deps(new FakeLocks()));
		expect(out).toMatchObject({ kind: 'done', flowCalibrationKept: true });
		expect(outcomeMessage(out)).toContain(KEPT);
		expect(localStorage.getItem(KEY)).toBe(JSON.stringify(MINE));
		expect(getBeanStore().beans.map((b) => b.id)).toEqual(['b1']);
		expect(readMarker()?.phase).toBe('finishing');
	});

	it('a successful merge stores both sets of rows and has no kept warning', async () => {
		const prepared = await preparedLedger();
		localStorage.setItem(KEY, JSON.stringify(MINE));
		const merged = { machines: { ...MINE.machines, ...LEDGER.machines } };
		let blob = JSON.stringify(MINE);
		const core = {
			loadFlowCalibrationJson: async () => ({ type: 'Loaded' } as const),
			flowCalibrationJson: async () => blob,
			mergeFlowCalibrationJson: vi.fn(async (incoming: string) => {
				expect(JSON.parse(incoming)).toEqual(LEDGER);
				blob = JSON.stringify(merged);
				return true;
			})
		};
		await seedFlowCalibration(core);
		const out = await runRestore(prepared, 'merge', {}, deps(new FakeLocks()));
		expect(core.mergeFlowCalibrationJson).toHaveBeenCalledOnce();
		expect(out).toMatchObject({ kind: 'done', flowCalibrationKept: false });
		expect(outcomeMessage(out)).not.toContain(KEPT);
		expect(JSON.parse(localStorage.getItem(KEY)!)).toEqual(merged);
	});

	it('a failed write still stops at settings, rather than reporting kept', async () => {
		const prepared = await preparedLedger();
		localStorage.setItem(KEY, JSON.stringify(MINE));
		const sink = { ...webSingletons().sink, flowCalibration: vi.fn(() => 'failed' as const) };
		const out = await runRestore(prepared, 'merge', {}, deps(new FakeLocks(), { singletons: sink }));
		expect(out).toMatchObject({ kind: 'stopped', at: 'settings' });
		expect(outcomeMessage(out)).not.toContain(KEPT);
		expect(sink.flowCalibration).toHaveBeenCalledWith(LEDGER, true);
		expect(localStorage.getItem(KEY)).toBe(JSON.stringify(MINE));
	});
});

describe('the deleted-shots ledger (#944, X28)', () => {
	const entry = (completedAt: number, beanName: string, deletedAt: number) => ({ completedAt, beanName, deletedAt });

	it('rides a backup, and a restore adds its entries to this device’s in either mode', async () => {
		getBeanStore().bulkAdd([{ ...blankBean('b1'), name: 'Bean b1' }], []);
		recordDeletedShots([{ completedAt: 1_700_000_123_456, beanName: 'Sample Bag' }], 20);
		const built = (await buildBackupJsonl())!;
		expect(built.jsonl).toContain('"kind":"deletedShots"');
		for (const mode of ['merge', 'wipe'] as const) {
			resetAll();
			// This device deleted the same shot later, and another one.
			recordDeletedShots(
				[
					{ completedAt: 1_700_000_123_000, beanName: 'sample bag' },
					{ completedAt: 1_700_000_999_000, beanName: 'Other Bag' }
				],
				30
			);
			const prepared = prepareBackup(built.jsonl, mode);
			// A wipe runs only on the plan the user confirmed.
			const expected = mode === 'wipe' ? await planNow(prepared, mode, false, new FakeLocks()) : undefined;
			const out = await runRestore(prepared, mode, expected ? { expected } : {}, deps(new FakeLocks()));
			expect(out.kind, mode).toBe('done');
			expect(deletedShots(), mode).toEqual([entry(1_700_000_999_000, 'other bag', 30), entry(1_700_000_123_000, 'sample bag', 30)]);
		}
		// Onto an empty ledger: the backup's entry lands.
		resetAll();
		await runRestore(prepareBackup(built.jsonl, 'empty'), 'merge', {}, deps(new FakeLocks()));
		expect(deletedShots()).toEqual([entry(1_700_000_123_000, 'sample bag', 20)]);
	});

	it('a ledger write that fails is a warning: the restore goes on (#956 review)', async () => {
		getBeanStore().bulkAdd([{ ...blankBean('b1'), name: 'Bean b1' }], []);
		recordDeletedShots([{ completedAt: 1_700_000_123_456, beanName: 'Sample Bag' }], 20);
		const built = (await buildBackupJsonl())!;
		resetAll();
		const setItem = localStorage.setItem.bind(localStorage);
		vi.spyOn(localStorage, 'setItem').mockImplementation((k: string, v: string) => {
			if (k.startsWith(DELETED_SHOT_PREFIX)) throw new DOMException('full', 'QuotaExceededError');
			setItem(k, v);
		});
		const out = await runRestore(prepareBackup(built.jsonl, 'empty'), 'merge', {}, deps(new FakeLocks()));
		vi.restoreAllMocks();
		expect(out).toMatchObject({ kind: 'done', ledgerFailed: true });
		expect(getBeanStore().beans.map((b) => b.id)).toEqual(['b1']);
	});

	it('a backup entry deleted in the future is held to the restore time (#956 review)', async () => {
		getBeanStore().bulkAdd([{ ...blankBean('b1'), name: 'Bean b1' }], []);
		recordDeletedShots([{ completedAt: 1_700_000_123_456, beanName: 'Sample Bag' }], 9_000_000_000_000);
		const built = (await buildBackupJsonl())!;
		resetAll();
		const out = await runRestore(prepareBackup(built.jsonl, 'empty'), 'merge', {}, deps(new FakeLocks(), { now: () => 1_800_000_000_000 }));
		expect(out).toMatchObject({ kind: 'done', ledgerFailed: false });
		expect(deletedShots()).toEqual([entry(1_700_000_123_000, 'sample bag', 1_800_000_000_000)]);
	});

	it('a backup without the line leaves the ledger alone', async () => {
		getBeanStore().bulkAdd([{ ...blankBean('b1'), name: 'Bean b1' }], []);
		const built = (await buildBackupJsonl())!;
		expect(built.jsonl).not.toContain('deletedShots');
		resetAll();
		recordDeletedShots([{ completedAt: 1_700_000_999_000, beanName: 'Other Bag' }], 30);
		const prepared = prepareBackup(built.jsonl, 'wipe');
		const expected = await planNow(prepared, 'wipe', false, new FakeLocks());
		expect((await runRestore(prepared, 'wipe', { expected }, deps(new FakeLocks()))).kind).toBe('done');
		expect(deletedShots()).toEqual([entry(1_700_000_999_000, 'other bag', 30)]);
	});
});
