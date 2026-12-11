/**
 * History's three chips (recipes-unified §4.6, Q5): the in-memory rule
 * matches the index's (`de1-history` `Chip`: Shots = no brew method and not
 * run-only; Recipes = `in_recipe`), and the query sends the chip only when
 * it isn't All, so every query from before the chips keeps its hash.
 */
import { describe, expect, it } from 'vitest';
import { passesChip, shotPasses, type ListFilters } from './list-filter';
import { historyQuery, type PageFilters } from './index-query';
import type { AnyShot } from './model';

const row = (extra: Record<string, unknown>): AnyShot =>
	({ id: 'shot:1', completedAt: 1, metadata: {}, ...extra }) as unknown as AnyShot;

const shot = row({});
const shotInRun = row({ run: { runId: 'run:1', stepId: 's_1', stepNo: 1, stepCount: 2 } });
const guided = row({ brewMethod: 'v60', recipeName: 'Example V60' });
const unguided = row({ brewMethod: 'v60' });
const runOnly = row({ runOnly: true, run: { runId: 'run:2', stepId: 's_1', stepNo: 1, stepCount: 1 } });
const blankName = row({ brewMethod: 'v60', recipeName: '  ' });
const blankRun = row({ run: { runId: ' ', stepId: 's_1', stepNo: 1, stepCount: 1 } });

describe('passesChip', () => {
	it('All keeps every row', () => {
		for (const r of [shot, shotInRun, guided, unguided, runOnly]) expect(passesChip(r, 'all')).toBe(true);
	});

	it('Shots are DE1 shots, in a run or not; no brew log, no run-only row', () => {
		expect([shot, shotInRun, guided, unguided, runOnly].map((r) => passesChip(r, 'shots'))).toEqual([
			true,
			true,
			false,
			false,
			false
		]);
	});

	it('Recipes are rows in a run and old guided brews; a blank name or run id is not', () => {
		expect([shot, shotInRun, guided, unguided, runOnly, blankName, blankRun].map((r) => passesChip(r, 'recipes'))).toEqual([
			false,
			true,
			true,
			false,
			true,
			false,
			false
		]);
	});

	it('the list predicate applies the chip, and none means All', () => {
		const f: ListFilters = { textMatches: null, cutoff: null, profile: 'all', pinnedOnly: false, bean: 'all', method: 'all', tags: [] };
		const lookups = { tagsOf: () => [], coffeeKeyOf: () => undefined };
		expect(shotPasses(unguided, f, lookups)).toBe(true);
		expect(shotPasses(unguided, { ...f, chip: 'recipes' }, lookups)).toBe(false);
		expect(shotPasses(guided, { ...f, chip: 'recipes' }, lookups)).toBe(true);
	});
});

describe('historyQuery', () => {
	const page: PageFilters = { text: '', cutoff: null, profile: 'all', pinnedOnly: false, bean: 'all', method: 'all', tags: [], sortField: 'completedAt', sortDir: 'desc' };

	it('sends the chip only when it is not All', () => {
		expect('chip' in historyQuery(page)).toBe(false);
		expect('chip' in historyQuery({ ...page, chip: 'all' })).toBe(false);
		expect(historyQuery({ ...page, chip: 'recipes' }).chip).toBe('recipes');
		expect(historyQuery({ ...page, chip: 'shots' }).chip).toBe('shots');
	});
});
