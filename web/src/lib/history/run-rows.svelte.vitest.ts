/** What History's rows say about the recipe they came from (#1224), on the core's own cases. */
import { readFileSync } from 'node:fs';
import { flushSync } from 'svelte';
import { afterEach, describe, expect, it } from 'vitest';
import type { RunRecordJson } from '#lib/brew/recipe-doc.js';
import type { RunDetailRecipe, RunRowView } from '#lib/core/crema-core.js';
import type { ShotRow } from './model.js';
import { RunRows, runRowsRange } from './run-rows.svelte.js';

interface Case {
	name: string;
	input: { rows: ShotRow[]; runs: RunRecordJson[]; library: RunDetailRecipe[] | null };
	expected: (RunRowView | null)[];
}
const cases = (
	JSON.parse(readFileSync('../core/de1-domain/tests/fixtures/conformance/run_row_views.json', 'utf8')) as { cases: Case[] }
).cases;
const one = cases.find((c) => c.name === 'A shot, and what its milk did')!;

let stop: (() => void) | null = null;
afterEach(() => stop?.());

/** A list over `rows`, whose store holds `stored` and says when it changed. */
function open(rows: ShotRow[], library: RunDetailRecipe[] | null, stored: Map<string, RunRecordJson>) {
	const listed = $state({ rows: rows.map((r) => ({ ...r, metadata: r.metadata ?? {} }) as ShotRow) });
	const asked: string[][] = [];
	let changed = (): void => {};
	let made!: RunRows;
	stop = $effect.root(() => {
		made = new RunRows({
			rows: () => listed.rows,
			library: () => library,
			loadRuns: async (ids) => {
				asked.push([...ids]);
				return ids.flatMap((id) => stored.get(id) ?? []);
			},
			onChange: (f) => {
				changed = f;
				return () => {};
			}
		});
	});
	const settle = async (): Promise<void> => {
		flushSync();
		await Promise.resolve();
		await Promise.resolve();
		flushSync();
	};
	return { listed, asked, rows: made, settle, change: () => changed() };
}

const byId = (runs: RunRecordJson[]) => new Map(runs.map((r) => [String(r.id), r]));

describe('RunRows', () => {
	it('reads the runs of the rows once, in one call, and gives each row its view', async () => {
		const l = open(one.input.rows, one.input.library, byId(one.input.runs));
		const id = one.input.rows[0].id;
		expect(l.rows.hasParts(id)).toBe(false);
		await l.settle();
		expect(l.rows.of(id)?.name).toBe(one.expected[0]!.name);
		expect(l.rows.of(id)?.parts).toBe(one.expected[0]!.parts);
		expect(l.rows.hasParts(id)).toBe(true);
		expect(l.rows.of('shot:none')).toBeNull();
		// An edit of the row reads nothing again.
		l.listed.rows = l.listed.rows.map((r) => ({ ...r, metadata: { ...r.metadata, rating: 4 } }) as ShotRow);
		await l.settle();
		expect(l.asked).toHaveLength(1);
	});

	it('a run whose record comes later is drawn at the next change', async () => {
		const stored = new Map<string, RunRecordJson>();
		const l = open(one.input.rows, one.input.library, stored);
		const id = one.input.rows[0].id;
		await l.settle();
		expect(l.rows.of(id)).toBeNull();
		for (const r of one.input.runs) stored.set(String(r.id), r);
		l.change();
		await l.settle();
		expect(l.rows.of(id)?.name).toBe(one.expected[0]!.name);
	});

	it('a row scrolled out of the block keeps its height', async () => {
		const l = open(one.input.rows, one.input.library, byId(one.input.runs));
		const id = one.input.rows[0].id;
		await l.settle();
		expect(l.rows.hasParts(id)).toBe(true);
		l.listed.rows = [];
		await l.settle();
		expect(l.rows.of(id)).toBeNull();
		expect(l.rows.hasParts(id)).toBe(true);
	});

	it('a list with no recipe rows asks for nothing', async () => {
		const l = open([{ id: 'shot:1', metadata: {}, record: { duration: 1 } } as unknown as ShotRow], [], new Map());
		await l.settle();
		expect(l.asked).toEqual([]);
	});
});

it('asks in whole blocks around the screen, inside the list', () => {
	expect(runRowsRange(0, 10, 500)).toEqual({ start: 0, end: 64 });
	expect(runRowsRange(40, 52, 500)).toEqual({ start: 0, end: 96 });
	expect(runRowsRange(41, 53, 500)).toEqual({ start: 0, end: 96 });
	expect(runRowsRange(480, 500, 500)).toEqual({ start: 448, end: 500 });
});
