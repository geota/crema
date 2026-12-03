/**
 * `#lib/profiles/library-view` — the profile library and the Brew profile
 * pickers, decided by the core (#623, `de1_domain::profile_view`), the same
 * rules Android draws:
 *
 * - {@link profileLibraryView}: the rows in display order, the status in
 *   effect (Hidden falls back to All once nothing is hidden) and the status
 *   and facet chips with their counts. Recent (newest first) is the default
 *   sort ({@link profileSortKeys}).
 * - {@link rankForPicker}: a picker's order: the loaded profile, then pinned,
 *   then the rest, each group in the order given.
 *
 * This module only maps the web's profile model to the core's rows and back.
 */
import {
	ListKind,
	type ProfileLibraryQuery,
	type ProfileLibraryView,
	type ProfileRow,
	type SortKeyList
} from '#lib/core/crema-core.js';
import { profileLibraryViewJson, rankForPickerJson } from '#lib/wasm/de1_wasm.js';
import { sortKeys } from '#lib/bean/list-view.js';
import type { CremaProfile } from './model';

/** What the core reads of a profile. */
export function profileRow(p: CremaProfile): ProfileRow {
	const used = p.lastUsed != null ? Date.parse(p.lastUsed) : NaN;
	return {
		id: p.id,
		name: p.name,
		notes: p.notes,
		tags: p.tags,
		author: p.author,
		roast: p.roast ?? undefined,
		beverageType: p.beverageType,
		doseG: p.dose,
		lastUsedMs: Number.isFinite(used) ? used : undefined,
		pinned: p.pinned
	};
}

/**
 * The library for `query`: `visible` is the library (`store.all`), `hidden`
 * the hidden built-ins. A failed core call shows the visible profiles as
 * they come, with no chips.
 */
export function profileLibraryView(
	visible: readonly CremaProfile[],
	hidden: readonly CremaProfile[],
	query: ProfileLibraryQuery
): ProfileLibraryView {
	try {
		const profiles = [...visible, ...hidden].map(profileRow);
		const hiddenIds = hidden.map((p) => p.id);
		return JSON.parse(
			profileLibraryViewJson(JSON.stringify({ profiles, hiddenIds, query }))
		) as ProfileLibraryView;
	} catch (err) {
		console.error('Profile library view failed', err);
		return { ids: visible.map((p) => p.id), status: query.status, statusChips: [], facetChips: [] };
	}
}

/** The library's sort keys, labels and default (Recent, newest first). */
export function profileSortKeys(): SortKeyList {
	return sortKeys(ListKind.Profiles);
}

/**
 * `items` in picker order: the loaded one (`activeId`), then pinned, then the
 * rest, each group in the order given. A failed core call keeps the order.
 */
export function rankForPicker<T extends { id: string; pinned?: boolean }>(
	items: readonly T[],
	activeId: string | null | undefined
): T[] {
	try {
		const ids = JSON.parse(
			rankForPickerJson(
				JSON.stringify({
					items: items.map((it) => ({ id: it.id, pinned: it.pinned ?? false })),
					activeId: activeId ?? undefined
				})
			)
		) as string[];
		const byId = new Map(items.map((it) => [it.id, it]));
		return ids.flatMap((id) => {
			const it = byId.get(id);
			return it ? [it] : [];
		});
	} catch {
		return [...items];
	}
}
