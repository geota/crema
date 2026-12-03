/**
 * `#lib/bean/list-view` — the bag list and the roaster directory as the core
 * draws them (`de1_domain::library_view`, #605 LV1, #622, #633).
 *
 * The page hands its records and selections in and renders what comes back:
 * which rows show, in what order, every chip count, each roaster's bag
 * counts, the region options, and the sort keys with their labels. Android's
 * phone and tablet call the same functions through the FFI, and the shared
 * conformance vectors pin their answers on all three runners, so no layout
 * sorts or counts on its own.
 */

import {
	beanListViewJson,
	listSortKeysJson,
	roasterListViewJson
} from '#lib/wasm/de1_wasm.js';
import {
	BeanSort,
	BeanStatusFilter,
	ListKind,
	RoasterSort,
	type BeanFilterQuery,
	type BeanFilterResult,
	type BeanListQuery,
	type RoasterListQuery,
	type RoasterListView,
	type ScoredId,
	type SortKeyList
} from '#lib/core/crema-core.js';
import type { Bean, Roaster } from './model';
import { libraryBeansJson, libraryRoastersJson, type SearchResults } from './search';

export { BeanSort, BeanStatusFilter, RoasterSort };
export type { BeanFilterResult, RoasterListView, SortKeyList };

/** The page-side facet selections, before the search hits are folded in. */
export interface BeanFacets {
	status: BeanStatusFilter;
	includeArchived: boolean;
	roast: 'light' | 'medium' | 'dark' | null;
	tags: readonly string[];
	roasterId: string | null;
}

/** The bag list's sort, the loaded bag and the clock. */
export interface BeanOrder {
	sort: BeanSort;
	descending: boolean;
	activeId: string | null;
	nowMs: number;
}

/** The roaster directory's selections, before the search hits. */
export interface RoasterSelections {
	sort: RoasterSort;
	descending: boolean;
	region: string | null;
	showDuplicates: boolean;
}

/** The search's hits as the core takes them, or `undefined` with no query. */
function scored(hits: SearchResults): ScoredId[] | undefined {
	if (!hits.active) return undefined;
	return [...hits.byId.values()].map((h) => ({ id: h.id, score: h.score }));
}

/** The core facet query for `facets` (the search goes in as hits). */
function filterQuery(facets: BeanFacets): BeanFilterQuery {
	return {
		status: facets.status,
		includeArchived: facets.includeArchived,
		roast: facets.roast ?? undefined,
		tags: [...facets.tags],
		roasterId: facets.roasterId ?? undefined
	};
}

/** The core bag-list query for the page's selections + the current search. */
export function toBeanListQuery(
	facets: BeanFacets,
	order: BeanOrder,
	hits: SearchResults
): BeanListQuery {
	return {
		filter: filterQuery(facets),
		hits: scored(hits),
		sort: order.sort,
		descending: order.descending,
		activeId: order.activeId ?? undefined,
		nowMs: order.nowMs
	};
}

/** The result for an empty library, or when the core call fails. */
function emptyResult(): BeanFilterResult {
	return {
		ids: [],
		statusCounts: { all: 0, active: 0, frozen: 0, favourite: 0, archived: 0 },
		roastCounts: { light: 0, medium: 0, dark: 0 },
		tagCounts: [],
		archivedHidden: 0,
		showingArchived: false
	};
}

/**
 * The bag list: the ids to draw, in order, and every chip's count. A failing
 * core call logs and falls back to the whole library in store order (with
 * zero counts) rather than an empty page, the same "never hide the library"
 * rule the search follows.
 */
export function beanListView(
	beans: readonly Bean[],
	facets: BeanFacets,
	order: BeanOrder,
	hits: SearchResults
): BeanFilterResult {
	if (beans.length === 0) return emptyResult();
	try {
		const query = JSON.stringify(toBeanListQuery(facets, order, hits));
		return JSON.parse(
			beanListViewJson(`{"beans":${libraryBeansJson(beans)},"query":${query}}`)
		) as BeanFilterResult;
	} catch (err) {
		console.error('Bean list view failed', err);
		return { ...emptyResult(), ids: beans.map((b) => b.id) };
	}
}

/**
 * The roaster directory: rows in order with their live and archived bag
 * counts, and the region options. A failing core call falls back to every
 * roaster in store order with no counts.
 */
export function roasterListView(
	roasters: readonly Roaster[],
	beans: readonly Bean[],
	selections: RoasterSelections,
	hits: SearchResults
): RoasterListView {
	const query: RoasterListQuery = {
		sort: selections.sort,
		descending: selections.descending,
		region: selections.region ?? undefined,
		showDuplicates: selections.showDuplicates,
		hits: scored(hits)
	};
	try {
		return JSON.parse(
			roasterListViewJson(
				`{"roasters":${libraryRoastersJson(roasters)},"beans":${libraryBeansJson(beans)},"query":${JSON.stringify(query)}}`
			)
		) as RoasterListView;
	} catch (err) {
		console.error('Roaster list view failed', err);
		return {
			rows: roasters.map((r) => ({ id: r.id, bagCount: 0, archivedCount: 0 })),
			regions: []
		};
	}
}

const keyLists = new Map<ListKind, SortKeyList>();

/** A list's sort keys, labels, icons and default, from the core (asked once). */
export function sortKeys(list: ListKind): SortKeyList {
	let keys = keyLists.get(list);
	if (!keys) {
		keys = JSON.parse(listSortKeysJson(JSON.stringify({ list }))) as SortKeyList;
		keyLists.set(list, keys);
	}
	return keys;
}

/**
 * A saved sort, or the list's default when the saved key is no longer one of
 * its keys (a value saved before #622 / #633, such as `recent`). The
 * direction resets with it, so an old "Recently added, newest first" opens as
 * the new default rather than "Freshest, stalest first".
 */
export function savedSort(
	keys: SortKeyList,
	saved: { field: string; direction: 'asc' | 'desc' }
): { field: string; direction: 'asc' | 'desc' } {
	if (keys.keys.some((k) => k.key === saved.field)) return saved;
	return { field: keys.defaultKey, direction: keys.defaultDescending ? 'desc' : 'asc' };
}

export { ListKind };
