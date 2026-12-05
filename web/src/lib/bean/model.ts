/**
 * `#lib/bean/model.js` — the bean library types.
 *
 * One bag of coffee is a {@link Bean}; the roastery that produced it is a
 * {@link Roaster}; and a snapshot frozen onto each completed shot is a
 * {@link ShotBean}. All three mirror the canonical Rust types in
 * `de1_domain::bean` so the Android shell can
 * consume identical shapes on day one via `#[typeshare]`.
 *
 * The shell owns persistence — the core is sans-IO — so this file defines the
 * shape, the migration from the legacy single-bean store and the pure helpers
 * (freshness band, days off roast) that ride on the wasm bridge. CRUD lives
 * on {@link BeanLibraryStore} in `./store.svelte`.
 */

import type { Roast } from '#lib/profiles/index.js';
import type { BagGrind } from '#lib/core/crema-core.js';
import {
	roast_band as wasmRoastBand,
	roast_band5 as wasmRoastBand5,
	days_off_roast as wasmDaysOffRoast,
	roast_freshness as wasmRoastFreshness,
	coerceBean as wasmCoerceBean,
	coerceRoaster as wasmCoerceRoaster,
	beanTombstoneJson as wasmBeanTombstoneJson,
	roasterTombstoneJson as wasmRoasterTombstoneJson,
	duplicateBeanJson as wasmDuplicateBeanJson,
	duplicateRoasterJson as wasmDuplicateRoasterJson,
	setBeanFrozenJson as wasmSetBeanFrozenJson,
	mergeBeanEditJson as wasmMergeBeanEditJson,
	mergeRoasterEditJson as wasmMergeRoasterEditJson,
	editedRemainingJson as wasmEditedRemainingJson,
	blankBeanJson as wasmBlankBeanJson
} from '#lib/wasm/de1_wasm.js';

// ── Wire types (mirrored from de1_domain::bean) ─────────────────────────

/** Single-origin vs blend. Lowercase wire string — matches Rust `BeanMix`. */
export type BeanMix = 'single' | 'blend';

/**
 * What a bag is roasted for. Lowercase wire string — matches Rust
 * `BeanRoastType`. Imported from Beanconqueror's `bean_roasting_type`
 * (their `Unknown` value maps to `null` on the bag).
 */
export type BeanRoastType = 'espresso' | 'filter' | 'omni';

/**
 * Origin metadata for a bag — country, region, farm and the rest of the
 * upstream provenance. All optional and free-form because real coffee bag
 * labels are inconsistent. Mirrors `de1_domain::BeanOrigin`.
 */
export interface BeanOrigin {
	country: string | null;
	region: string | null;
	farm: string | null;
	farmer: string | null;
	variety: string | null;
	elevation: string | null;
	processing: string | null;
	harvestTime: string | null;
}

/** A blank origin — every field `null`. */
export function blankOrigin(): BeanOrigin {
	return {
		country: null,
		region: null,
		farm: null,
		farmer: null,
		variety: null,
		elevation: null,
		processing: null,
		harvestTime: null
	};
}

/**
 * One bag of coffee — a row in the bean library. Mirrors `de1_domain::Bean`.
 *
 * The id is a stable `bean:<uuid>`. `createdAt` / `updatedAt` are Unix epoch
 * milliseconds; the store bumps `updatedAt` on every patch. `metadata` is the
 * open JSON escape valve — Beanconqueror-only fields and Visualizer-only keys
 * ride here, with the agreement that Visualizer ignores unknown properties so
 * round-trips are lossless (per Visualizer's `additionalProperties: true` on
 * `CoffeeBagDetail.metadata`).
 */
