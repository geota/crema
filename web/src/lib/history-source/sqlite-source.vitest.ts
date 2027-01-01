/**
 * #310 R1w: the SQLite side of the backup seam over the real store (the
 * `memory-truth` test bundle on `memvfs`). The walk with its token and delete
 * hold, holds released rows first, then their details (REVIEW-468 W5-1), and the restore's merge, then
 * remove, with the wipe from `idsCreatedBefore` (M3).
 */
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { unzipSync, strFromU8 } from 'fflate';
import { detailsOf, rowOf, type DetailsRecord } from '#lib/history/history-db.js';
import type { StoredShot } from '#lib/history/model.js';
import { summarize } from '#lib/history/summary.js';
import type { ShotPlan } from '#lib/core/crema-core.js';
import { memorySink, streamBackup } from '#lib/backup/stream.js';
import { DELETE_AFTER_MS, beginMarker, checkMarkerAtBoot, finishMarker } from '#lib/restore/marker.js';
import { FakeLocks } from '#lib/testing/fake-locks.js';
import { RESTORE_LOCK } from '#lib/restore/tab-safety.js';
import { SqliteSource, type HistoryDbPort } from './sqlite';
import { apartFromRestores } from './guards';
import { ShotsMoved } from './types';
import {
	Crash,
	directPort,
	freshFile,
	historyWasmBuilt,
	makeTruth,
	memoryDetails,
	openTruth,
	rowsOf,
	type Fault
} from './sqlite-kit';

const sample = (elapsed: number) =>
	({
		elapsed,
		sample: {
			sampleTime: 0,
			groupPressure: 9,
			groupFlow: 2,
			headTemp: 92,
			mixTemp: 90,
			setMixTemp: 93,
			setHeadTemp: 93,
			setGroupPressure: 9,
			setGroupFlow: 0,
			frameNumber: 1,
			steamTemp: 0
		}
	}) as StoredShot['record']['samples'][number];

export function shot(id: string, extra: Partial<StoredShot> = {}, samples = 3): StoredShot {
	return {
		formatVersion: 3,
		id,
		completedAt: 1_790_000_000_000 + Number(id.replace(/\D/g, '') || 0) * 1000,
		profileName: 'Test',
		profile: null,
		stopReason: null,
		metadata: { dose: 18, yieldOut: 36, beans: null, grinderSetting: null, notes: id, rating: 3, tds: null, extractionYield: null },
		record: { duration: 30_000, samples: Array.from({ length: samples }, (_, i) => sample(i * 100)) },
		...extra
	} as StoredShot;
}

/** Writes `shots` as the store keeps them: details, then rows in this order. */
async function seed(port: HistoryDbPort, details: ReturnType<typeof memoryDetails>, shots: readonly StoredShot[]) {
	await details.put(shots.map(detailsOf), 'keep');
	await port.write({ kind: 'upsert', rows: shots.map((s) => ({ rowJson: JSON.stringify(rowOf(s, summarize(s))) })) });
}

async function setup(fault?: Fault) {
	const file = freshFile();
	await makeTruth(file);
	const db = await openTruth(file);
	const log: string[] = [];
	const logged: Fault = (at, n) => {
		log.push(at);
		return fault?.(at, n) ?? false;
	};
	const port = directPort(db, { fault: logged });
	const details = memoryDetails({ fault: logged });
	const source = new SqliteSource({ db: port, details, summarize, batch: 2 });
	return { file, db, port, details, source, log };
}

async function all(it: AsyncIterable<StoredShot>): Promise<StoredShot[]> {
	const out: StoredShot[] = [];
	for await (const s of it) out.push(s);
	return out;
}

/** The backup's lines: its header and its shot lines. */
function linesOf(zip: Uint8Array): { header: Record<string, number>; shots: StoredShot[] } {
	const jsonl = strFromU8(unzipSync(zip)['backup.jsonl']).split('\n').filter(Boolean).map((l) => JSON.parse(l));
	return { header: jsonl[0], shots: jsonl.filter((l) => l.kind === 'shot') };
}

