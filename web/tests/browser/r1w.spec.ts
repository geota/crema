/**
 * R1w in real browsers (#310 PLAN R1w, M3): a restore into `history.db`
 * across an owner change. Two tabs; the restore runs in the one that doesn't
 * own the database; the owner tab is killed between the restore's batches;
 * the restore then finishes through the next owner. No row of the backup is
 * deleted, every row the plan removes is gone, and a row the plan doesn't name
 * (one captured meanwhile) stays.
 */
import type { BrowserContext, Page } from '@playwright/test';
import type { CaptureCheckpoint, CaptureCommit, LibraryFacts } from '../../src/lib/history-db/recipe-capture.ts';
import { BASE, dbDir, expect, isAndroid, listFiles, newTruth, test, type Tab } from './fixtures.ts';

/** `history.db` in `crema-db` generation `g`, empty, made through W0's harness, then let go. */
async function makeTruth(t: Tab, g: number) {
	await newTruth(t, g, { k: 0 });
	await t.call('close', { h: 'db' });
	await t.call('uninstall', { pool: 'db' });
	await t.call('writeText', { path: `.crema-history-at-${g}-0`, text: '' });
}

async function r1w(ctx: BrowserContext, g: number, base = BASE): Promise<Page> {
	const page = await ctx.newPage();
	await page.goto(`${base}/tests/browser/r1w/index.html?g=${g}`);
	await page.waitForFunction(() => document.body.dataset.ready === '1');
	return page;
}

type Status = { health: string; ownerHere: boolean };
interface R1w {
	recipeAbortAt(phase: 'record' | 'take' | 'copy'): Promise<void>;
	recipePaused(): boolean;
	recipeEntry(): Promise<CaptureCommit | null>;
	recipeFacts(): LibraryFacts;
	recipeHeld(): Promise<number | null>;
	recipeCheckpoint(): Promise<CaptureCheckpoint | null>;
	recipeRecover(): Promise<void>;
	ordinaryAdmission(): Promise<{ ok: boolean; message?: string }>;
	ordinaryMutation(): Promise<{ ok: boolean; code?: string }>;
	ordinaryWriteProbe(): Promise<unknown>;
	status(): Status;
	until(want: Partial<Status>, ms?: number): Promise<Status>;
	seed(shots: unknown[]): Promise<unknown>;
	mergeRuns(records: string[]): Promise<void>;
	beginExport(): Promise<{ total: number }>;
	finishExport(): Promise<{ runs: string[]; passes: { id: string; metadata: { rating: number }; run?: unknown }[][] }>;
	restore(input: unknown, pauseAfter?: number): Promise<{ ok: boolean; value?: { stored: boolean }; message?: string }>;
	paused(): boolean;
	go(): void;
	rows(): Promise<Record<string, number>>;
	withDetails(ids: string[]): Promise<string[]>;
	stop(): Promise<void>;
}
const on = <T>(p: Page, f: (r: R1w, a: unknown) => T | Promise<T>, arg?: unknown): Promise<T> =>
	p.evaluate(
		([src, a]) => (0, eval)(`(${src})`)((window as unknown as { r1w: unknown }).r1w, a),
		[f.toString(), arg] as const
	) as Promise<T>;

const shot = (id: string, rating: number) => ({
	formatVersion: 3,
	id,
	completedAt: 1_790_000_000_000,
	profileName: 'R1w',
	profile: null,
	stopReason: null,
	metadata: { dose: 18, yieldOut: 36, beans: null, grinderSetting: null, notes: '', rating, tds: null, extractionYield: null },
	record: { duration: 30_000, samples: [{ elapsed: 0, sample: { sampleTime: 0, groupPressure: 9 } }] }
});

const plan = (p: Record<string, unknown>) => ({
	add: [],
	overwrite: [],
	keep: 0,
	remove: [],
	fill: [],
	zeroDebit: [],
	deletedHere: [],
	revive: [],
	notAdded: 0,
	notRevived: [],
	pinnedRemoved: 0,
	...p
});