export interface Bean {
	id: string;
	name: string;
	roasterId: string | null;
	roastedOn: string | null;
	openedOn: string | null;
	frozenOn: string | null;
	defrostedOn: string | null;
	/** 1..10 (Visualizer canonical scale). */
	roastLevel: number | null;
	mix: BeanMix | null;
	/**
	 * What the bag is roasted for. `null` = unset. Imported from BC's
	 * `bean_roasting_type`; surfaced in the editor's Roast section.
	 */
	roastType: BeanRoastType | null;
	decaf: boolean;
	origin: BeanOrigin;
	bagSize: number;
	remaining: number;
	qualityScore: string;
	tastingNotes: string;
	/** Star rating 0..5; 0 = unrated. */
	rating: number;
	placeOfPurchase: string | null;
	url: string | null;
	notes: string;
	favourite: boolean;
	/**
	 * The profile auto-loaded when this bean is activated on Brew/Beans
	 * (the "linked profile"); `null` = no link. Dangling ids (profile
	 * deleted, cross-device import) are tolerated everywhere. Local-only —
	 * never pushed to Visualizer. Mirrors `de1_domain::Bean.linked_profile_id`.
	 */
	linkedProfileId: string | null;
	/** Unix epoch ms; `null` = active. */
	archivedAt: number | null;
	/**
	 * Unix epoch ms when this bag was soft-deleted, or `null` when
	 * active. Required for cross-device sync tombstone propagation:
	 * the next sync push DELETEs the remote row, then
	 * garbage-collects the local tombstone. The library UI filters
	 * tombstones out everywhere except the sync layer.
	 */
	deletedAt: number | null;
	/** Legacy (#488): kept in storage and round trips, no longer edited. */
	grinder: string;
	/** Legacy (#488): kept in storage and round trips, no longer edited. */
	grinderSetting: string;
	/**
	 * The saved grind per grinder (#488, "Bag grinds"): one row per grinder
	 * id, at most one starred. `null`/absent = not migrated yet (the library
	 * migration fills it from `grinderSetting`). Written only by an explicit
	 * save: the bag editor's Save, Brew's Save, or auto-save. Mirrors
	 * `de1_domain::Bean.grinds`.
	 */
	grinds?: BagGrind[] | null;
	/**
	 * The old `grinderSetting` is still waiting to become a saved grind
	 * although `grinds` is set: a save made the list before the library
	 * migration reached this bag (save-boundaries follow-up 60). The core's
	 * migration folds it in and clears this. Mirrors
	 * `de1_domain::Bean.legacy_grind_pending`.
	 */
	legacyGrindPending?: boolean;
	/**
	 * Free-form user tags — `["daily-driver", "comp"]`. Defaults to `[]`.
	 * Mirrors the profile tag pattern (`#lib/profiles`'s `CremaProfile.tags`)
	 * so the filter / chip UI behaves consistently across the two libraries.
	 */
	tags: string[];
	visualizerId: string | null;
	/**
	 * Visualizer catalogue coffee-bag id (`canonical_coffee_bag_id`) — set when
	 * the bag was picked from the catalogue search in the bean form; sent on
	 * the coffee-bag write so the remote bag links to the catalogue entry.
	 * Optional (absent on pre-catalogue records) — `null`/absent = unlinked.
	 * Mirrors `de1_domain::Bean::canonical_coffee_bag_id`.
	 */
	canonicalCoffeeBagId?: string | null;
	/**
	 * Visualizer catalogue roaster id of the picked entry's roaster
	 * (`canonical_roaster_id`). Rides `metadata.crema` on the bag round-trip
	 * and seeds the roaster row's {@link Roaster.catalogueRoasterId}.
	 */
	canonicalRoasterId?: string | null;
	beanconquerorId: string | null;
	imageRef: string | null;
	/**
	 * What the user paid for the bag — currency-less (Crema doesn't track
	 * currency yet). Surfaced in the editor's "Buy again" section.
	 * Imported from Beanconqueror's `cost` field. `null` = unrecorded.
	 */
	cost: number | null;
	/**
	 * Open JSON for fields Crema/Visualizer don't model first-class. Use
	 * sparingly — the type-safe fields above are preferred.
	 */
	metadata: Record<string, unknown>;
	createdAt: number;
	updatedAt: number;
}

