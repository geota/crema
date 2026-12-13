/**
 * `#lib/history/list-filter.js` — the History list's row predicate and sort
 * orders, moved out of the page (#310 P5w) so the derivations that use them
 * can be tested, and the predicate spied on.
 */

import { methodOf, peaksOf, type AnyShot } from './model';
import { COFFEE_FILTER_PREFIX } from './search';

export type SortField = 'completedAt' | 'rating' | 'profileName' | 'beanName' | 'yield' | 'time';
export type SortDir = 'asc' | 'desc';

/** The filters, as the predicate reads them. */
export interface ListFilters {
	/**
	 * The rows the search matches (the core's `history_search`, #644), or
	 * `null` for no search (blank, or under 3 characters).
	 */
	readonly textMatches: ReadonlySet<string> | null;
	/** Rows before this time are out; `null` for no date range. */
	readonly cutoff: number | null;
	/** `all` or a profile name. */
	readonly profile: string;
	readonly pinnedOnly: boolean;
	/** `all`, a bag id, or a coffee key behind {@link COFFEE_FILTER_PREFIX}. */
	readonly bean: string;
	/** `all` or a normalized brew method. */
	readonly method: string;
	/** Every one must be on the row. */
	readonly tags: readonly string[];
	/** The History chip (recipes-unified §4.6, Q5); absent = All. */
	readonly chip?: HistoryChip;
}

/** The History chips: All · Shots · Recipes (the core's `Chip`). */
export type HistoryChip = 'all' | 'shots' | 'recipes';

/**
 * Whether `s` is under `chip`, as the index's `in_recipe` and Shots rules
 * read it: Shots are DE1 shot rows (no brew method, not a run-only row),
 * in a run or not; Recipes are rows in a run, and old guided brews by
 * their recipe name.
 */
export function passesChip(s: AnyShot, chip: HistoryChip): boolean {
	if (chip === 'shots') return methodOf(s) == null && s.runOnly !== true;
	if (chip === 'recipes') return !!s.run?.runId?.trim() || !!s.recipeName?.trim();
	return true;
}

/** What the predicate looks up beyond the row. */
export interface FilterLookups {
	/** The row's tags, its own or its live bean's. */
	tagsOf(shot: AnyShot): readonly string[];
	/** The row's coffee key, if it has a coffee. */
	coffeeKeyOf(id: string): string | undefined;
}

/** Whether `s` passes the bean filter: one bag, one coffee, or off. */
function passesBean(s: AnyShot, bean: string, lookups: FilterLookups): boolean {
	if (bean === 'all') return true;
	if (bean.startsWith(COFFEE_FILTER_PREFIX)) {
		return lookups.coffeeKeyOf(s.id) === bean.slice(COFFEE_FILTER_PREFIX.length);
	}
	return s.bean?.beanId === bean;
}

/** The row predicate: whether `s` is in the list under `f`. */
export function shotPasses(s: AnyShot, f: ListFilters, lookups: FilterLookups): boolean {
	if (f.cutoff != null && s.completedAt < f.cutoff) return false;
	if (f.profile !== 'all' && s.profileName !== f.profile) return false;
	if (f.pinnedOnly && s.pinned !== true) return false;
	if (f.chip && !passesChip(s, f.chip)) return false;
	if (!passesBean(s, f.bean, lookups)) return false;
	if (f.method !== 'all' && (methodOf(s) ?? 'espresso') !== f.method) return false;
	// AND semantics: a shot must carry every selected tag, its own or its
	// live bean's, so older shots filter like newer ones.
	if (f.tags.length > 0) {
		const shotTags = lookups.tagsOf(s);
		for (const t of f.tags) {
			if (!shotTags.includes(t)) return false;
		}
	}
	return f.textMatches === null || f.textMatches.has(s.id);
}

/** A non-finite or missing number sorts as 0, as the core's derive does. */
function finiteOr0(n: number | null | undefined): number {
	return n != null && Number.isFinite(n) ? n : 0;
}

/** The core's `sort_yield`: the settled yield, else the final weight, else 0 (#641). */
function yieldKey(s: AnyShot): number {
	const settled = s.metadata?.yieldOut;
	return finiteOr0(settled ?? peaksOf(s).finalWeight);
}

/**
 * `rows` in the chosen order: the key, then `completedAt`, then the id, all in
 * the chosen direction (#310 SPEC §6, the core's total order). Ties follow the
 * sort, newest first under a descending sort and oldest first under an
 * ascending one, so this in-memory path (`index_fallback`) orders equal keys
 * as the index does (#448 note 6).
 */
export function sortShots<T extends AnyShot>(rows: readonly T[], field: SortField, direction: SortDir): T[] {
	const dir = direction === 'asc' ? 1 : -1;
	const cmpStr = (a: string | null, b: string | null): number => {
		const ax = (a ?? '').toLowerCase();
		const bx = (b ?? '').toLowerCase();
		return ax < bx ? -1 : ax > bx ? 1 : 0;
	};
	const arr = [...rows];
	arr.sort((a, b) => {
		let k = 0;
		switch (field) {
			case 'completedAt':
				k = a.completedAt - b.completedAt;
				break;
			case 'rating':
				k = (a.metadata.rating ?? 0) - (b.metadata.rating ?? 0);
				break;
			case 'profileName':
				k = cmpStr(a.profileName, b.profileName);
				break;
			case 'beanName':
				k = cmpStr(a.bean?.name ?? null, b.bean?.name ?? null);
				break;
			case 'yield':
				k = yieldKey(a) - yieldKey(b);
				break;
			case 'time':
				k = finiteOr0(a.record.duration) - finiteOr0(b.record.duration);
				break;
		}
		return (k || a.completedAt - b.completedAt || (a.id < b.id ? -1 : a.id > b.id ? 1 : 0)) * dir;
	});
	return arr;
}
