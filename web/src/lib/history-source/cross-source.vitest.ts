/**
 * #310 R1w, "Done when": backups from both sources of the same history are
 * byte-identical. The same history: `crema-history` as the P3 store keeps it,
 * and `history.db` holding the same rows, written in the reverse order, with
 * the same `details` (SPEC §2: details stay where P3 put them).
 *
 * The walk fixes its order at its start, newest first with ties by id, as
 * the P3 store lists its rows (#466), so the lines match whatever order the
 * rows went into `history.db`.
 */
import { strFromU8, unzipSync } from 'fflate';
import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { initTestWasm } from '#lib/testing/test-init.js';
import { realSamples, realShot } from '#lib/testing/real-shots.js';
import { freshStorage } from '#lib/history/idb-test-kit.js';
import type { StoredShot } from '#lib/history/model.js';
import { buildBackupFile, buildBackupJsonl, describeBackupGaps } from '#lib/backup/index.js';
import { memorySink } from '#lib/backup/stream.js';
import { setHistorySource } from './source';
import { SqliteSource, type HistoryDbPort } from './sqlite';
import { summarize } from '#lib/history/summary.js';
import { memoryDetails, historyWasmBuilt, directPort, freshFile, makeTruth, openTruth } from './sqlite-kit';
import { p3History, sqliteOfP3 } from './cross-kit';

const realIdb = (globalThis as { indexedDB?: unknown }).indexedDB;
beforeAll(async () => {
	await initTestWasm();
});
afterAll(() => {
	(globalThis as { indexedDB?: unknown }).indexedDB = realIdb;
});
beforeEach(() => {
	freshStorage();
	vi.useFakeTimers({ toFake: ['Date'] });
	vi.setSystemTime(1_790_000_000_000);
});
afterEach(() => {
	setHistorySource(null);
	vi.useRealTimers();
});

async function fileBytes(): Promise<Uint8Array> {
	const built = (await buildBackupFile('test', { sink: memorySink(), pause: async () => {} }))!;
	const bytes = new Uint8Array(await built.file.arrayBuffer());
	await built.release();
	return bytes;
}

describe.runIf(historyWasmBuilt)('backups from both sources (#310 R1w)', () => {
	it('X42: both builders report deliberate omissions separately from unreadable rows, even with no eligible shots', async () => {
		const file = freshFile();
		await makeTruth(file);
		const db = await openTruth(file);
		const port = directPort(db);
		// Capture is not activated or exposed on web. Inject only the omitted count
		// from a synthetic authority cut; all remaining calls use the real bridge.
		const wrapped: HistoryDbPort = {
			...port,
			once: async (name, arg) => {
				const result = await port.once(name, arg);
				return (name === 'portableExportBegin' ? { ...(result as object), omittedActive: 2 } : result) as never;
			}
		};
		setHistorySource(new SqliteSource({ db: wrapped, details: memoryDetails(), summarize }));
		const text = (await buildBackupJsonl('test'))!;
		const zip = (await buildBackupFile('test', { sink: memorySink(), pause: async () => {} }))!;
		try {
			for (const c of [text.contents, zip.contents]) {
				expect(c).toMatchObject({ shots: 0, omitted: [], omittedActive: 2 });
				expect(describeBackupGaps(c)).toBe(' An in-progress recipe and its 2 linked shots were left out. Back up again after it ends.');
			}
			expect(text.jsonl).not.toContain('omittedCount');
		} finally {
			await zip.release();
			db.close();
			db.free();
		}
	});

	it('are byte-identical: the zip and the JSONL, tombstones, pins, curves and gaps alike', async () => {
		const shots = Array.from({ length: 120 }, (_, i) => {
			const s = realShot(i, i % 17 === 5 ? [] : realSamples(6, i % 60));
			if (i % 11 === 3) return { ...s, deletedAt: 1_790_000_000_000 } as StoredShot;
			if (i % 13 === 4) return { ...s, pinned: true } as StoredShot;
			if (i % 19 === 7) return { ...s, profile: null } as StoredShot;
			return s;
		});
		await p3History(shots);

		const p3Jsonl = (await buildBackupJsonl('test'))!;
		const p3File = await fileBytes();

		const { source, port } = await sqliteOfP3(7);
		setHistorySource(source);
		const sqlJsonl = (await buildBackupJsonl('test'))!;
		const sqlFile = await fileBytes();
		// Both through the walk: one walk a backup, rewound for its second pass.
		expect(port.calls.get('portableExportBegin')).toBe(2);

		expect(sqlJsonl.jsonl).toBe(p3Jsonl.jsonl);
		expect(sqlJsonl.contents).toEqual(p3Jsonl.contents);
		expect(Buffer.from(sqlFile).equals(Buffer.from(p3File))).toBe(true);
		// The history in it, as written: every live shot, with its curve.
		const lines = p3Jsonl.jsonl.split('\n').filter(Boolean).map((l) => JSON.parse(l) as { kind: string });
		expect(lines.filter((l) => l.kind === 'shot')).toHaveLength(shots.filter((s) => s.deletedAt == null).length);
		expect(p3Jsonl.contents.noCurves).toBeGreaterThan(0);

		// Portable raw run records are carried without re-encoding their bodies.
		const raw = '{ "id": "run:complete", "updatedAt": 20, "status": "complete", "future": [null, 1] }';
		await source.mergeRuns([raw]);
		const jsonl = (await buildBackupJsonl('test'))!.jsonl;
		const streamed = strFromU8(unzipSync(await fileBytes())['backup.jsonl']);
		expect(streamed).toBe(jsonl);
		const runLines = jsonl.split('\n').filter(Boolean).map((line) => JSON.parse(line)).filter((line) => line.kind === 'run');
		expect(runLines).toEqual([{ kind: 'run', rowJson: raw }]);
	}, 60_000);
});