/**
 * A brand-new bag: the core's `blank_bean` (#621), the one Android starts
 * from too: 250 g, tracked, the roast date blank, not a favourite. This
 * shell mints the id and passes the clock.
 */
export function blankBean(id: string = mintBeanId(), nowMs: number = Date.now()): Bean {
	return JSON.parse(wasmBlankBeanJson(JSON.stringify({ id, nowMs }))) as Bean;
}

/**
 * One roastery — a record in the roaster directory. Sparse on purpose:
 * Visualizer's `RoasterDetail` is itself minimal, and Beanconqueror has no
 * first-class roaster, so promotion-from-string at import time keeps things
 * honest. Mirrors `de1_domain::Roaster`.
 */
export interface Roaster {
	id: string;
	name: string;
	website: string | null;
	/**
	 * Logo / hero image URL. Mirrors Visualizer `RoasterDetail.image_url` —
	 * round-trips losslessly on sync. Renders as a small thumbnail in the
	 * roaster card and the editor's preview slot. `null` falls back to the
	 * deterministic two-letter mark.
	 */
	imageUrl: string | null;
	/**
	 * City — e.g. `"Portland"`. Crema-only; rides in `metadata.crema.city`
	 * on Visualizer round-trip so the wire stays lossless.
	 */
	city: string | null;
	country: string | null;
	notes: string;
	/**
	 * Pointer to the canonical LOCAL roaster row (`roaster:<uuid>`) when this
	 * row was tagged as a duplicate. `null` = this row is itself canonical (or
	 * has not been deduped). Local-only — Visualizer's `canonical_roaster_id`
	 * is its catalogue link, kept in {@link Roaster.catalogueRoasterId}.
	 * The Roasters tab filters duplicates out by default (showing only
	 * canonicals); merge-duplicates wires this field on commit.
	 */
	canonicalRoasterId: string | null;
	/**
	 * Visualizer catalogue roaster id — the wire's `canonical_roaster_id`. Set
	 * from a catalogue pick in the bean form (or pulled) and sent on the
	 * roaster write. Optional (absent on older records).
	 */
	catalogueRoasterId?: string | null;
	visualizerId: string | null;
	/**
	 * Unix epoch ms when this roaster was soft-deleted, or `null` when
	 * active. Mirrors {@link Bean.deletedAt}: the next sync
	 * push DELETEs the remote row, then GC's the local tombstone.
	 */
	deletedAt: number | null;
	metadata: Record<string, unknown>;
	createdAt: number;
	updatedAt: number;
}

/** Build a brand-new roaster row. */
export function blankRoaster(name: string, id?: string): Roaster {
	const now = Date.now();
	return {
		id: id ?? mintRoasterId(),
		name,
		website: null,
		imageUrl: null,
		city: null,
		country: null,
		notes: '',
		canonicalRoasterId: null,
		catalogueRoasterId: null,
		visualizerId: null,
		deletedAt: null,
		metadata: {},
		createdAt: now,
		updatedAt: now
	};
}

// ── Id minting ─────────────────────────────────────────────────────────

/** Crypto-random id when available; weak fallback for the bookkeeping case. */
function mintId(prefix: string): string {
	const rnd =
		typeof crypto !== 'undefined' && 'randomUUID' in crypto
			? crypto.randomUUID()
			: Math.random().toString(36).slice(2) + Date.now().toString(36);
	return `${prefix}:${rnd}`;
}
export function mintBeanId(): string {
	return mintId('bean');
}
export function mintRoasterId(): string {
	return mintId('roaster');
}

// ── Pure helpers — delegate to the wasm core ───────────────────────────

