/**
 * `#lib/history/filter-pills.js` — History's profile pills and their "More…"
 * menu (X10, #643), split by the core's `filter_pills`: the six most used,
 * the selected one when it is further down, the rest in "More…". Android
 * calls the same function, and the shared conformance vector pins it.
 */
import { filterPillsJson } from '#lib/wasm/de1_wasm.js';
import type { FilterPills } from '#lib/core/crema-core.js';

/**
 * `options` (most used first) split into pills and "More…". A failed core
 * call shows every option as a pill, so none becomes unpickable.
 */
export function splitFilterPills(options: readonly string[], selected: string | null): FilterPills {
	try {
		return JSON.parse(filterPillsJson(JSON.stringify({ options, selected: selected ?? undefined }))) as FilterPills;
	} catch {
		const pills = [...options];
		if (selected != null && !pills.includes(selected)) pills.push(selected);
		return { pills, more: [] };
	}
}