test('a restore across an owner change deletes no row of the backup (M3)', async ({ profile, tab, gen }) => {
	const g = gen();
	const h = await tab();
	await makeTruth(h, g);
	const before = await listFiles(h, dbDir(g));
	await h.page.close();

	const a = await r1w(profile, g);
	await on(a, (r) => r.until({ health: 'ok', ownerHere: true }));
	const b = await r1w(profile, g);
	await on(b, (r) => r.until({ health: 'ok', ownerHere: false }));

	// Here: l1–l4 and s1, s2. The backup: s1, s2 (rated 5) and b1–b6. Replace removes l1–l4.
	await on(a, (r, s) => r.seed(s as unknown[]), ['l1', 'l2', 'l3', 'l4', 's1', 's2'].map((id) => shot(id, 1)));
	const backup = [shot('s1', 5), shot('s2', 5), ...['b1', 'b2', 'b3', 'b4', 'b5', 'b6'].map((id) => shot(id, 5))];
	const input = {
		plan: plan({ add: ['b1', 'b2', 'b3', 'b4', 'b5', 'b6'], overwrite: ['s1', 's2'], remove: ['l1', 'l2', 'l3', 'l4'] }),
		backup,
		backupIds: backup.map((s) => s.id),
		replace: true
	};

	// B restores; it stops after its second batch of rows has landed.
	const running = on(b, (r, i) => r.restore(i, 2), input);
	await b.waitForFunction(() => (window as unknown as { r1w: { paused(): boolean } }).r1w.paused());
	// The owner tab is killed between batches, and a shot is captured in a third tab meanwhile.
	await a.close({ runBeforeUnload: false });
	await on(b, (r) => r.until({ health: 'ok', ownerHere: true }, 40_000));
	const c = await r1w(profile, g);
	await on(c, (r) => r.until({ health: 'ok', ownerHere: false }));
	await on(c, (r, s) => r.seed(s as unknown[]), [shot('new1', 3)]);
	await on(b, (r) => r.go());
	const done = await running;
	expect(done).toMatchObject({ ok: true, value: { stored: true } });

	const rows = await on(c, (r) => r.rows());
	expect(Object.keys(rows).sort()).toEqual(['b1', 'b2', 'b3', 'b4', 'b5', 'b6', 'new1', 's1', 's2']);
	for (const s of backup) expect(rows[s.id], s.id).toBe(5);
	expect(await on(b, (r, ids) => r.withDetails(ids as string[]), Object.keys(rows))).toEqual(Object.keys(rows).sort());
	expect(await on(b, (r) => r.withDetails(['l1', 'l2', 'l3', 'l4']))).toEqual([]);

	await on(b, (r) => r.stop());
	await on(c, (r) => r.stop());
	// No OPFS file went missing.
	const h2 = await tab();
	const after = new Set((await listFiles(h2, dbDir(g))).map((e) => e.path));
	for (const e of before) expect(after, e.path).toContain(e.path);
});

test('X42: portable run and shot walks keep one cut across real tabs', async ({ profile, tab, gen }) => {
	const g = gen();
	const h = await tab();
	await makeTruth(h, g);
	await h.page.close();
	const a = await r1w(profile, g);
	await on(a, (r) => r.until({ health: 'ok', ownerHere: true }));
	const b = await r1w(profile, g);
	await on(b, (r) => r.until({ health: 'ok', ownerHere: false }));
	const raw = '{ "id": "run:example", "updatedAt": 20, "status": "partial", "future": [null, 1] }';
	const link = { runId: 'run:example', stepId: 's_example', stepNo: 1, stepCount: 1 };
	const linked = { ...shot('s1', 1), run: link };
	await on(a, (r, s) => r.seed(s as unknown[]), [linked, shot('s2', 2)]);
	await on(a, (r, runs) => r.mergeRuns(runs as string[]), [raw]);
	expect(await on(b, (r) => r.beginExport())).toEqual({ total: 2 });
	// Another tab updates the authority after the portable cut.
	await on(a, (r, runs) => r.mergeRuns(runs as string[]), [raw.replace('20', '30'), '{"id":"run:other","updatedAt":30}']);
	await on(a, (r, s) => r.seed(s as unknown[]), [{ ...shot('s1', 5), run: link }, shot('s3', 3)]);
	const result = await on(b, (r) => r.finishExport());
	expect(result.runs).toEqual([raw]);
	expect(result.passes[0].map((s) => s.id)).toEqual(['s2', 's1']);
	expect(result.passes[0][1]).toMatchObject({ metadata: { rating: 1 }, run: link });
	expect(result.passes[1]).toEqual(result.passes[0]);
	expect(await on(b, (r) => r.beginExport())).toEqual({ total: 3 });
	const next = await on(b, (r) => r.finishExport());
	expect(next.runs).toEqual([raw.replace('20', '30'), '{"id":"run:other","updatedAt":30}']);
	expect(next.passes[0].find((s) => s.id === 's1')?.metadata.rating).toBe(5);
	await on(b, (r) => r.stop());
	await on(a, (r) => r.stop());
});