/**
 * Classify a 1..10 roast level into a named band: `1–3 → 'light'`,
 * `4–6 → 'medium'`, `7–10 → 'dark'`. Returns `null` for a `null` level.
 * Delegates to `de1_domain::roast_band` via the wasm bridge.
 */
export function roastBand(level: number | null): Roast | null {
	if (level == null) return null;
	const rounded = Math.round(level);
	if (!Number.isFinite(rounded)) return null;
	return (wasmRoastBand(rounded) ?? null) as Roast | null;
}

/** The roast level a quick-set pill maps to: light→1, medium→5, dark→10. */
export const ROAST_PILL_LEVEL: Readonly<Record<Roast, number>> = {
	light: 1,
	medium: 5,
	dark: 10
};

/**
 * Finer-grained 5-band classification for the RoastSlider display label —
 * the design's slider shows five band labels (Light / Med-light / Medium /
 * Med-dark / Dark) under the 1..10 track. Returns `'—'` when the level is
 * unset.
 *
 * Mapping (1..10 → label):
 *
 * - `1..=2`  → `'Light'`
 * - `3..=4`  → `'Med-light'`
 * - `5`      → `'Medium'`
 * - `6..=7`  → `'Med-dark'`
 * - `8..=10` → `'Dark'`
 *
 * The 3-band {@link roastBand} stays canonical and rides on every
 * `RoastBand` comparison in the freshness math — this is purely a
 * UI-display helper for the slider. Delegates to `de1_domain::roast_band5`
 * via the wasm bridge so web and Android share the one mapping; the `'—'`
 * placeholder for an unset level stays shell-side.
 */
export function roastBand5(level: number | null): string {
	if (level == null) return '—';
	return wasmRoastBand5(Math.round(level)) ?? '—';
}

/**
 * Bag-state classifier for the library tile / drawer: which section a bag
 * belongs in (`'active' | 'frozen' | 'archived'`) and the dot colour token
 * for the status pip. The freshness window is *not* this — bag state is
 * about user lifecycle (open / sealed / frozen / done), not roast age.
 */
export type BagState = 'archived' | 'frozen' | 'active';

/** Bag-state label for grouping in the bags grid. */
export function bagState(bean: Bean): BagState {
	if (bean.archivedAt != null) return 'archived';
	if (bean.frozenOn && !bean.defrostedOn) return 'frozen';
	return 'active';
}

/**
 * Whole days between a `yyyy-mm-dd` roast date and `asOf` (default: now).
 * Returns `null` when no roast date is set; clamped at `0` so a future-dated
 * roast never reads negative. A plain calendar diff — for a bag's roast age
 * use {@link beanDaysOffRoast}, which pauses the count while frozen.
 */
export function daysOffRoast(
	roastedOn: string | null,
	asOf: number | Date = Date.now()
): number | null {
	if (!roastedOn) return null;
	const nowMs = asOf instanceof Date ? asOf.getTime() : asOf;
	const days = wasmDaysOffRoast(roastedOn, null, null, nowMs);
	return days == null ? null : days;
}

/**
 * A bag's days off roast with the core's freeze-pause: days spent frozen
 * don't age the bag (still frozen → the count stops at `frozenOn`; thawed →
 * the frozen span is subtracted). Use this wherever the number describes a
 * *bag* rather than a bare date — it is what makes the day count agree with
 * the "frozen" pip sitting next to it.
 */
export function beanDaysOffRoast(
	bean: Pick<Bean, 'roastedOn'> & Partial<Pick<Bean, 'frozenOn' | 'defrostedOn'>>,
	asOf: number | Date = Date.now()
): number | null {
	if (!bean.roastedOn) return null;
	const nowMs = asOf instanceof Date ? asOf.getTime() : asOf;
	const days = wasmDaysOffRoast(
		bean.roastedOn,
		bean.frozenOn ?? null,
		bean.defrostedOn ?? null,
		nowMs
	);
	return days == null ? null : days;
}

/** A bean's rest verdict against the ideal window for its roast band. */
export type Freshness = 'best' | 'ok' | 'bad';

