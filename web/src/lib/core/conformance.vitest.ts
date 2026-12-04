/**
 * The shared conformance suite (#652), web's runner: every vector file in
 * `core/de1-domain/tests/fixtures/conformance/` replayed through the wasm
 * bundle. The same files run in Rust (`core/de1-domain/tests/conformance.rs`)
 * and on Android (`ConformanceTest.kt`), so a rule can't pass on one shell
 * while the other lacks it.
 *
 * - A file whose `fn` isn't in {@link DISPATCH} fails, naming the file and
 *   the function: adding a vector file makes every shell wire the function.
 * - An empty folder, or a file with no cases, fails too.
 * - Cases compare whole JSON values: field order aside, numbers exactly.
 *
 * Each dispatch entry only hands the JSON to the core's bridge and back. An
 * entry that does more than call one export is a review failure.
 */
import { describe, expect, it } from 'vitest';
import { mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import {
	recordDeletedShotsJson,
	autoBackupDueJson,
	backupReminderDueJson,
	archivePhotoBindsJson,
	archiveReadPlanJson,
	bcArchiveImportJson,
	bagPromptShowsJson,
	profileLibraryViewJson,
	rankForPickerJson,
	beanListViewJson,
	canDeleteRemoteJson,
	canPushShotsJson,
	dialInFromShotJson,
	importedShotPlanJson,
	libraryArchiveImportJson,
	holdsScreenJson,
	listSortKeysJson,
	pressPromptJson,
	profileLoadVerdictJson,
	quickSavePlanJson,
	roasterListViewJson,
	saveLoadPlanJson,
	startPolicyJson
} from '#lib/wasm/de1_wasm.js';

type Bridge = (inputJson: string) => string;

/** `fn` → the wasm export that answers it. */
const DISPATCH: Readonly<Record<string, Bridge>> = {
	save_load_plan: saveLoadPlanJson,
	profile_load_verdict: profileLoadVerdictJson,
	quick_save_plan: quickSavePlanJson,
	dial_in_from_shot: dialInFromShotJson,
	archive_read_plan: archiveReadPlanJson,
	library_archive_import: libraryArchiveImportJson,
	bc_archive_import: bcArchiveImportJson,
	imported_shot_plan: importedShotPlanJson,
	archive_photo_binds: archivePhotoBindsJson,
	holds_screen: holdsScreenJson,
	start_policy: startPolicyJson,
	press_prompt: pressPromptJson,
	bean_list_view: beanListViewJson,
	roaster_list_view: roasterListViewJson,
	list_sort_keys: listSortKeysJson,
	can_push_shots: canPushShotsJson,
	can_delete_remote: canDeleteRemoteJson,
	backup_reminder_due: backupReminderDueJson,
	auto_backup_due: autoBackupDueJson,
	bag_prompt_shows: bagPromptShowsJson,
	profile_library_view: profileLibraryViewJson,
	rank_for_picker: rankForPickerJson,
	record_deleted_shots: recordDeletedShotsJson
};

/** The vector folders under the core's `tests/fixtures/`, each replayed in full. */
const FOLDERS = ['conformance'];
const FIXTURES = resolve(process.cwd(), '../core/de1-domain/tests/fixtures');

interface VectorFile {
	fn: string;
	cases: { name: string; input: unknown; expected: unknown }[];
}

/** Replay every file in `dir`; the number of cases run, or a throw listing every failure by file. */
function replay(dir: string, dispatch: Readonly<Record<string, Bridge>>): number {
	const files = readdirSync(dir)
		.filter((f) => f.endsWith('.json'))
		.sort();
	if (files.length === 0) throw new Error(`${dir}: no vector files`);
	const failures: string[] = [];
	let ran = 0;
	for (const f of files) {
		const file = join(dir, f);
		const vectors = JSON.parse(readFileSync(file, 'utf8')) as VectorFile;
		const call = Object.hasOwn(dispatch, vectors.fn) ? dispatch[vectors.fn] : undefined;
		if (!call) {
			failures.push(`${file}: fn \`${vectors.fn}\` is not dispatched`);
			continue;
		}
		if (!Array.isArray(vectors.cases) || vectors.cases.length === 0) {
			failures.push(`${file}: no cases`);
			continue;
		}
		for (const c of vectors.cases) {
			ran++;
			try {
				const got: unknown = JSON.parse(call(JSON.stringify(c.input)));
				if (!sameJson(got, c.expected)) {
					failures.push(
						`${file}: ${vectors.fn} / ${c.name}:\n  expected ${JSON.stringify(c.expected)}\n  got      ${JSON.stringify(got)}`
					);
				}
			} catch (e) {
				failures.push(`${file}: ${vectors.fn} / ${c.name}: error: ${String(e)}`);
			}
		}
	}
	if (failures.length > 0) throw new Error(failures.join('\n'));
	return ran;
}

/** Whole JSON values equal: objects by key set (order aside), arrays in order, scalars exactly. */
function sameJson(a: unknown, b: unknown): boolean {
	if (a === null || b === null || typeof a !== 'object' || typeof b !== 'object') return a === b;
	if (Array.isArray(a) !== Array.isArray(b)) return false;
	if (Array.isArray(a) && Array.isArray(b)) {
		return a.length === b.length && a.every((x, i) => sameJson(x, b[i]));
	}
	const ka = Object.keys(a);
	const kb = Object.keys(b);
	return (
		ka.length === kb.length &&
		ka.every(
			(k) => Object.hasOwn(b, k) && sameJson((a as Record<string, unknown>)[k], (b as Record<string, unknown>)[k])
		)
	);
}

function scratch(files: Record<string, string>): string {
	const dir = mkdtempSync(join(tmpdir(), 'crema-conformance-'));
	for (const [name, text] of Object.entries(files)) writeFileSync(join(dir, name), text);
	return dir;
}

describe('conformance suite', () => {
	it('replays every vector file through the wasm core', () => {
		for (const folder of FOLDERS) {
			expect(replay(resolve(FIXTURES, folder), DISPATCH)).toBeGreaterThan(0);
		}
	});

	it('fails on a file whose fn is not dispatched', () => {
		const dir = scratch({
			'no_such_fn.json': '{"fn":"no_such_fn","cases":[{"name":"x","input":{},"expected":{}}]}'
		});
		try {
			expect(() => replay(dir, DISPATCH)).toThrow(/no_such_fn\.json: fn `no_such_fn` is not dispatched/);
		} finally {
			rmSync(dir, { recursive: true });
		}
	});

	it('names a dispatch entry that went missing', () => {
		for (const fn of Object.keys(DISPATCH)) {
			const without = Object.fromEntries(Object.entries(DISPATCH).filter(([k]) => k !== fn));
			expect(() => replay(resolve(FIXTURES, 'conformance'), without)).toThrow(
				new RegExp(`${fn}\\.json: fn \`${fn}\` is not dispatched`)
			);
		}
	});

	it('fails on an empty folder, a missing one, or a file with no cases', () => {
		const empty = scratch({});
		const noCases = scratch({ 'save_load_plan.json': '{"fn":"save_load_plan","cases":[]}' });
		try {
			expect(() => replay(empty, DISPATCH)).toThrow(/no vector files/);
			expect(() => replay(join(empty, 'missing'), DISPATCH)).toThrow();
			expect(() => replay(noCases, DISPATCH)).toThrow(/save_load_plan\.json: no cases/);
		} finally {
			rmSync(empty, { recursive: true });
			rmSync(noCases, { recursive: true });
		}
	});

	it('reports a wrong answer', () => {
		const dir = scratch({
			'profile_load_verdict.json': JSON.stringify({
				fn: 'profile_load_verdict',
				cases: [
					{
						name: 'shot',
						input: { lock: { shotRunning: true, guidedBrewRunning: false } },
						expected: { load: true, message: null }
					}
				]
			})
		});
		try {
			expect(() => replay(dir, DISPATCH)).toThrow(/profile_load_verdict \/ shot/);
		} finally {
			rmSync(dir, { recursive: true });
		}
	});

	it('compares whole values: key order aside, nothing missing or extra', () => {
		expect(sameJson({ a: 1, b: [1, { c: null }] }, { b: [1, { c: null }], a: 1 })).toBe(true);
		expect(sameJson({ a: 1 }, { a: 1, b: null })).toBe(false);
		expect(sameJson({ a: null }, {})).toBe(false);
		expect(sameJson([1, 2], [2, 1])).toBe(false);
		expect(sameJson(1, 1.5)).toBe(false);
	});
});
