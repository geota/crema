/**
 * #310 R1w: `backup/cross-shell.vitest.ts`'s cases, with the history in
 * `history.db` behind the seam. That file stays as it is and runs on the P3
 * store; this one runs its fixtures through the SQLite source: a backup from
 * either shell restores, and the web fixture comes out of the walk byte for
 * byte.
 */
import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { initTestWasm } from '#lib/testing/test-init.js';
import { getBeanStore, blankBean, blankRoaster } from '#lib/bean/index.js';
import { getProfileStore } from '#lib/profiles/index.js';
import { blankProfile } from '#lib/profiles/model.js';
import { getSettingsStore } from '#lib/settings/index.js';
import { getRecipeStore } from '#lib/brew/recipes.svelte.js';
import { getCustomMethodStore } from '#lib/brew/custom-methods.svelte.js';
import { BrewMethodStyle } from '#lib/core/crema-core.js';
import { HistoryDb } from '#lib/history/history-db.js';
import { freshStorage } from '#lib/history/idb-test-kit.js';
import { keepHistoryLive } from '#lib/history/live.svelte.js';
import { getHistoryStore } from '#lib/history/store.svelte.js';
import type { StoredShot } from '#lib/history/model.js';
import { summarize } from '#lib/history/summary.js';
import { buildBackupJsonl, restoreBackup, type RestoreSummary } from '#lib/backup/index.js';
import { getHistorySource, setHistorySource } from './source';
import { PlanCode } from '#lib/core/crema-core.js';
import { RECIPE_JOURNAL_NAME } from '#lib/history-db/recipe-capture.js';
import { SqliteSource } from './sqlite';
import { idbDetails } from './details';
import { directPort, freshFile, historyWasmBuilt, makeTruth, openTruth, rowsOf } from './sqlite-kit';
import { sqliteOfP3 } from './cross-kit';
import { SAMPLE } from '#lib/state/local-recipe-kit.js';

const FIXTURES = resolve(process.cwd(), '../core/de1-domain/tests/fixtures/backup');
const fixture = (name: string): string => readFileSync(resolve(FIXTURES, name), 'utf8');

const realIdb = (globalThis as { indexedDB?: unknown }).indexedDB;
beforeAll(async () => {
	await initTestWasm();
	// A restore needs the live bags delivered: these tests' history takes them.
	keepHistoryLive({ store: { loaded: false, health: 'loading', setLive: async () => true }, live: () => ({ beans: [], methods: [] }) });
});
afterAll(() => {
	(globalThis as { indexedDB?: unknown }).indexedDB = realIdb;
});

function resetAll(): void {
	getBeanStore().clearAll();
	getProfileStore().clearAllCustom();
	getSettingsStore().reset();
	getRecipeStore().applyBackup([], null, true);
	getCustomMethodStore().applyBackup([], true);
	localStorage.clear();
}

/** An empty `history.db` behind the seam, its details in a `crema-history` the P3 store made. */
async function emptySqlite() {
	await getHistoryStore().whenReady();
	// Stage 2 finds `crema-history` there: its `details` stay where P3 put them.
	const made = new HistoryDb({ expectExisting: () => false });
	await made.open();
	made.close();
	const file = freshFile();
	await makeTruth(file);
	const port = directPort(await openTruth(file));
	const details = idbDetails(new HistoryDb({ expectExisting: () => true }));
	const source = new SqliteSource({ db: port, details, summarize });
	setHistorySource(source);
	return { port, details };
}

function counts({ outcome }: RestoreSummary) {
	if (outcome.kind !== 'done') throw new Error(`restore ${outcome.kind} ${JSON.stringify(outcome).slice(0, 300)}`);
	const p = outcome.plan;
	return {
		beans: p.beans.add.length,
		roasters: p.roasters.add.length,
		shots: p.shots.add.length,
		profiles: p.profiles.add.length,
		recipes: p.recipes.add.length,
		customMethods: p.customMethods.add.length,
		settingsApplied: outcome.settingsApplied
	};
}

function sample(elapsed: number, groupPressure: number): StoredShot['record']['samples'][number] {
	return {
		elapsed,
		sample: {
			sampleTime: 0,
			groupPressure,
			groupFlow: 2,
			headTemp: 92,
			mixTemp: 90,
			setMixTemp: 93,
			setHeadTemp: 93,
			setGroupPressure: 9,
			setGroupFlow: 0,
			frameNumber: 1,
			steamTemp: 0
		},
		scaleWeight: 10
	} as StoredShot['record']['samples'][number];
}