/** Rate days-off-roast against the band's ideal window. */
export function roastFreshness(
	band: Roast | null,
	days: number | null
): Freshness | null {
	if (band == null || days == null) return null;
	return (wasmRoastFreshness(band, days) ?? null) as Freshness | null;
}

/**
 * The bean's freshness verdict for the status pip — band-aware + frozen-gated.
 * The single source for its consumers (BeanTile, BeanDrawer; previously
 * each re-derived it). Mirrors Android's
 * `freshnessVerdict` (BeanFormat.kt) step-for-step:
 *  1. a frozen bag (`frozenOn` set, not yet defrosted) pauses the window → `'frozen'`;
 *  2. no roast date → unknown (`null`);
 *  3. else rate days-off-roast against the roast band, defaulting an unset roast
 *     level to `'medium'` — the medium-band fallback web was missing, so a
 *     roast-dated but level-less bag now gets a coloured pip like Android.
 */
export function beanFreshness(
	bean: Pick<Bean, 'roastLevel' | 'roastedOn'> & Partial<Pick<Bean, 'frozenOn' | 'defrostedOn'>>
): Freshness | 'frozen' | null {
	if (bean.frozenOn && !bean.defrostedOn) return 'frozen';
	// Freeze-aware: a defrosted bag's frozen span doesn't count against it.
	const days = beanDaysOffRoast(bean);
	if (days == null) return null;
	return roastFreshness(roastBand(bean.roastLevel) ?? 'medium', days);
}

/**
 * The status-dot colour token for a [beanFreshness] verdict, matching Android's
 * `freshnessColor` semantics: best → green, ok → amber, bad → red, frozen → icy
 * blue (`--info`), unknown → neutral tint.
 */
export function freshnessColor(f: Freshness | 'frozen' | null): string {
	switch (f) {
		case 'best':
			return 'var(--success)';
		case 'ok':
			return 'var(--warning)';
		case 'bad':
			return 'var(--danger)';
		case 'frozen':
			return 'var(--info)';
		default:
			return 'rgba(var(--tint-rgb), 0.4)';
	}
}

/**
 * One-line label summarising a bag — `"Yirgacheffe · Counter Culture · 14d off
 * roast"`. Pieces that are unset are omitted; the dot-separator collapses.
 * Mirrors `de1_domain::Bean::display_summary`.
 */
export function beanDisplaySummary(
	bean: Bean,
	roaster: Roaster | null,
	asOf: number | Date = Date.now()
): string {
	const parts: string[] = [];
	const name = bean.name.trim();
	const country = bean.origin.country?.trim() ?? '';
	if (name) parts.push(name);
	else if (country) parts.push(country);
	const roasterName = roaster?.name.trim();
	if (roasterName) parts.push(roasterName);
	const days = beanDaysOffRoast(bean, asOf);
	if (days != null) parts.push(`${days}d off roast`);
	return parts.join(' · ');
}

// ── Legacy migration ───────────────────────────────────────────────────

/**
 * The pre-library single-bean shape — `{ roaster, type, roastedOn, roastLevel,
 * grinder }` stored under `crema.bean.current.v1`. Kept here so the library
 * store can migrate it forward on first load.
 */
export interface LegacyCurrentBean {
	roaster: string;
	type: string;
	roastedOn: string | null;
	roastLevel: number | null;
	grinder: string;
}

/**
 * Migrate the old single-bean record into a fresh library {@link Bean} plus
 * (optionally) a {@link Roaster} synthesised from the legacy roaster string.
 * Returns `null` when the legacy record is empty (nothing to migrate). The
 * legacy `type` becomes the new `name`; the legacy `roaster` is promoted to
 * a Roaster row when non-empty.
 */