async function backupOf(source: SqliteSource, during?: (pass: number, at: number) => Promise<void>) {
	const ex = await source.exportShots();
	let passN = 0;
	const shots = {
		total: ex.total,
		async *pass() {
			const p = passN++;
			let at = 0;
			for await (const s of ex.pass()) {
				await during?.(p, at++);
				yield s;
			}
		}
	};
	try {
		const built = await streamBackup(
			{ envelope: '{}', shots, createdAt: 1, appVersion: 't', deviceLabel: 't' },
			{ sink: memorySink(), batch: 2, pause: async () => {} }
		);
		return { built, bytes: new Uint8Array(await built.file.arrayBuffer()) };
	} finally {
		await ex.close();
	}
}

/** Rows by `rid`, held ones marked, from the store itself. */
async function projection(port: HistoryDbPort) {
	const page = await port.read<{ rows: { id: string; held: boolean; deletedAt: number | null }[] }>('syncProjection');
	return page.rows;
}

/** The restore marker's boot, an hour after a restore that owes `ids`, over `source`. */
async function owedDeletes(source: SqliteSource, ids: string[]) {
	localStorage.clear();
	beginMarker('replace', 'b', { shots: ids, photos: [] }, 0, [], 'b');
	finishMarker(1);
	let listed: ReadonlySet<string> = new Set();
	const found = await checkMarkerAtBoot({
		now: 1 + DELETE_AFTER_MS,
		restoreRunning: async () => {
			listed = await source.listedIds();
			return false;
		},
		listedShots: () => listed,
		listedBeans: () => new Set(),
		shotsHealth: () => 'ok',
		beansHealth: () => 'ok',
		deleteSeries: (id) => source.deleteOwed(id),
		deleteCapture: async () => {},
		deletePhoto: async () => {}
	});
	expect(found.kind).toBe('deleted');
}

