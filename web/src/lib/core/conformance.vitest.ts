/**
 * The shared conformance suite (#652), web's runner: every vector file in
 * the vector folders under `core/de1-domain/tests/fixtures/` (each subfolder
 * holding a `{ fn, cases }` file, found as Rust and Android find them, #692)
 * replayed through the wasm bundle. The same files run in Rust (`core/de1-domain/tests/conformance.rs`)
 * and on Android (`ConformanceTest.kt`), so a rule can't pass on one shell
 * while the other lacks it.
 *
 * - Each file's `fn` is answered by the real wasm export of the same name,
 *   `{camelFn}Json` (`save_load_plan` → `saveLoadPlanJson`), looked up on the
 *   module: there is no list here to edit when a rule is added. A recipe
 *   function the core lists in `recipeCallFns()` goes through `recipeCall`.
 * - A file whose `fn` has no such export fails, naming the file and the
 *   function: adding a vector file makes every shell export the function.
 * - An empty folder, or a file with no cases, fails too.
 * - Cases compare whole JSON values: field order aside, numbers exactly.
 *
 * Adding a rule: see "Adding a rule" in `core/de1-domain/tests/conformance.rs`.
 */
import { describe, expect, it } from 'vitest';
import { mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import * as wasm from '#lib/wasm/de1_wasm.js';

type Bridge = (inputJson: string) => string;
/** `fn` → the bridge that answers it, or `undefined` when there is none. */
type Dispatch = (fn: string) => Bridge | undefined;

/** The wasm export that answers `fn`: `save_load_plan` → `saveLoadPlanJson`. */
function bridgeName(fn: string): string {
	return `${fn.replace(/_([a-z0-9])/g, (_, c: string) => c.toUpperCase())}Json`;
}

const WASM_EXPORTS = wasm as unknown as Readonly<Record<string, unknown>>;

/** The recipe functions the core answers through its one dispatcher, `recipeCall`. */
const RECIPE_FNS: readonly string[] = wasm.recipeCallFns();

/**
 * The real wasm export for `fn`, found by name: no list to keep in step with
 * the vector files. A recipe function goes through `recipeCall`, as the app
 * calls it (recipes-unified §11).
 */
const dispatch: Dispatch = (fn) => {
	if (!/^[a-z][a-z0-9_]*$/.test(fn)) return undefined;
	if (RECIPE_FNS.includes(fn)) return (input) => wasm.recipeCall(fn, input);
	const name = bridgeName(fn);
	const f = Object.hasOwn(WASM_EXPORTS, name) ? WASM_EXPORTS[name] : undefined;
	return typeof f === 'function' ? (f as Bridge) : undefined;
};

const FIXTURES = resolve(process.cwd(), '../core/de1-domain/tests/fixtures');

/** A vector file: a JSON object with `fn` and `cases`. */
function isVectorFile(path: string): boolean {
	try {
		const v: unknown = JSON.parse(readFileSync(path, 'utf8'));
		return typeof v === 'object' && v !== null && !Array.isArray(v) && 'fn' in v && 'cases' in v;
	} catch {
		return false;
	}
}

/**
 * The vector folders: the subfolders of `root` holding a vector file, sorted
 * by name, found the same way by all three runners and `build.rs` (#692), so
 * a new folder is replayed everywhere and no runner keeps a list.
 */
function vectorFolders(root: string): string[] {
	return readdirSync(root)
		.filter((name) => statSync(join(root, name)).isDirectory())
		.filter((name) =>
			readdirSync(join(root, name)).some((f) => f.endsWith('.json') && isVectorFile(join(root, name, f)))
		)
		.sort();
}

interface VectorFile {
	fn: string;
	cases: { name: string; input: unknown; expected: unknown }[];
}

/** Replay every file in `dir`; the number of cases run, or a throw listing every failure by file. */
function replay(dir: string, dispatch: Dispatch): number {
	const files = readdirSync(dir)
		.filter((f) => f.endsWith('.json'))
		.sort();
	if (files.length === 0) throw new Error(`${dir}: no vector files`);
	const failures: string[] = [];
	let ran = 0;
	for (const f of files) {
		const file = join(dir, f);
		const vectors = JSON.parse(readFileSync(file, 'utf8')) as VectorFile;
		if (!isVectorFile(file)) {
			failures.push(`${file}: not a vector file`);
			continue;
		}
		const call = typeof vectors.fn === 'string' ? dispatch(vectors.fn) : undefined;
		if (!call) {
			failures.push(`${file}: fn \`${vectors.fn}\` is not dispatched (no wasm export \`${bridgeName(String(vectors.fn))}\`)`);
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
		const folders = vectorFolders(FIXTURES);
		expect(folders).toContain('conformance');
		for (const folder of folders) {
			expect(replay(resolve(FIXTURES, folder), dispatch)).toBeGreaterThan(0);
		}
	});

	it('finds and replays a new folder with one vector; other fixtures are no folder (#692)', () => {
		const root = mkdtempSync(join(tmpdir(), 'crema-conformance-root-'));
		try {
			const vector = JSON.stringify({
				fn: 'profile_load_verdict',
				cases: [
					{
						name: 'idle',
						input: { lock: { shotRunning: false, guidedBrewRunning: false } },
						expected: { load: true, message: null }
					}
				]
			});
			for (const d of ['conformance', 'later', 'shots']) mkdirSync(join(root, d));
			writeFileSync(join(root, 'conformance', 'profile_load_verdict.json'), vector);
			writeFileSync(join(root, 'later', 'any_name.json'), vector);
			writeFileSync(join(root, 'shots', 'shot.json'), '{"id":"shot:1"}');
			expect(vectorFolders(root)).toEqual(['conformance', 'later']);
			expect(replay(join(root, 'later'), dispatch)).toBe(1);
			writeFileSync(join(root, 'later', 'notes.json'), '{"id":"x"}');
			expect(() => replay(join(root, 'later'), dispatch)).toThrow(/notes\.json: not a vector file/);
		} finally {
			rmSync(root, { recursive: true });
		}
	});

	it('fails on a file whose fn is not dispatched', () => {
		const dir = scratch({
			'no_such_fn.json': '{"fn":"no_such_fn","cases":[{"name":"x","input":{},"expected":{}}]}'
		});
		try {
			expect(() => replay(dir, dispatch)).toThrow(/no_such_fn\.json: fn `no_such_fn` is not dispatched/);
		} finally {
			rmSync(dir, { recursive: true });
		}
	});

	it('names a binding that went missing', () => {
		const dir = resolve(FIXTURES, 'conformance');
		const files = readdirSync(dir).filter((f) => f.endsWith('.json'));
		expect(files.length).toBeGreaterThan(0);
		// Each file alone: replaying the whole folder once per function made
		// this quadratic, and it timed out on CI as the vectors grew.
		for (const file of files) {
			const text = readFileSync(join(dir, file), 'utf8');
			const fn = (JSON.parse(text) as VectorFile).fn;
			const one = scratch({ [file]: text });
			try {
				const without: Dispatch = (f) => (f === fn ? undefined : dispatch(f));
				expect(() => replay(one, without)).toThrow(
					new RegExp(`${file.replace('.', '\\.')}: fn \`${fn}\` is not dispatched`)
				);
			} finally {
				rmSync(one, { recursive: true });
			}
		}
	});

	it('fails on an empty folder, a missing one, or a file with no cases', () => {
		const empty = scratch({});
		const noCases = scratch({ 'save_load_plan.json': '{"fn":"save_load_plan","cases":[]}' });
		try {
			expect(() => replay(empty, dispatch)).toThrow(/no vector files/);
			expect(() => replay(join(empty, 'missing'), dispatch)).toThrow();
			expect(() => replay(noCases, dispatch)).toThrow(/save_load_plan\.json: no cases/);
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
			expect(() => replay(dir, dispatch)).toThrow(/profile_load_verdict \/ shot/);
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