export function migrateLegacyCurrentBean(raw: unknown): {
	bean: Bean;
	roaster: Roaster | null;
} | null {
	if (typeof raw !== 'object' || raw === null) return null;
	const obj = raw as Record<string, unknown>;
	// Accept either the v1 shape (roaster + type) or the earliest shape (name).
	const roasterStr =
		typeof obj.roaster === 'string' ? obj.roaster.trim() : '';
	const typeStr =
		typeof obj.type === 'string'
			? obj.type.trim()
			: typeof obj.name === 'string'
				? obj.name.trim()
				: '';
	const grinderStr = typeof obj.grinder === 'string' ? obj.grinder.trim() : '';
	const roastedOn = typeof obj.roastedOn === 'string' ? obj.roastedOn : null;
	// roastLevel can be a number or a legacy band word.
	let roastLevel: number | null = null;
	const rawLevel = obj.roastLevel;
	if (typeof rawLevel === 'number' && Number.isFinite(rawLevel)) {
		roastLevel = Math.max(1, Math.min(10, Math.round(rawLevel)));
	} else if (rawLevel === 'light' || rawLevel === 'medium' || rawLevel === 'dark') {
		roastLevel = ROAST_PILL_LEVEL[rawLevel];
	}

	// Empty → nothing to migrate.
	if (!roasterStr && !typeStr && !roastedOn && roastLevel == null && !grinderStr) {
		return null;
	}

	const roaster = roasterStr ? blankRoaster(roasterStr) : null;
	const bean = blankBean();
	bean.name = typeStr || roasterStr || 'Imported bean';
	// An old setting, not a new bag: its size was never recorded.
	bean.bagSize = 0;
	bean.remaining = 0;
	bean.roasterId = roaster?.id ?? null;
	bean.roastedOn = roastedOn;
	bean.roastLevel = roastLevel;
	bean.grinder = grinderStr;
	// Through the library migration like any older bag (#488).
	bean.grinds = null;
	bean.favourite = true; // The legacy active bean → pinned to the brew strip.
	return { bean, roaster };
}

// ── Defensive deserialiser ─────────────────────────────────────────────

/**
 * Coerce a stored `unknown` into a valid {@link Bean}, filling missing fields
 * from defaults and silently skipping wrong-typed ones. Never throws — used on
 * load so a stale shape cannot crash the app. Delegates to
 * `de1_domain::coerce_bean` via wasm (CORE2) so every shell normalises stored
 * rows identically; `null` when the row isn't an object or lacks `id`/`name`.
 * The legacy `bagSizeG`/`remainingG` keys still migrate on read (core-side).
 */
export function coerceBean(raw: unknown): Bean | null {
	const out = wasmCoerceBean(JSON.stringify(raw) ?? 'null', Date.now());
	return out == null ? null : (JSON.parse(out) as Bean);
}

/**
 * A new bag copied from `src` — the library's "Duplicate" action, delegated to
 * `de1_domain::duplicate_bean` so Android copies identically: a fresh id,
 * `"<name> (copy)"`, new timestamps, and none of the original's remote links
 * (Visualizer id, Beanconqueror id), photo ref, tombstone, archive or pin.
 */
export function duplicateBean(src: Bean, newId: string = mintBeanId(), nowMs = Date.now()): Bean {
	return JSON.parse(wasmDuplicateBeanJson(JSON.stringify(src), newId, nowMs)) as Bean;
}

/**
 * "Duplicate roaster" (#635): the core's copy (`de1_domain::duplicate_roaster`),
 * as Android makes it — the first free "X (copy)" / "X (copy n)" name among
 * `existingNames`, a new id, no merge link, no Visualizer id; bags stay on
 * the original.
 */
export function duplicateRoaster(
	src: Roaster,
	existingNames: readonly string[],
	newId: string = mintRoasterId(),
	nowMs = Date.now()
): Roaster {
	return JSON.parse(
		wasmDuplicateRoasterJson(JSON.stringify({ source: src, existingNames, newId, nowMs }))
	) as Roaster;
}

