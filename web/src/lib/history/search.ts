/**
 * `#lib/history/search` — the History list's text search (the core's, over
 * the rows in memory, #644) and the "same coffee" grouping behind its bean
 * filter.
 */

import { historySearchJson } from '#lib/wasm/de1_wasm.js';
import type { Live } from '#lib/history-db/protocol.js';
import type { AnyShot } from './model';

/**
 * The ids of `rows` the typed `text` matches, by the index's rule (the core's
 * `history_search`, #644): folded (case and accents), none under 3
 * characters, one field at a time (profile, method, recipe, notes, next-time
 * plan, the bag's name, roaster and grinder, the grinder model, barista,
 * drinker), the row's live custom-method label, and its effective tags (its
 * own, else its live bag's). `null` is no search: every row is in. A failed
 * core call is no search too, so a search can't hide a shot by failing.
 */
export function historySearch(rows: readonly AnyShot[], text: string, live: Live): ReadonlySet<string> | null {
	try {
		const out = JSON.parse(historySearchJson(JSON.stringify({ rows, text, live }))) as {
			searched: boolean;
			ids: string[];
		};
		return out.searched ? new Set(out.ids) : null;
	} catch (err) {
		console.error('History search failed', err);
		return null;
	}
}

/** Prefix that marks a bean-filter value as a coffee key, not a bag id. */
export const COFFEE_FILTER_PREFIX = 'coffee:';

/**
 * The grouping key for "the same coffee": roaster + coffee name, trimmed,
 * case-folded and whitespace-collapsed — the same name rule the roaster
 * duplicate merge uses. `null` when there is no coffee name.
 */
export function coffeeKey(name: string | null | undefined, roaster: string | null | undefined): string | null {
	const norm = (s: string | null | undefined) => (s ?? '').trim().toLowerCase().replace(/\s+/g, ' ');
	const n = norm(name);
	if (n === '') return null;
	return `${norm(roaster)}|${n}`;
}

/** The coffee a shot was pulled with: name, roaster and grouping key. */
export interface ShotCoffee {
	readonly key: string;
	readonly name: string;
	readonly roaster: string | null;
}

/**
 * Resolve the coffee a shot was pulled with. A bag still in the library
 * answers with its live name and roaster (so a rename keeps every bag's
 * shots together, and a merged duplicate roaster resolves to the one it
 * was merged into); otherwise the shot's frozen snapshot answers.
 */
export function shotCoffee(
	shot: AnyShot,
	live: (beanId: string) => { name: string; roaster: string | null } | null
): ShotCoffee | null {
	const bean = shot.bean;
	if (!bean) return null;
	const fromLive = bean.beanId ? live(bean.beanId) : null;
	const name = (fromLive?.name ?? bean.name ?? '').trim();
	const roaster = (fromLive ? fromLive.roaster : bean.roasterName)?.trim() || null;
	const key = coffeeKey(name, roaster);
	return key ? { key, name, roaster } : null;
}

/**
 * Names already used in a person field, most recent first, de-duplicated
 * case-insensitively (the newest spelling wins). Feeds the shot editor's
 * barista / drinker suggestions.
 */
export function recentNames(shots: readonly AnyShot[], field: 'barista' | 'drinker'): string[] {
	const seen = new Set<string>();
	const out: string[] = [];
	const newestFirst = [...shots].sort((a, b) => b.completedAt - a.completedAt);
	for (const s of newestFirst) {
		const name = s.metadata?.[field]?.trim();
		if (!name) continue;
		const k = name.toLowerCase();
		if (seen.has(k)) continue;
		seen.add(k);
		out.push(name);
	}
	return out;
}