/** `cross-shell.vitest.ts`'s seed, behind `web-backup.crema.jsonl`. */
function seed(): void {
	const roaster = blankRoaster('Sey', 'roaster:web-1');
	const bean = {
		...blankBean('bean:web-1'),
		name: 'Gesha Village',
		roasterId: roaster.id,
		roastedOn: '2026-09-01',
		frozenOn: '2026-09-05',
		defrostedOn: '2026-09-20',
		tags: ['comp'],
		bagSize: 250,
		remaining: 180
	};
	getBeanStore().bulkAdd([bean], [roaster]);
	getHistoryStore().insertPulled({
		formatVersion: 3,
		id: 'shot:web-1',
		completedAt: 1_790_000_000_000,
		profileName: 'My Web Profile',
		profile: null,
		stopReason: null,
		metadata: {
			dose: 18,
			yieldOut: 36,
			beans: null,
			grinderSetting: '2.5',
			notes: 'from web',
			rating: 4,
			tds: null,
			extractionYield: null
		},
		record: { duration: 28_000, samples: [sample(0, 2), sample(1_000, 9)] },
		bean: {
			beanId: bean.id,
			name: bean.name,
			roasterName: 'Sey',
			roastedOn: '2026-09-01',
			roastLevel: 4,
			tags: ['comp'],
			grinderSetting: '2.5'
		},
		bagDebit: 12.5
	});
	getProfileStore().save({ ...blankProfile(), name: 'My Web Profile' });
	getSettingsStore().set('tempUnit', 'F');
	getSettingsStore().set('maxShotDurationS', 90);
	getCustomMethodStore().create({
		label: 'ORB',
		style: BrewMethodStyle.Percolation,
		icon: null,
		seedDoseG: null,
		seedWaterG: null,
		seedTempC: null
	});
	const recipes = getRecipeStore();
	recipes.saveEdit(recipes.duplicate('builtin:hoffmann-ultimate-v60')!);
}