/**
 * The row a bag deleted on this device leaves (#488 review S5) —
 * `de1_domain::bean_tombstone`, as Android: its id, Visualizer id, the
 * signature fields and the stamps, nothing the user wrote.
 */
export function beanTombstone(bean: Bean, nowMs = Date.now()): Bean {
	return JSON.parse(wasmBeanTombstoneJson(JSON.stringify(bean), nowMs)) as Bean;
}

/**
 * The row a roaster on Visualizer deleted on this device leaves (#488 review
 * SF1, core `roaster_tombstone`): the id, name, Visualizer id, the two stamps
 * and `deletedAt`, so the next pull doesn't add it back. Hidden from every
 * live read.
 */
export function roasterTombstone(roaster: Roaster, nowMs = Date.now()): Roaster {
	return JSON.parse(wasmRoasterTombstoneJson(JSON.stringify(roaster), nowMs)) as Roaster;
}

/**
 * `bean` with its Frozen switch set — `de1_domain::set_bean_frozen`, the rule
 * Android uses too. Freezing stamps today; defrosting stamps `defrostedOn` and
 * keeps `frozenOn`; refreezing carries the earlier frozen span. Only
 * `frozenOn` / `defrostedOn` change, and days off roast never moves.
 */
export function setBeanFrozen(bean: Bean, frozen: boolean, nowMs = Date.now()): Bean {
	return JSON.parse(wasmSetBeanFrozenJson(JSON.stringify(bean), frozen, nowMs)) as Bean;
}

/**
 * A bag editor's Save — `de1_domain::merge_bean_edit`, the rule Android uses
 * too (save-boundaries review F2): the fields the user changed (`edited`
 * against `base`, the bag the editor opened on) applied onto `current`, the bag
 * as stored now, so a shot's debit or a sync during the edit stands. Nested
 * `origin` / `metadata` merge key by key. `updatedAt` is bumped only when the
 * result differs from `current`. Throws on a row the core can't read.
 */
export function mergeBeanEdit(base: Bean, edited: Bean, current: Bean, nowMs = Date.now()): Bean {
	return JSON.parse(
		wasmMergeBeanEditJson(JSON.stringify(base), JSON.stringify(edited), JSON.stringify(current), nowMs)
	) as Bean;
}

/**
 * The bag editor's Remaining — `de1_domain::edited_remaining`, the rule
 * Android uses too (REVIEW-CORE H6), both shown while editing and saved:
 * Remaining set here stands; a new bag, or one that had no size, starts full;
 * a bag that had a size keeps its remaining, so resizing one that ran out
 * leaves it empty (a resize is a correction, not a refill). `base` is the bag
 * the editor opened on, `null` for a new bag.
 */
export function editedRemaining(
	base: Bean | null,
	bagSize: number,
	remaining: number,
	remainingTouched: boolean
): number {
	return JSON.parse(
		wasmEditedRemainingJson(JSON.stringify({ base: base ?? undefined, bagSize, remaining, remainingTouched }))
	) as number;
}

/** A roaster editor's Save — {@link mergeBeanEdit} for a roaster (`de1_domain::merge_roaster_edit`). */
export function mergeRoasterEdit(
	base: Roaster,
	edited: Roaster,
	current: Roaster,
	nowMs = Date.now()
): Roaster {
	return JSON.parse(
		wasmMergeRoasterEditJson(JSON.stringify(base), JSON.stringify(edited), JSON.stringify(current), nowMs)
	) as Roaster;
}

/**
 * Coerce a stored `unknown` into a valid {@link Roaster}; `null` on garbage.
 * Delegates to `de1_domain::coerce_roaster` via wasm (CORE2).
 */
export function coerceRoaster(raw: unknown): Roaster | null {
	const out = wasmCoerceRoaster(JSON.stringify(raw) ?? 'null', Date.now());
	return out == null ? null : (JSON.parse(out) as Roaster);
}