describe.runIf(historyWasmBuilt)('the SQLite source (#310 R1w)', () => {
	it('run records survive an exactly-once write and a raw backup page', async () => {
		const { source, db, port } = await setup();
		try {
			const opaque = '{ "id": "run:example", "updatedAt": 20, "status": { "later": true }, "future": [null, 1] }';
			await source.mergeRuns([opaque]);
			const seq = await port.read<number>('writeSeq');
			await source.mergeRuns([opaque.replace('20', '19'), opaque.replace('later', 'equal')]);
			const ex = await source.exportShots();
			try {
				expect(await ex.runs!()).toEqual([opaque]);
			} finally {
				await ex.close();
			}
			expect(await port.read<number>('writeSeq')).toBe(seq);
		} finally {
			db.close();
			db.free();
		}
	});

	it('X42: paged raw runs and both shot passes use one cut, even when the authority changes', async () => {
		const { db, port, details, source } = await setup();
		try {
			const records = Array.from({ length: 251 }, (_, i) =>
				`{ "id": "run:${String(i).padStart(3, '0')}", "updatedAt": 20, "status": "${i % 2 ? 'partial' : 'complete'}", "future": [null, 1] }`
			);
			await source.mergeRuns(records);
			const linked = shot('s1', { run: { runId: 'run:000', stepId: 's_example', stepNo: 1, stepCount: 1 }, recipeName: 'Example', bagDebit: 18 });
			const orphan = shot('s2', { run: { ...linked.run!, runId: 'run:missing' }, recipeName: 'Orphan', bagDebit: 18 });
			await seed(port, details, [linked, orphan, shot('s3')]);
			const ex = await source.exportShots();
			try {
				// An update and a new run between cut and run page cannot leak into this backup.
				await source.mergeRuns([records[0].replace('20', '30'), '{"id":"run:new","updatedAt":30}']);
				await seed(port, details, [shot('s4')]);
				await port.write({ kind: 'upsert', rows: [{ rowJson: JSON.stringify(rowOf({ ...linked, run: undefined }, summarize(linked))) }] });
				expect(await ex.runs!()).toEqual(records);
				const one = await all(ex.pass());
				expect(one.map((s) => s.id)).toEqual(['s3', 's2', 's1']);
				expect(one[1]).toMatchObject({ run: orphan.run, bagDebit: 18 });
				expect(one[2]).toMatchObject({ run: linked.run, bagDebit: 18 });
				expect(await all(ex.pass())).toEqual(one);
			} finally {
				await ex.close();
			}
			const next = await source.exportShots();
			try {
				expect(next.total).toBe(4);
				expect(await next.runs!()).toHaveLength(252);
			} finally {
				await next.close();
			}
		} finally {
			db.close();
			db.free();
		}
	});

	// A restore that stops logs why; these stop it on purpose.
	beforeEach(() => void vi.spyOn(console, 'error').mockImplementation(() => {}));
	it('exports every live shot whole, newest first, the same in both passes', async () => {
		const { port, details, source } = await setup();
		const shots = ['s1', 's2', 's3', 's4', 's5'].map((id) => shot(id));
		await seed(port, details, [...shots, shot('s6', { deletedAt: 5 } as Partial<StoredShot>)]);
		expect(await source.countLive()).toBe(5);
		expect(source.liveCount()).toBe(5);
		const ex = await source.exportShots();
		expect(ex.total).toBe(5);
		const one = await all(ex.pass());
		const two = await all(ex.pass());
		await ex.close();
		expect(one.map((s) => s.id)).toEqual(['s5', 's4', 's3', 's2', 's1']);
		expect(two).toEqual(one);
		// Whole: the details are back on each row.
		expect(one[2]).toEqual({ ...shots[2], profile: null });
		expect(one[2].record.samples).toHaveLength(3);
	});

	it('a delete during the export is held: hidden, still written, then removed, the row before its details', async () => {
		const { port, details, source, log } = await setup();
		await seed(port, details, ['s1', 's2', 's3', 's4', 's5'].map((id) => shot(id)));
		const { bytes } = await backupOf(source, async (pass, at) => {
			if (pass !== 0 || at !== 1) return;
			// The user deletes s2, which this walk hasn't reached.
			await port.write({ kind: 'delete', ids: ['s2'] });
			expect(await port.read('get', ['s2'])).toEqual([]);
			expect((await projection(port)).find((r) => r.id === 's2')?.held).toBe(true);
			expect(details.map.has('s2')).toBe(true);
		});
		const { header, shots } = linesOf(bytes);
		expect(shots.map((s) => s.id)).toEqual(['s5', 's4', 's3', 's2', 's1']);
		expect(header.shotCount).toBe(5);
		expect(shots.find((s) => s.id === 's2')!.record.samples).toHaveLength(3);
		// After the walk: gone, the row (only if still held), then its details.
		expect((await projection(port)).map((r) => r.id)).toEqual(['s1', 's3', 's4', 's5']);
		expect(details.map.has('s2')).toBe(false);
		const release = log.lastIndexOf('deleteHeld');
		expect(release).toBeGreaterThan(-1);
		expect(log.indexOf('details:delete', release)).toBeGreaterThan(release);
	});

	it('the header count equals the lines, whatever is written during the walk', async () => {
		const { port, details, source } = await setup();
		await seed(port, details, ['s1', 's2', 's3', 's4', 's5', 's6'].map((id) => shot(id)));
		const { built, bytes } = await backupOf(source, async (pass, at) => {
			if (pass === 0 && at === 0) {
				await port.write({ kind: 'delete', ids: ['s1', 's6'] });
				await seed(port, details, [shot('s7')]);
				await port.write({ kind: 'upsert', rows: [{ rowJson: JSON.stringify(rowOf(shot('s3', { metadata: { ...shot('s3').metadata, rating: 5 } }), summarize(shot('s3')))) }] });
			}
			if (pass === 1 && at === 2) await port.write({ kind: 'delete', ids: ['s2'] });
		});
		const { header, shots } = linesOf(bytes);
		expect(header.shotCount).toBe(shots.length);
		expect(built.shotsWritten).toBe(shots.length);
		// The portable cut fixes both membership and row data. The edit and new shot wait for the next backup.
		expect(shots.map((s) => s.id)).toEqual(['s6', 's5', 's4', 's3', 's2', 's1']);
		expect(shots.find((s) => s.id === 's3')!.metadata.rating).toBe(3);
		expect((await projection(port)).map((r) => r.id)).toEqual(['s3', 's4', 's5', 's7']);
	});

	it('a walk step lost or run twice fails the backup rather than skipping shots', async () => {
		const { db, details, port: p0 } = await setup();
		await seed(p0, details, ['s1', 's2', 's3', 's4', 's5'].map((id) => shot(id)));
		// A port whose third `exportNext` runs twice on the owner: its first answer is the one kept.
		const port = directPort(db);
		let n = 0;
		const twice: HistoryDbPort = {
			...port,
			once: async (name, arg) => {
				const v = await port.once(name, arg);
				if (name === 'exportNext' && ++n === 2) await port.once(name, arg);
				return v as never;
			}
		};
		const source = new SqliteSource({ db: twice, details, summarize, batch: 2 });
		await expect(backupOf(source)).rejects.toBeInstanceOf(ShotsMoved);
	});

	it('a crash in a hold’s release never leaves a row without its curve; the next open finishes it', async () => {
		for (const crashAt of ['deleteHeld', 'details:delete'] as const) {
			let armed = false;
			const { file, db, port, details, source } = await setup((at) => armed && at === crashAt);
			await seed(port, details, ['s1', 's2', 's3'].map((id) => shot(id)));
			const ex = await source.exportShots();
			await all(ex.pass());
			await port.write({ kind: 'delete', ids: ['s2'] });
			await all(ex.pass());
			armed = true;
			await ex.close(); // the release crashes
			armed = false;
			const after = await projection(port);
			if (crashAt === 'deleteHeld') {
				// Before the rows: both stay, the row held and hidden.
				expect(after.find((r) => r.id === 's2')?.held).toBe(true);
				expect(await port.read('get', ['s2'])).toEqual([]);
				expect(details.map.has('s2')).toBe(true);
			} else {
				// After the row: details with no row, which is harmless (SPEC §2).
				expect(after.some((r) => r.id === 's2')).toBe(false);
				expect(details.map.has('s2')).toBe(true);
			}
			// The next open (another owner): its first release finishes a held row.
			db.close();
			db.free();
			const again = await openTruth(file);
			const next = new SqliteSource({ db: directPort(again), details, summarize, batch: 2 });
			expect(await next.settleHolds()).toBe(crashAt === 'deleteHeld' ? 1 : 0);
			expect((await projection(directPort(again))).map((r) => r.id)).toEqual(['s1', 's3']);
			if (crashAt === 'deleteHeld') expect(details.map.has('s2')).toBe(false);
			again.close();
			again.free();
		}
	});

	it('P1 (REVIEW-468 W5-1): a held row upserted back during its release keeps its row and its curve', async () => {
		// The upsert (details first, then the row, as every writer does) lands
		// after each of the release's calls in turn.
		for (const after of ['releaseHolds', 'deleteHeld', 'syncRows'] as const) {
			const { db, port, details } = await setup();
			await seed(port, details, ['s1', 's2', 's3'].map((id) => shot(id)));
			const other = directPort(db);
			let armed = false;
			const back = () => seed(other, details, [shot('s2', { metadata: { ...shot('s2').metadata, rating: 5 } })]);
			const racing: HistoryDbPort = {
				...port,
				once: async (name, arg) => {
					const v = await port.once(name, arg);
					if (name === after && armed) {
						armed = false;
						await back();
					}
					return v as never;
				},
				read: async (name, arg) => {
					const v = await port.read(name, arg);
					if (name === after && armed) {
						armed = false;
						await back();
					}
					return v as never;
				}
			};
			const source = new SqliteSource({ db: racing, details, summarize, batch: 2 });
			const ex = await source.exportShots();
			await port.write({ kind: 'delete', ids: ['s2'] });
			await all(ex.pass());
			await all(ex.pass());
			armed = true;
			await ex.close();
			expect(armed, after).toBe(false);
			// The row is back, live, with its curve, and the next backup writes it whole.
			expect((await rowsOf(port)).get('s2'), after).toMatchObject({ metadata: { rating: 5 } });
			expect((await projection(port)).find((r) => r.id === 's2')?.held, after).toBe(false);
			expect(details.map.get('s2')?.samples, after).toHaveLength(3);
			const { shots } = linesOf((await backupOf(new SqliteSource({ db: port, details, summarize }))).bytes);
			expect(shots.find((s) => s.id === 's2')?.record.samples, after).toHaveLength(3);
		}
	});

	it('a release waits out a restore: under `crema-restore`, or not at all', async () => {
		const { port, details } = await setup();
		await seed(port, details, ['s1', 's2'].map((id) => shot(id)));
		const locks = new FakeLocks();
		const source = new SqliteSource({ db: port, details, summarize, apartFromRestores: apartFromRestores(locks) });
		const ex = await source.exportShots();
		await port.write({ kind: 'delete', ids: ['s2'] });
		const unlock = await locks.hold(RESTORE_LOCK);
		await ex.close();
		// A restore runs: the hold stays for later.
		expect((await projection(port)).find((r) => r.id === 's2')?.held).toBe(true);
		expect(details.map.has('s2')).toBe(true);
		unlock();
		await new Promise((r) => setTimeout(r, 0));
		expect(await source.settleHolds()).toBe(1);
		expect((await projection(port)).map((r) => r.id)).toEqual(['s1']);
		expect(details.map.has('s2')).toBe(false);
	});

	describe('restore: merge, then remove (M3)', () => {
		const plan = (p: Partial<ShotPlan>): ShotPlan => ({
			add: [],
			overwrite: [],
			keep: 0,
			remove: [],
			fill: [],
			zeroDebit: [],
			deletedHere: [],
			deletedLeftOut: [],
			revive: [],
			notAdded: 0,
			notRevived: [],
			pinnedRemoved: 0,
			...p
		});
		/** Here: l1–l4 and shared s1, s2; the backup: s1, s2 (newer), b1–b3. Replace removes l1–l4. */
		const local = () => ['l1', 'l2', 'l3', 'l4', 's1', 's2'].map((id) => shot(id));
		const backup = () => [shot('s1', { metadata: { ...shot('s1').metadata, rating: 5 } }), shot('s2', { metadata: { ...shot('s2').metadata, rating: 5 } }), shot('b1'), shot('b2'), shot('b3')];
		const replacePlan = () => plan({ add: ['b1', 'b2', 'b3'], overwrite: ['s1', 's2'], remove: ['l1', 'l2', 'l3', 'l4'] });
		const input = () => ({ plan: replacePlan(), backup: backup(), backupIds: new Set(backup().map((s) => s.id)), replace: true });

		it.each([false, true])('stale restore cannot reattach a detached shot (replace=%s)', async (replace) => {
			const { port, details, source } = await setup();
			const run = { runId: 'run:example', stepId: 's_example', stepNo: 1, stepCount: 1 };
			const old = {
				id: run.runId, recipeId: 'recipe:example', recipeName: 'Example drink', recipe: { v: 99 },
				startedAt: 10, endedAt: 20, updatedAt: 20, status: 'complete',
				parts: [{ kind: 'shot', stepId: run.stepId, status: 'done', shotId: 's1' }]
			};
			const linked = shot('s1', { run, recipeName: old.recipeName, bagDebit: 18 });
			await seed(port, details, [linked]);
			await source.mergeRuns([JSON.stringify(old)]);
			const detached = {
				...old, status: 'partial', updatedAt: 30,
				parts: [{ ...old.parts[0], status: 'notRun', shotId: null, detachedShotId: linked.id }]
			};
			await source.mergeRuns([JSON.stringify(detached)]);
			await source.mergeRuns([JSON.stringify(old)]);
			const incoming = { ...linked, metadata: { ...linked.metadata, rating: 5 } };
			expect(await source.restoreShots({
				plan: replace ? plan({ overwrite: [linked.id] }) : plan({ keep: 1 }),
				backup: [incoming], backupIds: new Set([linked.id]), replace
			})).toEqual({ stored: true, curvesFailed: 0 });
			const retained = (await rowsOf(port)).get(linked.id) as StoredShot;
			expect(retained.run).toBeUndefined();
			expect(retained.recipeName).toBeUndefined();
			expect(retained.bagDebit).toBe(18);
			expect(retained.metadata.rating).toBe(replace ? 5 : 3);
			const ex = await source.exportShots();
			try {
				expect(await ex.runs!()).toEqual([JSON.stringify(detached)]);
			} finally {
				await ex.close();
			}
		});

		it('replaces: backup rows win, the plan’s removes go, details with them', async () => {
			const { port, details, source } = await setup();
			await seed(port, details, local());
			expect(await source.restoreShots(input())).toEqual({ stored: true, curvesFailed: 0 });
			const rows = await rowsOf(port);
			expect([...rows.keys()].sort()).toEqual(['b1', 'b2', 'b3', 's1', 's2']);
			expect((rows.get('s1') as StoredShot).metadata.rating).toBe(5);
			expect([...details.map.keys()].sort()).toEqual(['b1', 'b2', 'b3', 's1', 's2']);
		});

		it.each([true, false])('the shots to match: a Replace takes the backup’s, a Merge keeps those here (replace %s)', async (replace) => {
			for (const stopAt of [null, 'write:restore', 'write:restoreMarks', 'write:delete']) {
				const ctl = { armed: false };
				const { port, details, source } = await setup((a) => ctl.armed && a === stopAt);
				const at = (profileId: string) => ({ profileId });
				await seed(port, details, [shot('l1', at('p1')), shot('s2', at('p2'))]);
				expect(await port.write({ kind: 'markToMatch', shotId: 'l1', on: true })).toMatchObject({ outcome: 'done' });
				// `s2` is here already: a Merge's plan leaves it out, and its mark counts.
				const input = {
					plan: plan({ add: ['b1'], overwrite: replace ? ['s2'] : [], remove: replace ? ['l1'] : [] }),
					backup: [shot('b1', at('p1')), ...(replace ? [shot('s2', at('p2'))] : [])],
					backupIds: new Set(['b1', 's2']),
					marks: ['b1', 's2', 'no-line'],
					replace
				};
				const marks = async () => (await port.read<string[]>('matchMarks')).sort();
				if (stopAt && (replace || stopAt !== 'write:delete')) {
					ctl.armed = true;
					expect((await source.restoreShots(input)).stored).toBe(false);
					ctl.armed = false;
					expect(await marks(), `stopped at ${stopAt}`).toEqual(stopAt === 'write:delete' ? ['b1', 's2'] : ['l1']);
				}
				expect((await source.restoreShots(input)).stored).toBe(true);
				const want = replace ? ['b1', 's2'] : ['l1', 's2'];
				expect(await marks(), `${stopAt}`).toEqual(want);
				const rows = await rowsOf(port);
				for (const id of want) expect((rows.get(id) as StoredShot).pinned, id).toBe(true);
				const ex = await source.exportShots();
				expect((await ex.marks!()).sort()).toEqual(want);
				await ex.close();
			}
		});

		it('a backup with no shots leaves the marks, and one from before marks clears them on Replace', async () => {
			const { port, details, source } = await setup();
			await seed(port, details, [shot('l1', { profileId: 'p1' })]);
			await port.write({ kind: 'markToMatch', shotId: 'l1', on: true });
			const none = { plan: plan({ add: [], remove: [] }), backup: [], replace: true };
			await source.restoreShots({ ...none, backupIds: new Set() });
			expect(await port.read('matchMarks')).toEqual(['l1']);
			await source.restoreShots({ ...none, backupIds: new Set(['l1']) });
			expect(await port.read('matchMarks')).toEqual([]);
		});

		it('a crash at every batch leaves the union, and running it again finishes it', async () => {
			const steps = ['restoreBegin', 'get', 'details:put', 'write:upsert', 'write:restoreMarks', 'idsCreatedBefore', 'write:delete', 'details:delete'];
			for (const at of steps) {
				for (let k = 1; k <= 3; k++) {
					const ctl = { armed: false, seen: 0 };
					const { port, details, source, log } = await setup((a) => ctl.armed && a === at && ++ctl.seen === k);
					await seed(port, details, local());
					const from = log.length;
					ctl.armed = true;
					const first = await source.restoreShots(input());
					ctl.armed = false;
					const ran = log.slice(from);
					const rows = await rowsOf(port);
					const what = `${at}#${k}`;
					// No row the plan doesn't remove is ever gone, and a row is never without its details.
					for (const id of ['s1', 's2']) expect(rows.has(id), `${what} ${id}`).toBe(true);
					for (const id of rows.keys()) expect(details.map.has(id), `${what} details of ${id}`).toBe(true);
					// Stopped before any of the wipe landed: the union.
					const wiped = ran.filter((a) => a === 'write:delete').length - (at === 'write:delete' && !first.stored ? 1 : 0);
					if (wiped === 0) for (const id of ['l1', 'l2', 'l3', 'l4']) expect(rows.has(id), `${what} ${id}`).toBe(true);
					expect(await source.restoreShots(input())).toEqual({ stored: true, curvesFailed: 0 });
					expect([...(await rowsOf(port)).keys()].sort(), what).toEqual(['b1', 'b2', 'b3', 's1', 's2']);
					expect((await rowsOf(port)).get('s1')).toMatchObject({ metadata: { rating: 5 } });
					// Details a crash left after a row's delete are the marker's to remove,
					// an hour on, once no row lists them (restore/marker.ts).
					const left = [...details.map.keys()].filter((id) => !['b1', 'b2', 'b3', 's1', 's2'].includes(id));
					for (const id of left) expect(['l1', 'l2', 'l3', 'l4'], what).toContain(id);
					await owedDeletes(source, ['l1', 'l2', 'l3', 'l4']);
					expect([...details.map.keys()].sort(), what).toEqual(['b1', 'b2', 'b3', 's1', 's2']);
				}
			}
		});

		it('a shot captured during the restore survives the wipe', async () => {
			const { db, port, details } = await setup();
			await seed(port, details, local());
			const other = directPort(db);
			let captured = false;
			const during: HistoryDbPort = {
				...port,
				write: async (w) => {
					// Another tab's capture lands between the merge and the wipe.
					if (w.kind === 'delete' && !captured) {
						captured = true;
						await seed(other, details, [shot('new1')]);
					}
					return port.write(w);
				}
			};
			const source = new SqliteSource({ db: during, details, summarize, batch: 2 });
			expect((await source.restoreShots(input())).stored).toBe(true);
			expect(captured).toBe(true);
			expect([...(await rowsOf(port)).keys()].sort()).toEqual(['b1', 'b2', 'b3', 'new1', 's1', 's2']);
			expect(details.map.has('new1')).toBe(true);
		});

		it('P3 (REVIEW-468 W5-2): an id the wipe removes, made again before its details go, keeps them', async () => {
			// The new row lands after each of the wipe's later calls in turn.
			for (const after of ['write:delete', 'syncRows'] as const) {
				const { db, port, details } = await setup();
				await seed(port, details, ['l1', 's1'].map((id) => shot(id)));
				const other = directPort(db);
				let armed = false;
				const again = () => seed(other, details, [shot('l1', { metadata: { ...shot('l1').metadata, notes: 'again' } })]);
				const during: HistoryDbPort = {
					...port,
					write: async (w) => {
						const v = await port.write(w);
						if (after === 'write:delete' && w.kind === 'delete' && !armed) {
							armed = true;
							await again();
						}
						return v;
					},
					read: async (name, arg) => {
						const v = await port.read(name, arg);
						if (after === 'syncRows' && name === 'syncRows' && !armed) {
							armed = true;
							await again();
						}
						return v as never;
					}
				};
				const source = new SqliteSource({ db: during, details, summarize, batch: 2 });
				const r = await source.restoreShots({ plan: plan({ overwrite: ['s1'], remove: ['l1'] }), backup: [shot('s1')], backupIds: new Set(['s1']), replace: true });
				expect(r.stored, after).toBe(true);
				expect(armed, after).toBe(true);
				expect((await rowsOf(port)).get('l1'), after).toMatchObject({ metadata: { notes: 'again' } });
				expect(details.map.get('l1')?.samples, after).toHaveLength(3);
			}
		});

		it('never removes a backup row, even one the plan names, nor a row it doesn’t name', async () => {
			const { port, details, source } = await setup();
			await seed(port, details, local());
			const p = replacePlan();
			p.remove = ['l1', 'l2', 's1'];
			expect((await source.restoreShots({ ...input(), plan: p })).stored).toBe(true);
			expect([...(await rowsOf(port)).keys()].sort()).toEqual(['b1', 'b2', 'b3', 'l3', 'l4', 's1', 's2']);
		});

		it('merges: fills a row with no curve from the backup, keeps the row’s own fields', async () => {
			const { port, details, source } = await setup();
			const flat = shot('s1', { metadata: { ...shot('s1').metadata, notes: 'mine' } }, 0);
			await seed(port, details, [flat]);
			const b = shot('s1', { metadata: { ...shot('s1').metadata, notes: 'theirs' } });
			const r = await source.restoreShots({ plan: plan({ fill: ['s1'], keep: 1 }), backup: [b], backupIds: new Set(['s1']), replace: false });
			expect(r.stored).toBe(true);
			const row = (await rowsOf(port)).get('s1') as StoredShot & { summary: { sampleCount: number } };
			expect(row.metadata.notes).toBe('mine');
			expect(row.summary.sampleCount).toBe(3);
			expect((details.map.get('s1') as DetailsRecord).samples).toHaveLength(3);
		});

		it('a restore whose writes fail says so, and leaves what was there', async () => {
			const { port, details } = await setup();
			await seed(port, details, local());
			const failing = new SqliteSource({ db: { ...port, write: async () => Promise.reject(new Crash('full')) }, details, summarize });
			expect(await failing.restoreShots(input())).toEqual({ stored: false, curvesFailed: 0 });
			expect([...(await rowsOf(port)).keys()].sort()).toEqual(['l1', 'l2', 'l3', 'l4', 's1', 's2']);
		});
	});

	it('the planner’s rows: tombstones and held rows deleted, pins and unknown counts as stored', async () => {
		const { port, details, source } = await setup();
		await seed(port, details, [shot('a', { pinned: true }), shot('b', {}, 0), shot('c', { deletedAt: 9 } as Partial<StoredShot>), shot('d')]);
		const ex = await source.exportShots();
		await port.write({ kind: 'delete', ids: ['d'] });
		const local = await source.localShots();
		await ex.close();
		expect(local).toEqual([
			{ id: 'a', hasSamples: true, pinned: true, deleted: false },
			{ id: 'b', hasSamples: false, pinned: false, deleted: false },
			{ id: 'c', hasSamples: true, pinned: false, deleted: true },
			{ id: 'd', hasSamples: true, pinned: false, deleted: true }
		]);
	});
});