// Actual OPFS journal and SQLite receipt survive termination of the holder.
// Do not use Android's real Chrome profile: this local-only journal has a
// single origin-wide name and these tests intentionally kill its holder.
test.describe('R6 ordered local capture across page death', () => {
	test.describe.configure({ mode: 'serial' });
	// WebKit shares OPFS across test profiles on some runners. Keep the
	// origin-wide recipe inbox separate from unrelated history tests.
	const recipeBase = BASE.replace('127.0.0.1', 'localhost');
	for (const phase of ['record', 'take', 'copy'] as const) {
		test(`recover exact abort from ${phase} boundary`, async ({ profile, tab, gen, browserName }, testInfo) => {
			test.skip(isAndroid(testInfo.project.name), 'isolated desktop browser profile only');
			const g = gen();
			const h = await tab(recipeBase);
			await makeTruth(h, g);
			await h.page.close();
			const a = await r1w(profile, g, recipeBase);
			await on(a, (r) => r.until({ health: 'ok', ownerHere: true }));
			void on(a, (r, p) => r.recipeAbortAt(p as 'record' | 'take' | 'copy'), phase).catch(() => {});
			await a.waitForFunction(() => (window as unknown as { r1w: R1w }).r1w.recipePaused());
			const commit = (await on(a, (r) => r.recipeEntry()))!;
			expect(commit.aborted_ground).toBeTruthy();
			// history.db takes with the write; the library's copy follows (X70).
			expect(await on(a, (r) => r.recipeHeld())).toBe(phase === 'record' ? 40 : 22);
			expect((await on(a, (r) => r.recipeFacts())).bags[0].weight.remaining).toBe(phase === 'copy' ? 22 : 40);
			const b = await r1w(profile, g, recipeBase);
			await on(b, (r) => r.until({ health: 'ok', ownerHere: false }));
			// The page may run (#1343); the history takes nothing before the change.
			expect(await on(b, (r) => r.ordinaryAdmission())).toMatchObject({ ok: true });
			expect(await on(b, (r) => r.ordinaryMutation())).toMatchObject({ ok: false, code: 'recipeBusy' });
			await on(b, (r) => r.ordinaryWriteProbe());
			expect(await on(b, (r) => r.rows())).not.toHaveProperty('ordinary-during-capture');
			await b.close();
			if (browserName === 'chromium') {
				const cdp = await profile.newCDPSession(a);
				const crashed = a.waitForEvent('crash');
				void cdp.send('Page.crash').catch(() => {});
				await crashed;
			}
			await a.close().catch(() => {});
			const next = await r1w(profile, g, recipeBase);
			await on(next, (r) => r.until({ health: 'ok', ownerHere: true }));
			expect(await on(next, (r) => r.recipeEntry())).toEqual(commit);
			const { revision } = commit.checkpoint.stamp;
			expect((await on(next, (r) => r.recipeCheckpoint()))?.stamp.revision).toBe(phase === 'record' ? revision - 1 : revision);
			// The crashed holder's lock went, not the waiting change's fence.
			expect(await on(next, (r) => r.ordinaryAdmission())).toMatchObject({ ok: true });
			expect(await on(next, (r) => r.ordinaryMutation())).toMatchObject({ ok: false, code: 'recipeBusy' });
			await on(next, (r) => r.recipeRecover());
			await on(next, (r) => r.recipeRecover());
			expect(await on(next, (r) => r.recipeEntry())).toBeNull();
			const facts = await on(next, (r) => r.recipeFacts());
			expect(facts.bags[0].weight.remaining).toBe(22);
			expect(await on(next, (r) => r.recipeHeld())).toBe(22);
			expect((await on(next, (r) => r.recipeCheckpoint()))?.stamp).toEqual(commit.checkpoint.stamp);
			expect(await on(next, (r) => r.ordinaryAdmission())).toMatchObject({ ok: true });
			await on(next, (r, row) => r.seed([row]), shot('ordinary-after-recovery', 4));
			expect(await on(next, (r) => r.rows())).toHaveProperty('ordinary-after-recovery', 4);
			await on(next, (r) => r.stop());
			await next.close();
		});
	}
});
