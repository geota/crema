/**
 * `#lib/bean/list-view.vitest.js` — the web side of the core list views
 * (#622, #633). The ordering and counting rules are pinned by the shared
 * conformance vectors (`core/de1-domain/tests/fixtures/conformance/`), which
 * `conformance.vitest.ts` replays over wasm; here we prove the page's
 * selections and search hits reach the core, the sort keys come from it, an
 * old saved key falls back to the default, and a failing call never hides
 * the library. Run: `pnpm test:vitest`.
 */

import { beforeAll, describe, expect, it, vi } from 'vitest';
import { initTestWasm } from '#lib/testing/test-init.js';
import { ICON_NAMES } from '#lib/icons/Icon.svelte';
import { blankBean, blankRoaster, type Bean, type Roaster } from './model.ts';
import {
	BeanSort,
	BeanStatusFilter,
	ListKind,
	RoasterSort,
	beanListView,
	roasterListView,
	savedSort,
	sortKeys,
	toBeanListQuery,
	type BeanFacets,
	type BeanOrder
} from './list-view.ts';
import { noSearch, searchBeans, searchRoasters } from './search.ts';

beforeAll(async () => {
	await initTestWasm();
});

let n = 0;
function bean(name: string, patch: Partial<Bean> = {}): Bean {
	n += 1;
	return { ...blankBean(), id: `bean:${n}`, name, ...patch };
}

function roaster(id: string, name: string, patch: Partial<Roaster> = {}): Roaster {
	return { ...blankRoaster(name, id), ...patch };
}

const facets = (patch: Partial<BeanFacets> = {}): BeanFacets => ({
	status: BeanStatusFilter.All,
	includeArchived: false,
	roast: null,
	tags: [],
	roasterId: null,
	...patch
});

const NOW = Date.UTC(2026, 2, 1, 12);
const order = (patch: Partial<BeanOrder> = {}): BeanOrder => ({
	sort: BeanSort.Freshest,
	descending: false,
	activeId: null,
	nowMs: NOW,
	...patch
});

const fresh = bean('Kenya', { roastedOn: '2026-02-25', roastLevel: 2 });
const stale = bean('Brazil', { roastedOn: '2026-01-20', roastLevel: 8 });
const undated = bean('Ethiopia', { roastLevel: 2 });
const old = bean('Ethiopia archived', { roastLevel: 8, archivedAt: 1 });
const library = [stale, undated, fresh, old];

describe('beanListView', () => {
	it('opens freshest first, undated last, archived hidden', () => {
		const r = beanListView(library, facets(), order(), noSearch());
		expect(r.ids).toEqual([fresh.id, stale.id, undated.id]);
		expect(r.archivedHidden).toBe(1);
	});

	it('pins the loaded bag and composes the facets with the sort', () => {
		const r = beanListView(
			library,
			facets({ roast: 'light' }),
			order({ sort: BeanSort.Name, activeId: undated.id }),
			noSearch()
		);
		expect(r.ids).toEqual([undated.id, fresh.id]);
		expect(r.roastCounts).toEqual({ light: 2, medium: 0, dark: 1 });
	});

	it('ranks by relevance while searching', () => {
		const hits = searchBeans(library, [], 'ethiopia');
		const r = beanListView(library, facets({ includeArchived: true }), order(), hits);
		expect(new Set(r.ids)).toEqual(new Set([undated.id, old.id]));
		const best = hits.score(old.id) > hits.score(undated.id) ? old.id : undated.id;
		expect(r.ids[0]).toBe(best);
	});

	it('sends the hits with their scores and leaves matchIds out', () => {
		const hits = searchBeans(library, [], 'kenya');
		const q = toBeanListQuery(facets({ roast: 'medium', roasterId: 'r1' }), order(), hits);
		expect(q.filter).toEqual({
			status: 'all',
			includeArchived: false,
			roast: 'medium',
			tags: [],
			roasterId: 'r1'
		});
		expect(q.hits).toEqual([{ id: fresh.id, score: hits.score(fresh.id) }]);
		expect(toBeanListQuery(facets(), order(), noSearch()).hits).toBeUndefined();
	});

	it('falls back to the whole library when the core call fails', () => {
		const spy = vi.spyOn(console, 'error').mockImplementation(() => {});
		const broken = [{ ...fresh, roastLevel: 'nope' as unknown as number }];
		const r = beanListView(broken, facets(), order(), noSearch());
		expect(r.ids).toEqual([fresh.id]);
		expect(spy).toHaveBeenCalled();
		spy.mockRestore();
	});
});

describe('roasterListView', () => {
	const roasters = [
		roaster('r1', 'Alpha', { country: 'Japan' }),
		roaster('r2', 'Beta', { country: 'Norway' })
	];
	const beans = [
		bean('a', { roasterId: 'r1' }),
		bean('b', { roasterId: 'r1', archivedAt: 1 }),
		bean('c', { roasterId: 'r1', archivedAt: 1 }),
		bean('d', { roasterId: 'r2' }),
		bean('e', { roasterId: 'r2' })
	];
	const selections = {
		sort: RoasterSort.BagCount,
		descending: true,
		region: null,
		showDuplicates: false
	};

	it('sorts by live bags and returns the counts and regions', () => {
		const v = roasterListView(roasters, beans, selections, noSearch());
		expect(v.rows).toEqual([
			{ id: 'r2', bagCount: 2, archivedCount: 0 },
			{ id: 'r1', bagCount: 1, archivedCount: 2 }
		]);
		expect(v.regions).toEqual(['Japan', 'Norway']);
	});

	it('filters by region and search', () => {
		const japan = roasterListView(roasters, beans, { ...selections, region: 'japan' }, noSearch());
		expect(japan.rows.map((r) => r.id)).toEqual(['r1']);
		const hits = searchRoasters(roasters, 'beta');
		expect(roasterListView(roasters, beans, selections, hits).rows.map((r) => r.id)).toEqual([
			'r2'
		]);
	});
});

describe('sortKeys', () => {
	it('gives each list its keys and default, with icons the page can draw', () => {
		const bags = sortKeys(ListKind.Beans);
		expect(bags.defaultKey).toBe('freshest');
		expect(bags.defaultDescending).toBe(false);
		expect(bags.keys.map((k) => k.label)).toContain('Roast level');
		const roasters = sortKeys(ListKind.Roasters);
		expect(roasters.keys[0].key).toBe('bagCount');
		expect(roasters.defaultDescending).toBe(true);
		for (const k of [...bags.keys, ...roasters.keys]) expect(ICON_NAMES).toContain(k.icon);
	});

	it('opens a key saved before the core owned the sort as the default', () => {
		const bags = sortKeys(ListKind.Beans);
		expect(savedSort(bags, { field: 'recent', direction: 'desc' })).toEqual({
			field: 'freshest',
			direction: 'asc'
		});
		expect(savedSort(bags, { field: 'name', direction: 'desc' })).toEqual({
			field: 'name',
			direction: 'desc'
		});
		const roasters = sortKeys(ListKind.Roasters);
		expect(savedSort(roasters, { field: 'beans', direction: 'asc' })).toEqual({
			field: 'bagCount',
			direction: 'desc'
		});
	});
});