describe.runIf(historyWasmBuilt)('cross-shell backup restore on history.db (F11a, #310 R1w)', () => {
	beforeEach(() => {
		freshStorage();
		resetAll();
	});
	afterEach(() => {
		setHistorySource(null);
		vi.useRealTimers();
	});

	it('writes the web fixture’s backup byte for byte from the walk', async () => {
		vi.useFakeTimers({ toFake: ['Date'] });
		vi.setSystemTime(1_790_000_000_000);
		seed();
		await getHistoryStore().flushed();
		const p3 = (await buildBackupJsonl('fixture'))!.jsonl;
		const { source } = await sqliteOfP3();
		setHistorySource(source);
		const walked = (await buildBackupJsonl('fixture'))!.jsonl;
		expect(walked).toBe(p3);
		// The shot line is the fixture's: the seed's profiles and recipes take new ids each run.
		const shotLine = (jsonl: string) => jsonl.split('\n').find((l) => l.includes('"kind":"shot"'));
		expect(shotLine(walked)).toBe(shotLine(fixture('web-backup.crema.jsonl')));
	});

	it('restores an Android backup', async () => {
		const { port, details } = await emptySqlite();
		const summary = counts(await restoreBackup(fixture('android-backup.crema.jsonl'), 'wipe'));
		expect(summary).toMatchObject({
			beans: 1,
			roasters: 1,
			shots: 1,
			profiles: 1,
			recipes: 1,
			customMethods: 1,
			settingsApplied: true
		});

		const bean = getBeanStore().getBean('bean:android-1')!;
		expect(bean.name).toBe('Halo Hambela');
		expect(bean.roasterId).toBe('roaster:android-1');

		const row = (await rowsOf(port)).get('shot:android-1') as StoredShot & { summary: { sampleCount: number } };
		expect(row.metadata.dose).toBe(18);
		expect(row.metadata.yieldOut).toBe(36);
		expect(row.metadata.notes).toBe('from Android');
		expect(row.bean?.name).toBe('Halo Hambela');
		expect(row.bean?.beanId).toBe('bean:android-1');
		expect(row.brewTempTarget).toBe(93);
		expect(row.bagDebit).toBe(10.5);
		expect(row.summary.sampleCount).toBe(2);
		const d = (await details.get(['shot:android-1'])).get('shot:android-1')!;
		expect(d.samples).toHaveLength(2);
		expect(d.samples[1].sample.groupPressure).toBe(9);
		// Nothing went to the P3 store's rows.
		expect(getHistoryStore().get('shot:android-1')).toBeUndefined();

		expect(getProfileStore().get('profile:android-fixture')?.name).toBe('Android Fixture Profile');
		expect(getCustomMethodStore().get('custom:android-orb')?.label).toBe('ORB');
		expect(getRecipeStore().get('recipe:android-copy')?.name).toBe('Android V60');
		expect(getSettingsStore().current.tempUnit).toBe('F');
		expect(getSettingsStore().current.maxShotDurationS).toBe(90);
	});

	it('backs up a natively captured row whole and restores its curve (#1033 W1)', async () => {
		const { port } = await emptySqlite();
		// A real local capture: the core's own unowned row, curve inline.
		const { CremaBridge, NotificationSource, recipeEntryUnownedJson } = await import('#lib/wasm/de1_wasm.js');
		const core = new CremaBridge();
		let rowJson: string;
		try {
			core.on_notification(NotificationSource.De1State, new Uint8Array([2, 0]), 0);
			core.recipe_set_local_capture(true);
			core.on_notification(NotificationSource.De1State, new Uint8Array([4, 5]), 1000);
			core.on_notification(NotificationSource.De1ShotSample, SAMPLE, 1250);
			const out = JSON.parse(core.on_notification(NotificationSource.De1State, new Uint8Array([2, 0]), 13_000)) as { events: { type: string; content?: { recipe_capture?: number } }[] };
			const capture = out.events.find((e) => e.type === 'ShotCompleted')?.content?.recipe_capture;
			rowJson = recipeEntryUnownedJson(core.recipe_head_entry_json(capture, JSON.stringify({ completedAt: 1_790_000_000_000 })));
		} finally { core.free(); }
		const native = JSON.parse(rowJson) as StoredShot;
		expect(native.record.samples).toHaveLength(1);
		await port.write({ kind: 'upsert', rows: [{ rowJson }] });
		const jsonl = (await buildBackupJsonl('test'))!.jsonl;
		const line = jsonl.split('\n').find((l) => l.includes(native.id))!;
		const exported = JSON.parse(line) as { shot?: StoredShot } & Partial<StoredShot>;
		const shot = (exported.shot ?? exported) as StoredShot;
		expect(shot.record.samples.map((x) => [x.elapsed, x.sample.frameNumber])).toEqual(native.record.samples.map((x) => [x.elapsed, x.sample.frameNumber]));
		expect(shot.profile == null).toBe(native.profile == null);

		// Replace from that backup on a fresh history: the curve comes back.
		freshStorage();
		resetAll();
		const fresh = await emptySqlite();
		counts(await restoreBackup(jsonl, 'wipe'));
		const row = (await rowsOf(fresh.port)).get(native.id) as StoredShot | undefined;
		const restored = (await fresh.details.get([native.id])).get(native.id);
		expect(row).toBeTruthy();
		expect(Math.max(row!.record.samples.length, restored?.samples.length ?? 0)).toBe(1);
	});

	/** A row the core captured, in its own shape, with its note set. */
	async function capturedRow(notes: string): Promise<StoredShot> {
		const { CremaBridge, NotificationSource, recipeEntryUnownedJson } = await import('#lib/wasm/de1_wasm.js');
		const core = new CremaBridge();
		try {
			core.on_notification(NotificationSource.De1State, new Uint8Array([2, 0]), 0);
			core.recipe_set_local_capture(true);
			core.on_notification(NotificationSource.De1State, new Uint8Array([4, 5]), 1000);
			core.on_notification(NotificationSource.De1ShotSample, SAMPLE, 1250);
			const out = JSON.parse(core.on_notification(NotificationSource.De1State, new Uint8Array([2, 0]), 13_000)) as { events: { type: string; content?: { recipe_capture?: number } }[] };
			const capture = out.events.find((e) => e.type === 'ShotCompleted')?.content?.recipe_capture;
			const row = JSON.parse(recipeEntryUnownedJson(core.recipe_head_entry_json(capture, JSON.stringify({ completedAt: 1_790_000_000_000 })))) as StoredShot;
			return { ...row, metadata: { ...row.metadata, notes } };
		} finally {
			core.free();
		}
	}

	it('Replace brings back the backup’s note on a recipe’s rows, whichever shape history.db holds them in', async () => {
		const { port } = await emptySqlite();
		const source = getHistorySource();
		// A captured recipe shot in the core's shape, a shot of a run, and the run's own row.
		const captured = await capturedRow('In the backup');
		const runId = 'run:example';
		const run = {
			id: runId, recipeId: 'recipe:example', recipeName: 'Example drink', recipe: { v: 1, id: 'recipe:example', name: 'Example drink', createdAt: 1, updatedAt: 1, steps: [] },
			startedAt: 1_790_000_100_000, endedAt: 1_790_000_200_000, updatedAt: 1_790_000_200_000, status: 'complete',
			parts: [{ kind: 'shot', stepId: 's_shot0001', status: 'done', shotId: 'shot:run-1' }]
		};
		const inRun: StoredShot = {
			...captured, id: 'shot:run-1', completedAt: 1_790_000_150_000, recipeName: run.recipeName,
			run: { runId, stepId: 's_shot0001', stepNo: 1, stepCount: 2 }
		} as StoredShot;
		const own = { ...captured, id: 'shot:run-own', completedAt: 1_790_000_200_000, recipeName: run.recipeName, runOnly: true, record: { duration: 0, samples: [] }, run: { runId, stepCount: 2 } } as unknown as StoredShot;
		await source.mergeRuns!([JSON.stringify(run)]);
		await port.write({ kind: 'upsert', rows: [captured, inRun, own].map((r) => ({ rowJson: JSON.stringify(r) })) });
		const jsonl = (await buildBackupJsonl('test'))!.jsonl;
		const ids = [captured.id, inRun.id, own.id];
		for (const id of ids) expect(jsonl).toContain(id);

		// Their notes change here after the backup.
		const now = await rowsOf(port);
		await port.write({
			kind: 'upsert',
			rows: ids.map((id) => {
				const r = now.get(id) as StoredShot;
				return { rowJson: JSON.stringify({ ...r, metadata: { ...r.metadata, notes: 'Changed here' } }) };
			})
		});
		const changed = await rowsOf(port);
		expect(ids.map((id) => (changed.get(id) as StoredShot | undefined)?.metadata.notes)).toEqual(['Changed here', 'Changed here', 'Changed here']);

		const summary = await restoreBackup(jsonl, 'wipe');
		expect(summary.outcome.kind, JSON.stringify(summary.outcome).slice(0, 400)).toBe('done');
		const after = await rowsOf(port);
		expect(ids.map((id) => (after.get(id) as StoredShot | undefined)?.metadata.notes)).toEqual(['In the backup', 'In the backup', 'In the backup']);
	});

	it('takes a backup only at a capture boundary (#1033 D)', async () => {
		await emptySqlite();
		seed();
		const source = getHistorySource();
		// A capture lands between the bags' snapshot and the walk: refused.
		let stamp = 0;
		const moving = vi.spyOn(source, 'recipeCheckpoint').mockImplementation(async () => ({ stamp: { lineage: 'l', revision: ++stamp }, openRun: null, sessionJson: '{}' }) as never);
		await expect(buildBackupJsonl('test')).rejects.toThrow('A recipe shot is still being saved');
		moving.mockRestore();
		// A capture pending in the journal: refused.
		const storage = Object.getOwnPropertyDescriptor(navigator, 'storage');
		const journal = { getFile: async () => new Blob(['{"tab":"recipe:x","seq":1,"atMs":1,"capture":{"checkpoint":{"stamp":{}}}}']) };
		Object.defineProperty(navigator, 'storage', { configurable: true, value: { getDirectory: async () => ({
			getFileHandle: async (name: string) => {
				if (name === RECIPE_JOURNAL_NAME) return journal;
				throw new DOMException('none', 'NotFoundError');
			}
		}) } });
		try {
			await expect(buildBackupJsonl('test')).rejects.toThrow('A recipe shot is still being saved');
		} finally {
			if (storage) Object.defineProperty(navigator, 'storage', storage);
			else delete (navigator as { storage?: unknown }).storage;
		}
		// At a boundary: taken.
		expect((await buildBackupJsonl('test'))?.jsonl).toBeTruthy();
	});

	it('refuses Replace while a local recipe run is open, before any write (#1033 D)', async () => {
		await emptySqlite();
		seed();
		const jsonl = (await buildBackupJsonl('test'))!.jsonl;
		vi.spyOn(getHistorySource(), 'recipeCheckpoint').mockResolvedValue({ stamp: {}, openRun: { runId: 'run:x', shots: [] }, sessionJson: '{}' } as never);
		const replace = await restoreBackup(jsonl, 'wipe');
		expect(replace.outcome.kind).toBe('refused');
		expect((replace.outcome as { plan: { refusals: { code: string }[] } }).plan.refusals.map((n) => n.code)).toContain(PlanCode.RecipeRunOpen);
		const merge = await restoreBackup(jsonl, 'merge');
		expect(merge.outcome.kind).toBe('done');
	});

	it('restores its own web backup fixture', async () => {
		const { port } = await emptySqlite();
		const summary = counts(await restoreBackup(fixture('web-backup.crema.jsonl'), 'wipe'));
		expect(summary).toMatchObject({ beans: 1, roasters: 1, shots: 1, profiles: 1, recipes: 1 });
		const row = (await rowsOf(port)).get('shot:web-1') as StoredShot;
		expect(row.bean?.name).toBe('Gesha Village');
		expect(row.bagDebit).toBe(12.5);
		expect(getSettingsStore().current.tempUnit).toBe('F');
	});
});
