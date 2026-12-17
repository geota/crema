//! Roast-classification helpers for the **current bean** — the bag of
//! coffee being pulled.
//!
//! Three pure helpers shared by every shell:
//!
//! - [`roast_band`] — classify a 1..10 roast level into a named band
//!   (`Light` / `Medium` / `Dark`), the same band the Visualizer v2
//!   `.shot.json` `bean.roast_level` field encodes.
//! - [`days_off_roast`] — whole days between an ISO `yyyy-mm-dd` roast
//!   date and a "now" timestamp, computed on UTC calendar days so the
//!   readout is stable across the day.
//! - [`roast_freshness`] — rate that day count against the ideal rest
//!   window for its band, the verdict (`Best` / `Ok` / `Bad`) that
//!   drives the bean card's status dot.
//!
//! This module covers the pure classification helpers only. A typed
//! bean shape and the profile-roast inference (`roastFromProfile`) are
//! explicitly deferred until Android starts modelling beans.
//!
//! **2026-05-23 — Bean library types added.** The
//! per-bag canonical types ([`Bean`], [`Roaster`], [`BeanOrigin`],
//! [`BeanMix`], [`ShotBean`]) now live here and are emitted to every
//! shell via `#[typeshare]`. Pure helpers ([`BeanRecord::is_off_roast`],
//! [`BeanRecord::display_summary`], [`Bean::freshness_band`]) ride on
//! the same module so every shell consumes the same classification.

use serde::{Deserialize, Serialize};
use typeshare::typeshare;

/// A coffee roast level, categorized into a named band — the same scale
/// Visualizer's v2 `.shot.json` `bean.roast_level` field uses (1..10 with
/// 1 = lightest, 10 = darkest, in three equal-ish bands). Serializes as
/// the lowercase wire spelling (`"light"` / `"medium"` / `"dark"`) to
/// match the shell's `Roast` type alias and the v2 JSON contract.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RoastBand {
    /// Light roast — 1..3 on the Visualizer scale.
    Light,
    /// Medium roast — 4..6 on the Visualizer scale.
    Medium,
    /// Dark roast — 7..10 on the Visualizer scale.
    Dark,
}

impl RoastBand {
    /// The lowercase wire string for this band (`"light"` / `"medium"` /
    /// `"dark"`) — the same spelling the shell's `Roast` type alias uses.
    pub fn as_str(self) -> &'static str {
        match self {
            RoastBand::Light => "light",
            RoastBand::Medium => "medium",
            RoastBand::Dark => "dark",
        }
    }

    /// Parse a lowercase wire string (`"light"` / `"medium"` / `"dark"`) back
    /// into a [`RoastBand`]; `None` for any other spelling. The inverse of
    /// [`as_str`](Self::as_str) — the typed parse the bridges call instead of
    /// re-matching the wire strings inline.
    pub fn from_wire_str(s: &str) -> Option<RoastBand> {
        match s {
            "light" => Some(RoastBand::Light),
            "medium" => Some(RoastBand::Medium),
            "dark" => Some(RoastBand::Dark),
            _ => None,
        }
    }
}

/// A bean's rest verdict against the ideal degas window for its
/// [`RoastBand`]. Serializes as lowercase (`"best"` / `"ok"` / `"bad"`),
/// matching the shell's `Freshness` type alias.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RoastFreshness {
    /// Inside the green window — the best part of the bean's life.
    Best,
    /// Still drinkable but outside the green window — too gassy below it,
    /// fading above it.
    Ok,
    /// Past the rest window — the bean is stale.
    Bad,
}

impl RoastFreshness {
    /// The lowercase wire string for this verdict.
    pub fn as_str(self) -> &'static str {
        match self {
            RoastFreshness::Best => "best",
            RoastFreshness::Ok => "ok",
            RoastFreshness::Bad => "bad",
        }
    }
}

/// Per-band rest windows, in days off roast:
/// - `green` is the `[low, high]` best window;
/// - `ok_high` is the upper bound of the still-drinkable fading window —
///   past it the bean is stale.
///
/// Below the green window the bean also only rates `ok` (still too
/// gassy / unstable). The windows differ because degassing tracks bean
/// density: darker beans are porous and degas fast (earliest, shortest
/// window); light roasts are dense, hold CO₂ longest, and need the most
/// rest.
struct RestWindow {
    green: (i64, i64),
    ok_high: i64,
}

/// Dark — best 4–10, ok 0–3 / 11–14, bad 15+.
const DARK_WINDOW: RestWindow = RestWindow {
    green: (4, 10),
    ok_high: 14,
};
/// Medium — best 6–14, ok 0–5 / 15–21, bad 22+.
const MEDIUM_WINDOW: RestWindow = RestWindow {
    green: (6, 14),
    ok_high: 21,
};
/// Light — best 10–24, ok 0–9 / 25–35, bad 36+.
const LIGHT_WINDOW: RestWindow = RestWindow {
    green: (10, 24),
    ok_high: 35,
};

/// Milliseconds per UTC day. Calendar days are not constant length under
/// DST, but the days-off-roast math is done in UTC, where every day is
/// exactly 86 400 000 ms.
const MS_PER_DAY: i64 = 86_400_000;

/// Classify a 1..10 roast level into a named [`RoastBand`]:
///
/// - `1..=3` → [`RoastBand::Light`]
/// - `4..=6` → [`RoastBand::Medium`]
/// - `7..=10` → [`RoastBand::Dark`]
///
/// Values outside 1..10 are clamped into range first (negative levels
/// read as Light; large levels read as Dark). The 1..10 scale is the
/// Visualizer v2 `bean.roast_level` contract.
pub fn roast_band(level: i32) -> RoastBand {
    let clamped = level.clamp(1, 10);
    if clamped <= 3 {
        RoastBand::Light
    } else if clamped <= 6 {
        RoastBand::Medium
    } else {
        RoastBand::Dark
    }
}

/// Finer 5-bucket **display** label for a 1..10 roast level — the roast
/// slider caption and library tile pill:
///
/// - `1..=2`  → `"Light"`
/// - `3..=4`  → `"Med-light"`
/// - `5`      → `"Medium"`
/// - `6..=7`  → `"Med-dark"`
/// - `8..=10` → `"Dark"`
///
/// Values outside 1..10 are clamped into range first. This is **display
/// only**: every freshness comparison and filter rides on the canonical
/// 3-band [`roast_band`] — this just gives the UI a finer caption. Both
/// shells render these exact strings.
pub fn roast_band5(level: i32) -> &'static str {
    match level.clamp(1, 10) {
        1..=2 => "Light",
        3..=4 => "Med-light",
        5 => "Medium",
        6..=7 => "Med-dark",
        _ => "Dark",
    }
}

#[cfg(test)]
mod roast_band5_tests {
    use super::roast_band5;

    #[test]
    fn maps_every_bucket_and_clamps_out_of_range() {
        // The exact strings both shells used to hand-roll.
        let cases = [
            (1, "Light"),
            (2, "Light"),
            (3, "Med-light"),
            (4, "Med-light"),
            (5, "Medium"),
            (6, "Med-dark"),
            (7, "Med-dark"),
            (8, "Dark"),
            (10, "Dark"),
        ];
        for (level, label) in cases {
            assert_eq!(roast_band5(level), label, "level {level}");
        }
        // Out of range clamps into 1..=10 (≤0 → Light, >10 → Dark).
        assert_eq!(roast_band5(0), "Light");
        assert_eq!(roast_band5(-3), "Light");
        assert_eq!(roast_band5(99), "Dark");
    }
}

/// Whole calendar days (UTC) between an ISO `yyyy-mm-dd` roast date and
/// the `now_unix_ms` reference time — the bean's "days off roast".
///
/// Returns `None` when the date string is malformed (not 10 chars in
/// `yyyy-mm-dd` shape, or non-numeric / out-of-range parts). The result
/// is clamped at `0` so a future-dated roast never reads negative.
///
/// The arithmetic is done on the calendar day only (UTC midnight of
/// each day), so a shot pulled at any time of day reports a stable
/// integer — matching the shell implementation.
///
/// `now_unix_ms` is a parameter rather than a wall-clock read so the
/// core stays sans-IO; the shell passes `Date.now()` at the call site.
///
/// Days spent frozen do not age the bag (the freeze-pause promised on
/// [`Bean::frozen_on`]): while `frozen_on` is set and `defrosted_on` is
/// not, the count stops at the freeze date; once defrosted, the frozen
/// span is subtracted. A malformed freeze date, a freeze before the
/// roast date, or a defrost before the freeze is ignored rather than
/// poisoning the count. Pass `None, None` for a plain calendar diff.
pub fn days_off_roast(
    roasted_on: &str,
    frozen_on: Option<&str>,
    defrosted_on: Option<&str>,
    now_unix_ms: i64,
) -> Option<i64> {
    let roast_unix_ms = parse_iso_date_to_unix_ms(roasted_on)?;
    // Floor-divide `now_unix_ms` to the UTC midnight of "today" so the
    // result is the integer day count regardless of the time of day
    // `now` is read at. Rust's integer `div_euclid` floors toward
    // negative infinity, matching the JS `Math.floor` semantics.
    let today_unix_ms = now_unix_ms.div_euclid(MS_PER_DAY) * MS_PER_DAY;
    let total = (today_unix_ms - roast_unix_ms).div_euclid(MS_PER_DAY);

    let frozen_ms = frozen_on
        .and_then(parse_iso_date_to_unix_ms)
        .filter(|f| *f >= roast_unix_ms);
    let Some(frozen_ms) = frozen_ms else {
        return Some(total.max(0));
    };
    match defrosted_on.and_then(parse_iso_date_to_unix_ms) {
        // Still frozen: the counter stopped the day the bag went in
        // (capped at today so a future-dated freeze cannot inflate it).
        None => {
            let capped = frozen_ms.min(today_unix_ms);
            Some((capped - roast_unix_ms).div_euclid(MS_PER_DAY).max(0))
        }
        // Thawed: subtract the frozen span from the running total (none
        // yet for a freeze dated after today).
        Some(defrosted_ms) if defrosted_ms >= frozen_ms => {
            let span_days = (defrosted_ms.min(today_unix_ms) - frozen_ms)
                .div_euclid(MS_PER_DAY)
                .max(0);
            Some((total - span_days).max(0))
        }
        // Defrost recorded before the freeze — malformed pair; ignore.
        Some(_) => Some(total.max(0)),
    }
}

/// Rate how a bean's `days` off roast sits against the ideal rest window
/// for its `band` — the bean card's status dot.
///
/// - [`RoastFreshness::Best`] inside the band's green window;
/// - [`RoastFreshness::Bad`] past the `ok_high` ceiling;
/// - [`RoastFreshness::Ok`] either side in between (still too gassy
///   below the green window, fading above it).
///
/// Days are clamped at 0 (negative day counts cannot reach the green
/// window and read as `Ok`).
pub fn roast_freshness(band: RoastBand, days: i64) -> RoastFreshness {
    let w = match band {
        RoastBand::Light => LIGHT_WINDOW,
        RoastBand::Medium => MEDIUM_WINDOW,
        RoastBand::Dark => DARK_WINDOW,
    };
    if days >= w.green.0 && days <= w.green.1 {
        RoastFreshness::Best
    } else if days > w.ok_high {
        RoastFreshness::Bad
    } else {
        RoastFreshness::Ok
    }
}

/// Parse an ISO `yyyy-mm-dd` date string into Unix-epoch milliseconds at
/// UTC midnight. Returns `None` on a malformed string — anything that
/// is not exactly 10 ASCII characters in `dddd-dd-dd` shape, with parts
/// that are not in calendar range.
///
/// Calendar validation is deliberately coarse (month 1..=12,
/// day-of-month 1..=31) — refusing 2024-02-30 is not the job of this
/// parser; the caller's source data is the bean editor, which already
/// constrains input via a `<input type="date">`. A grossly-invalid
/// string still reports `None` rather than panicking.
fn parse_iso_date_to_unix_ms(s: &str) -> Option<i64> {
    let bytes = s.as_bytes();
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return None;
    }
    let year: i32 = s.get(0..4)?.parse().ok()?;
    let month: u32 = s.get(5..7)?.parse().ok()?;
    let day: u32 = s.get(8..10)?.parse().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    days_from_civil(year, month, day).map(|d| d * MS_PER_DAY)
}

/// Convert a (year, month, day) UTC date to whole days since the Unix
/// epoch (1970-01-01 UTC), using Howard Hinnant's `days_from_civil`
/// algorithm — branch-free and exact for any Gregorian date in the
/// `i32` year range.
///
/// Returns `None` on overflow (the multiplication / addition stays
/// within `i64` for any plausible roast date, but the helper is
/// defensive in case the caller passes a year far outside the
/// representable range).
fn days_from_civil(y: i32, m: u32, d: u32) -> Option<i64> {
    // Hinnant's algorithm: shift March 1 to be the first day of the
    // "year" so leap-day arithmetic is uniform.
    let y = i64::from(if m <= 2 { y - 1 } else { y });
    let m = i64::from(m);
    let d = i64::from(d);
    let era = if y >= 0 { y } else { y - 399 }.div_euclid(400);
    let yoe = y - era * 400; // [0, 399]
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1; // [0, 365]
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy; // [0, 146096]
    // Days since 0000-03-01, then shift the epoch to 1970-01-01.
    era.checked_mul(146_097)?
        .checked_add(doe)?
        .checked_sub(719_468)
}

// ───────────────────────────────────────────────────────────────────
// Bean library — per-bag identity types.
//
// `Bean` is *a bag of coffee* (the unit of stock the user manages).
// `Roaster` is *the roastery* that produced one or more bags. Both are
// owned by the shell's localStorage / IndexedDB / Room store; the core
// just defines the shape (sans-IO) so every shell consumes the same
// thing. A snapshot of the active bean ([`ShotBean`]) is frozen onto
// each completed shot — denormalised on purpose so a later rename does
// not retroactively rewrite history.
// ───────────────────────────────────────────────────────────────────

/// Whether a bag of coffee is a single-origin lot or a blend. `None` =
/// unknown / unset. Serialises as the lowercase wire string
/// (`"single"` / `"blend"`) to match the TS shell's typed string union.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BeanMix {
    /// A single-origin lot (one farm / region / process).
    Single,
    /// A blend of two or more components.
    Blend,
}

/// Whether a bag is roasted for espresso, filter, or both. `None` on the
/// owning [`Bean`] = unset; the value never serialises as `"unknown"`
/// (the user picks one of the three or leaves it blank). Lowercase wire
/// strings match the TS shell convention.
///
/// Imported from Beanconqueror's `bean_roasting_type` field, which uses
/// the same three categories plus an `Unknown` sentinel that we map to
/// `None` on the bag.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BeanRoastType {
    /// Roasted for espresso pulls — typically a darker development.
    Espresso,
    /// Roasted for filter / pour-over.
    Filter,
    /// Roasted to work for both espresso and filter (industry term).
    Omni,
}

/// Origin metadata for a bag — country, region, farm, and the rest of
/// the upstream provenance fields. All optional: a fresh bean's origin
/// starts empty and the user fills in whatever the bag label shows.
/// Mirrors Visualizer's CoffeeBag origin fields so the sync mapping is
/// 1:1.
#[typeshare]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BeanOrigin {
    /// Country of origin — `"Ethiopia"`, `"Ethiopia / Colombia"` for a blend.
    pub country: Option<String>,
    /// Region within the country — `"Yirgacheffe"`, `"Nyeri"`.
    pub region: Option<String>,
    /// Farm name — `"Hambela Estate"`.
    pub farm: Option<String>,
    /// Farmer / producer name — `"Tarekech Geleta"`.
    pub farmer: Option<String>,
    /// Cultivar / variety — `"Geisha"`, `"SL28 / SL34"`.
    pub variety: Option<String>,
    /// Elevation, free text — `"1900-2100 masl"`. Free-form because real
    /// bags inconsistently report m / masl / ft / a range / a single.
    pub elevation: Option<String>,
    /// Process — `"Washed"`, `"Natural"`, `"Anaerobic"`. Free-form for the
    /// same reason as `elevation`.
    pub processing: Option<String>,
    /// Harvest time — `"2024 Spring"`, `"October 2024"`.
    pub harvest_time: Option<String>,
}

/// One bag of coffee — a row in the bean library. This is
/// the central entity: shots reference one by id, and a snapshot
/// ([`ShotBean`]) is frozen onto each completed shot. The core owns the
/// shape so every shell (web, Android, future iOS) consumes the same
/// type via `#[typeshare]`.
///
/// CRUD lives in the shell — the core stays sans-IO and only defines
/// the shape, the conversion helpers and the pure classifiers. A fresh
/// bag is built via [`Bean::new`]; further edits ride on plain field
/// assignment (the shell store is responsible for `updated_at` bumps
/// and persistence).
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Bean {
    /// Stable id — `"bean:<uuid>"`. The shell mints this on create.
    pub id: String,
    /// Bean name — e.g. `"Geisha Esmeralda Lot 3"`. **Required.**
    pub name: String,
    /// FK into the roaster directory. `None` for a bag whose roaster was
    /// not recorded; the shell may opportunistically promote the
    /// roaster name from import to a proper [`Roaster`] row.
    pub roaster_id: Option<String>,
    /// ISO `yyyy-mm-dd` roast date.
    pub roasted_on: Option<String>,
    /// ISO `yyyy-mm-dd` opened-on date. Crema-only — drives the
    /// staleness signal alongside `roasted_on`.
    pub opened_on: Option<String>,
    /// ISO `yyyy-mm-dd` frozen-on date. Drives the freshness math's
    /// freeze-pause: a frozen bag's freshness counter is the days
    /// between `roasted_on` and `frozen_on`, paused while frozen.
    pub frozen_on: Option<String>,
    /// ISO `yyyy-mm-dd` defrosted-on date. Resumes the freshness
    /// counter from `defrosted_on`.
    pub defrosted_on: Option<String>,
    /// Roast level on Visualizer's 1..10 scale. The shell typically
    /// inputs via a 3-band quick-set (light=1, medium=5, dark=10) and
    /// uses [`roast_band`] to bucket back into the band word.
    pub roast_level: Option<u8>,
    /// Single-origin vs blend. `None` = not classified.
    pub mix: Option<BeanMix>,
    /// What the bag was roasted for — espresso, filter, or omni. `None`
    /// when the user hasn't picked. `#[serde(default)]` so older Bean
    /// records (pre-this-field) deserialise cleanly. Imported from
    /// Beanconqueror's `bean_roasting_type` (its `Unknown` value maps
    /// to `None`).
    #[serde(default)]
    pub roast_type: Option<BeanRoastType>,
    /// Decaf flag — `false` by default.
    #[serde(default)]
    pub decaf: bool,
    /// Provenance metadata. Empty struct by default.
    #[serde(default)]
    pub origin: BeanOrigin,
    /// Bag size, grams. `0.0` when unknown. Unit lives in the doc
    /// comment, not the field name, per the locked-in naming rule
    /// (`docs/44-pre-android-handoff.md`).
    #[serde(default)]
    pub bag_size: f32,
    /// Remaining weight in the bag, grams. Debited by every shot and logged
    /// brew attributed to the bag. `0.0` is both "unknown" and "empty": the
    /// two only differ by whether the bag declares a [`bag_size`](Self::bag_size),
    /// and [`bag_stock`] is the one place that reads that difference.
    #[serde(default)]
    pub remaining: f32,
    /// Quality score — free text per Visualizer (`"88"`, `"A-"`).
    #[serde(default)]
    pub quality_score: String,
    /// Tasting notes — multi-line free text.
    #[serde(default)]
    pub tasting_notes: String,
    /// User star rating 0..5; `0` = unrated.
    #[serde(default)]
    pub rating: u8,
    /// Where the bag was bought — `"Counter Culture · Durham"`.
    pub place_of_purchase: Option<String>,
    /// What the bag cost — currency-less number in the user's local
    /// units (Crema doesn't track currency yet). `None` = unrecorded.
    /// Imported from Beanconqueror's `cost` field when present.
    #[serde(default)]
    pub cost: Option<f32>,
    /// URL to buy again — Visualizer / roaster / store link.
    pub url: Option<String>,
    /// Free-form notes (not the tasting box).
    #[serde(default)]
    pub notes: String,
    /// Pinned to the brew-page bean picker strip.
    #[serde(default)]
    pub favourite: bool,
    /// Unix epoch ms when the bag was archived; `None` = active.
    #[typeshare(serialized_as = "Option<I64>")]
    pub archived_at: Option<i64>,
    /// Bean-scoped grinder name — `"Niche Zero"`. Bean-scoped because a
    /// grind setting only means something paired with the grinder it
    /// was measured on.
    #[serde(default)]
    pub grinder: String,
    /// Bean-scoped grinder click / setting — `"1.2"`, `"6 + a tooth"`.
    #[serde(default)]
    pub grinder_setting: String,
    /// The grinds saved on this bag, one per grinder, at most one starred
    /// ("this bag's grinder") (#488; [`crate::bag_grind`]). `None` = not
    /// migrated yet: the library migration turns the old `grinder_setting`
    /// into a row ([`crate::grinder::migrate_grinder_library`]). Crema-only:
    /// a Visualizer pull and an older import or restore row (`None`) keep the
    /// local value (review F7). Omitted when `None`, so older bytes don't
    /// change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grinds: Option<Vec<crate::bag_grind::BagGrind>>,
    /// The old `grinder_setting` is still waiting to become a saved grind
    /// although `grinds` is `Some`: a save made the list before the library
    /// migration ran on this bag (a Quick Save while the settings were
    /// quarantined, save-boundaries follow-up 60). The migration folds it in
    /// without overwriting a row for the same grinder, then clears this.
    /// `None` = nothing waiting (or `grinds` is `None`, which waits anyway).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub legacy_grind_pending: Option<bool>,
    /// Free-form user tags — e.g. `"daily-driver"`, `"comp"`, `"experimental"`.
    /// Defaults to an empty list. Serialised as `tags` so the JSON contract
    /// matches the [`crate::Profile`] tag pattern.
    #[serde(default)]
    pub tags: Vec<String>,
    /// The profile auto-loaded when this bean is activated on the Brew
    /// page (the "linked profile"). `None` = no link. Stores the profile
    /// id only; a dangling id (profile deleted, cross-device import of a
    /// device-local custom) is tolerated by every consumer. Local-only —
    /// never pushed to Visualizer. Defaults so older Bean JSON
    /// deserialises cleanly.
    #[serde(default)]
    pub linked_profile_id: Option<String>,
    /// Visualizer `coffee_bag.id` once pushed.
    pub visualizer_id: Option<String>,
    /// Visualizer **catalogue** coffee-bag id (`canonical_coffee_bag_id`) —
    /// set when the user picked this bag from the Visualizer catalogue
    /// search. Sent on the bag write so the remote bag links to the shared
    /// catalogue entry; read back from the bag list on pull. `None` = not
    /// linked. Defaults so older Bean JSON deserialises cleanly.
    #[serde(default)]
    pub canonical_coffee_bag_id: Option<String>,
    /// Visualizer **catalogue** roaster id (`canonical_roaster_id`) of the
    /// picked catalogue bag's roaster. Round-trips through the bag's
    /// `metadata.crema` block (the coffee-bag wire has no roaster-link
    /// field) and seeds the roaster row's [`Roaster::catalogue_roaster_id`].
    /// `None` = not linked. Defaults so older Bean JSON deserialises cleanly.
    #[serde(default)]
    pub canonical_roaster_id: Option<String>,
    /// Unix epoch ms when this bag was soft-deleted, or `None` when
    /// active. Required for cross-device sync tombstone propagation:
    /// on the next sync push, the remote row is DELETEd and the local
    /// tombstone is garbage-collected. Defaults to `None` so older
    /// `Bean` JSON deserialises cleanly.
    #[serde(default)]
    #[typeshare(serialized_as = "Option<I64>")]
    pub deleted_at: Option<i64>,
    /// Beanconqueror `bean.config.uuid` from a Bc import. Tracks
    /// provenance so a re-import skips beans we already know.
    pub beanconqueror_id: Option<String>,
    /// IndexedDB blob ref for the bag photo, if any.
    pub image_ref: Option<String>,
    /// Open JSON metadata. The escape valve for fields neither
    /// Visualizer nor Crema model first-class, but that an import
    /// (Beanconqueror) or future feature needs to keep round-tripping.
    /// Serialised as `serde_json::Value` so the wire format is a plain
    /// nested object. `serialized_as = "Json"` maps it to a real JSON type in
    /// the generated bindings (Kotlin `JsonElement`, TS `unknown`); without it
    /// typeshare emits a bare, unresolved `Value`.
    #[typeshare(serialized_as = "Json")]
    pub metadata: serde_json::Value,
    /// Unix epoch ms when this bag was created.
    #[typeshare(serialized_as = "I64")]
    pub created_at: i64,
    /// Unix epoch ms when this bag was last updated.
    #[typeshare(serialized_as = "I64")]
    pub updated_at: i64,
}

/// The bag's `remaining` (grams) after a pulled shot debits `dose_g`, floored
/// at 0 — or `None` when there is **nothing to debit**: the bag is already
/// empty (`remaining <= 0`), or the dose / remaining is non-positive or
/// non-finite. A `None` result is the caller's signal to do nothing at all — in
/// particular not to re-persist the bag or touch its `updated_at`.
///
/// The single source of truth for the burn-down + run-out (clamp-to-0) rule
/// *and* its no-op cases; both shells call it through the FFI (`de1_ffi` /
/// `de1_wasm`) so nothing drifts. It is deliberately unaware of bag size — that
/// is a "is this bag tracked?" display concern, and a positive `remaining`
/// already means a tracked, non-empty bag. Detecting the empty transition
/// (`Some(0.0)`) and the unrated-bag prompt stay the shell's job (UI).
#[must_use]
pub fn debit_remaining(remaining: f32, dose_g: f32) -> Option<f32> {
    if !remaining.is_finite() || remaining <= 0.0 || !dose_g.is_finite() || dose_g <= 0.0 {
        return None;
    }
    Some((remaining - dose_g).max(0.0))
}

/// The grams a debit of `dose_g` actually takes from a bag holding `remaining`:
/// the dose, or what was left when the dose empties the bag, or 0 when
/// [`debit_remaining`] has nothing to debit. What a shot row records as its
/// [`bag_debit`](crate::StoredShot::bag_debit), so a later move credits back no
/// more than the bag lost.
#[must_use]
pub fn debit_taken(remaining: f32, dose_g: f32) -> f32 {
    debit_remaining(remaining, dose_g).map_or(0.0, |_| dose_g.min(remaining))
}

/// Put `grams` back on a bag. Capped at `bag_size` when the bag declares one
/// (`> 0`; the bag may have been refilled or edited since the pull); with no
/// declared size the credit is uncapped.
///
/// Returns `None` when there is nothing to credit: a bad amount, a non-finite
/// or negative `remaining`, or a credit that changes nothing (already at the
/// cap). Callers persist (and touch `updated_at`) only on `Some`, as they do for
/// a debit. The grams come from [`row_debit`], which is what keeps an untracked
/// bag at 0: a row can only have taken grams from a bag that was tracked.
fn credit_remaining(remaining: f32, grams: f32, bag_size: f32) -> Option<f32> {
    if !remaining.is_finite() || remaining < 0.0 || !grams.is_finite() || grams <= 0.0 {
        return None;
    }
    let uncapped = remaining + grams;
    let next = if bag_size.is_finite() && bag_size > 0.0 {
        uncapped.min(bag_size)
    } else {
        uncapped
    };
    if next == remaining { None } else { Some(next) }
}

/// The grams a row took from its bag, for undoing that debit. A recorded
/// [`bag_debit`](crate::StoredShot::bag_debit) is the answer. A row from before
/// the field (`None`) took its whole `dose_g` if the bag still holds grams; an
/// empty bag counts as 0 because a row pulled on an empty bag took nothing and
/// can't be told from the row that emptied it, so an old row never invents grams.
fn row_debit(bag_debit: Option<f32>, remaining: f32, dose_g: f32) -> f32 {
    let recorded = bag_debit.unwrap_or(if remaining > 0.0 { dose_g } else { 0.0 });
    if recorded.is_finite() {
        recorded.max(0.0)
    } else {
        0.0
    }
}

/// The bag's `remaining` after a shot moves off it: the grams the row took go
/// back, capped at a declared `bag_size`. A recorded `bag_debit` says how many,
/// and a positive one proves the bag was tracked, so even a sizeless bag at 0
/// takes it. A row from before the field (`None`) took its `dose_g` if the bag
/// still holds grams and nothing if it is empty, so an untracked bag gains
/// nothing. `None` means nothing changes, so nothing is persisted.
#[must_use]
pub fn credit_shot_debit(
    remaining: f32,
    bag_size: f32,
    bag_debit: Option<f32>,
    dose_g: f32,
) -> Option<f32> {
    credit_remaining(remaining, row_debit(bag_debit, remaining, dose_g), bag_size)
}

/// What a dose edit on a logged brew does to the bag and the row.
struct Resettle {
    /// The bag's new `remaining`, or `None` when it stays as it is.
    remaining: Option<f32>,
    /// What the row now records as taken from the bag.
    bag_debit: f32,
}

fn resettle(
    remaining: f32,
    bag_size: f32,
    bag_debit: Option<f32>,
    old_dose: f32,
    new_dose: f32,
) -> Resettle {
    let dose = |d: f32| if d.is_finite() && d > 0.0 { d } else { 0.0 };
    let (old, new) = (dose(old_dose), dose(new_dose));
    let taken = row_debit(bag_debit, remaining, old);
    if !remaining.is_finite() || remaining < 0.0 {
        return Resettle {
            remaining: None,
            bag_debit: taken,
        };
    }
    if new < taken {
        return Resettle {
            remaining: credit_remaining(remaining, taken - new, bag_size),
            bag_debit: new,
        };
    }
    if new > old {
        let extra = new - old;
        return Resettle {
            remaining: debit_remaining(remaining, extra),
            bag_debit: taken + debit_taken(remaining, extra),
        };
    }
    Resettle {
        remaining: None,
        bag_debit: taken,
    }
}

/// Re-settle a bag when a logged brew's dose is edited after the fact. Only the
/// NET change moves: a bigger dose debits the difference ([`debit_remaining`],
/// floored at 0), and a dose below what the row took credits the difference back
/// (capped at `bag_size`). A dose that drops but stays
/// above what the row took changes nothing, because those grams never left the
/// bag. A non-positive / non-finite dose means "no dose" (0 g on that side).
///
/// `bag_debit` is what the row recorded, `None` for a row from before the field.
/// [`resettled_bag_debit`] is the row's new value.
///
/// Returns `None` when there is nothing to persist: `remaining` is non-finite /
/// negative, or the bag's weight doesn't change. Callers persist (and touch
/// `updated_at`) only on `Some`.
#[must_use]
pub fn resettle_remaining(
    remaining: f32,
    bag_size: f32,
    bag_debit: Option<f32>,
    old_dose: f32,
    new_dose: f32,
) -> Option<f32> {
    resettle(remaining, bag_size, bag_debit, old_dose, new_dose).remaining
}

/// What a row records as taken from its bag after the dose edit
/// [`resettle_remaining`] applies.
#[must_use]
pub fn resettled_bag_debit(
    remaining: f32,
    bag_size: f32,
    bag_debit: Option<f32>,
    old_dose: f32,
    new_dose: f32,
) -> f32 {
    resettle(remaining, bag_size, bag_debit, old_dose, new_dose).bag_debit
}

/// The per-brew dose assumed for a bag with no brew history yet — the
/// espresso default.
pub const DEFAULT_DOSE_PER_BREW_G: f32 = 18.0;

/// How many brews recent entries are averaged over for
/// [`brews_remaining_estimate`].
pub const BREWS_REMAINING_WINDOW: usize = 10;

/// The "≈N brews left" estimate for a bag: `remaining_g` divided by the
/// bag's own recent mean dose, floored. `recent_doses` is the bag's brews'
/// doses **newest first** (one entry per brew; a non-positive / non-finite
/// entry = dose not recorded). Only the newest
/// [`BREWS_REMAINING_WINDOW`] entries count, and the mean covers the
/// recorded doses among them — so a 30 g French-press habit stops reading as
/// phantom 18 g shots. With no recorded dose, [`DEFAULT_DOSE_PER_BREW_G`].
///
/// A non-positive / non-finite `remaining_g` → 0. Whether the bag is tracked
/// at all (a declared bag size) stays the shell's display gate.
#[must_use]
// The floored quotient of a finite positive remaining by a positive mean is a
// small non-negative count.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub fn brews_remaining_estimate(remaining_g: f32, recent_doses: &[f32]) -> u32 {
    if !remaining_g.is_finite() || remaining_g <= 0.0 {
        return 0;
    }
    (remaining_g / dose_per_brew(recent_doses)).floor() as u32
}

/// The bag's mean recorded dose over its newest [`BREWS_REMAINING_WINDOW`]
/// brews, else [`DEFAULT_DOSE_PER_BREW_G`].
// ≤10 doses: f32 precision is plenty.
#[allow(clippy::cast_precision_loss)]
fn dose_per_brew(recent_doses: &[f32]) -> f32 {
    let doses: Vec<f32> = recent_doses
        .iter()
        .take(BREWS_REMAINING_WINDOW)
        .copied()
        .filter(|d| d.is_finite() && *d > 0.0)
        .collect();
    if doses.is_empty() {
        DEFAULT_DOSE_PER_BREW_G
    } else {
        doses.iter().sum::<f32>() / doses.len() as f32
    }
}

/// A bag reads [`BagStock::Low`] at or under this many of its own brews.
pub const LOW_STOCK_BREWS: f32 = 2.0;

/// How much is left in a bag, for the shells to warn on.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "content")]
pub enum BagStock {
    /// No weight to track: no declared size and nothing remaining.
    Untracked,
    /// Plenty left.
    Ok,
    /// At or under [`LOW_STOCK_BREWS`] brews left.
    Low {
        /// Whole brews left ([`brews_remaining_estimate`]); 0 when less than
        /// one dose remains.
        brews: u32,
    },
    /// A sized bag with nothing left.
    Empty,
}

/// The stock rule both apps warn from. `recent_doses` is the bag's brews' doses
/// newest first, as for [`brews_remaining_estimate`].
///
/// `remaining == 0` means "unknown" as well as "empty" ([`Bean::remaining`]), so
/// a bag only reads [`BagStock::Empty`] when it declares a size; with no size
/// and nothing remaining it is [`BagStock::Untracked`]. A bag with grams but no
/// size (an import) is tracked. Frozen bags count like any other: freezing
/// doesn't change what is in the bag.
#[must_use]
pub fn bag_stock(remaining_g: f32, bag_size_g: f32, recent_doses: &[f32]) -> BagStock {
    let has_grams = remaining_g.is_finite() && remaining_g > 0.0;
    let sized = bag_size_g.is_finite() && bag_size_g > 0.0;
    match (has_grams, sized) {
        (false, false) => BagStock::Untracked,
        (false, true) => BagStock::Empty,
        (true, _) if remaining_g / dose_per_brew(recent_doses) <= LOW_STOCK_BREWS => {
            BagStock::Low {
                brews: brews_remaining_estimate(remaining_g, recent_doses),
            }
        }
        (true, _) => BagStock::Ok,
    }
}

/// [`bag_stock`] as JSON, for the wasm and FFI bridges.
#[must_use]
pub fn bag_stock_json(remaining_g: f32, bag_size_g: f32, recent_doses: &[f32]) -> String {
    serde_json::to_string(&bag_stock(remaining_g, bag_size_g, recent_doses))
        .unwrap_or_else(|_| r#"{"type":"Untracked"}"#.to_owned())
}

/// A new bag copied from `source` — the bean library's "Duplicate" action.
/// The copy gets `new_id`, the name "`<name>` (copy)" ("Untitled bag (copy)"
/// for a blank name) and `now_ms` timestamps, and keeps the bag's details
/// (roaster, roast date, origin, size, notes, grinder, saved grinds, tags,
/// linked profile, metadata).
///
/// It is a fresh bag of the same coffee (FINAL N4): it starts **full**
/// (`remaining` = `bag_size`) and unopened and not frozen (`opened_on`,
/// `frozen_on`, `defrosted_on` cleared). A copy of a nearly empty bag would
/// otherwise prompt "bag empty" after one shot.
///
/// It is a new bag in every outside system, so it drops the links that tie a
/// row to the original's records:
///
/// - `visualizer_id`: if kept, the next push would PATCH the original's
///   Visualizer bag and an "also on Visualizer" delete would remove it;
/// - `beanconqueror_id`: if kept, a Beanconqueror re-import would treat the copy
///   as the original;
/// - `image_ref`: the photo is stored per bean id, so a carried ref points at
///   the original's photo (removing the copy's photo would delete it);
/// - `deleted_at` / `archived_at` / `favourite`: a copy starts live, active
///   and unpinned.
///
/// The Visualizer catalogue links (`canonical_coffee_bag_id`,
/// `canonical_roaster_id`) stay: they name the coffee in the shared
/// catalogue, not the user's bag record, any number of bags may carry them,
/// and sync never matches a bag by them.
///
/// The field list is exhaustive on purpose: a new `Bean` field does not
/// compile here until someone decides whether a copy keeps it.
#[must_use]
pub fn duplicate_bean(source: &Bean, new_id: &str, now_ms: i64) -> Bean {
    let Bean {
        id: _,
        name,
        roaster_id,
        roasted_on,
        opened_on: _,
        frozen_on: _,
        defrosted_on: _,
        roast_level,
        mix,
        roast_type,
        decaf,
        origin,
        bag_size,
        remaining: _,
        quality_score,
        tasting_notes,
        rating,
        place_of_purchase,
        cost,
        url,
        notes,
        favourite: _,
        archived_at: _,
        grinder,
        grinder_setting,
        grinds,
        legacy_grind_pending,
        tags,
        linked_profile_id,
        visualizer_id: _,
        canonical_coffee_bag_id,
        canonical_roaster_id,
        deleted_at: _,
        beanconqueror_id: _,
        image_ref: _,
        metadata,
        created_at: _,
        updated_at: _,
    } = source.clone();
    let name = name.trim();
    let name = if name.is_empty() {
        "Untitled bag"
    } else {
        name
    };
    Bean {
        id: new_id.to_owned(),
        name: format!("{name} (copy)"),
        roaster_id,
        roasted_on,
        opened_on: None,
        frozen_on: None,
        defrosted_on: None,
        roast_level,
        mix,
        roast_type,
        decaf,
        origin,
        bag_size,
        remaining: bag_size,
        quality_score,
        tasting_notes,
        rating,
        place_of_purchase,
        cost,
        url,
        notes,
        favourite: false,
        archived_at: None,
        grinder,
        grinder_setting,
        grinds,
        legacy_grind_pending,
        tags,
        linked_profile_id,
        visualizer_id: None,
        canonical_coffee_bag_id,
        canonical_roaster_id,
        deleted_at: None,
        beanconqueror_id: None,
        image_ref: None,
        metadata,
        created_at: now_ms,
        updated_at: now_ms,
    }
}

/// JSON-bridged [`duplicate_bean`]. Input: a [`Bean`] JSON; output: the
/// copy's [`Bean`] JSON.
///
/// # Errors
/// The JSON parse error string on a malformed `bean_json`.
pub fn duplicate_bean_json(bean_json: &str, new_id: &str, now_ms: i64) -> Result<String, String> {
    let bean: Bean = serde_json::from_str(bean_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&duplicate_bean(&bean, new_id, now_ms)).map_err(|e| e.to_string())
}

/// A copy of `source` for "Duplicate roaster" (#635), on both shells:
///
/// - **name:** "X (copy)", then "X (copy 2)", "X (copy 3)"… the first one no
///   name in `existing_names` matches (trimmed, case aside), so the
///   directory never shows two rows with one name;
/// - **new:** `id`, `created_at` / `updated_at` = `now_ms`;
/// - **cleared:** `canonical_roaster_id` (a copy is itself canonical, never a
///   merged duplicate), `visualizer_id` (it is not the pushed row) and
///   `deleted_at` (it starts live);
/// - **kept:** website, image, city, country, notes, the Visualizer catalogue
///   link (`catalogue_roaster_id` names the shop in the shared catalogue, as a
///   bag's catalogue links do in [`duplicate_bean`]) and the metadata.
///
/// Bags stay on the original. The field list is exhaustive on purpose: a new
/// `Roaster` field does not compile here until someone decides.
#[must_use]
pub fn duplicate_roaster(
    source: &Roaster,
    existing_names: &[String],
    new_id: &str,
    now_ms: i64,
) -> Roaster {
    let Roaster {
        id: _,
        name,
        website,
        image_url,
        city,
        country,
        notes,
        canonical_roaster_id: _,
        catalogue_roaster_id,
        visualizer_id: _,
        deleted_at: _,
        metadata,
        created_at: _,
        updated_at: _,
    } = source.clone();
    let taken: std::collections::HashSet<String> = existing_names
        .iter()
        .map(|n| n.trim().to_lowercase())
        .collect();
    let base = name.trim();
    let mut copy = format!("{base} (copy)");
    let mut n = 2u32;
    while taken.contains(&copy.to_lowercase()) {
        copy = format!("{base} (copy {n})");
        n += 1;
    }
    Roaster {
        id: new_id.to_owned(),
        name: copy,
        website,
        image_url,
        city,
        country,
        notes,
        canonical_roaster_id: None,
        catalogue_roaster_id,
        visualizer_id: None,
        deleted_at: None,
        metadata,
        created_at: now_ms,
        updated_at: now_ms,
    }
}

/// [`duplicate_roaster`]'s input over JSON.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateRoasterInput {
    pub source: Roaster,
    /// The live roasters' names (the original's among them).
    pub existing_names: Vec<String>,
    pub new_id: String,
    #[typeshare(serialized_as = "I64")]
    pub now_ms: i64,
}

/// [`duplicate_roaster`] over JSON: a [`DuplicateRoasterInput`] in, the copy's
/// [`Roaster`] out.
///
/// # Errors
/// The JSON parse error string on a malformed `input_json`.
pub fn duplicate_roaster_json(input_json: &str) -> Result<String, String> {
    let i: DuplicateRoasterInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&duplicate_roaster(
        &i.source,
        &i.existing_names,
        &i.new_id,
        i.now_ms,
    ))
    .map_err(|e| e.to_string())
}

/// The row a bag deleted on this device leaves (#488 review S5): what a
/// Visualizer pull, a restore and an import match it by, and nothing else.
/// Kept: `id` (a pushed bag's `crema_id`), `visualizer_id`, the signature
/// fields (`name`, `roaster_id`, `roasted_on`), `created_at`, `updated_at`,
/// and `deleted_at` (now, or the earlier stamp of a row already deleted).
/// Everything the user wrote (notes, tasting, cost, photo ref, grinds, tags,
/// links, stock, dates) goes, in the shells and in backups alike.
#[must_use]
pub fn bean_tombstone(bean: &Bean, now_ms: i64) -> Bean {
    let mut t = Bean::new(bean.id.clone(), bean.name.clone(), bean.created_at);
    t.roaster_id.clone_from(&bean.roaster_id);
    t.roasted_on.clone_from(&bean.roasted_on);
    t.visualizer_id.clone_from(&bean.visualizer_id);
    // Migrated, with nothing saved: the grinder migration leaves it alone.
    t.grinds = Some(Vec::new());
    t.metadata = serde_json::json!({});
    t.updated_at = bean.updated_at;
    t.deleted_at = Some(bean.deleted_at.unwrap_or(now_ms));
    t
}

/// JSON-bridged [`bean_tombstone`]: a [`Bean`] JSON in, its tombstone out.
///
/// # Errors
/// The JSON parse error string on a malformed `bean_json`.
pub fn bean_tombstone_json(bean_json: &str, now_ms: i64) -> Result<String, String> {
    let bean: Bean = serde_json::from_str(bean_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&bean_tombstone(&bean, now_ms)).map_err(|e| e.to_string())
}

/// The row a roaster deleted on this device leaves when it is on Visualizer
/// (#488 review SF1), as [`bean_tombstone`] for a bag: what a Visualizer pull,
/// a restore and an import match it by, and nothing else. Kept: `id`, `name`
/// (the pull's signature match), `visualizer_id`, `created_at`, `updated_at`
/// and `deleted_at` (now, or the earlier stamp of a row already deleted).
/// The website, image, place, notes, catalogue and duplicate links and the
/// metadata go.
#[must_use]
pub fn roaster_tombstone(roaster: &Roaster, now_ms: i64) -> Roaster {
    let mut t = Roaster::new(roaster.id.clone(), roaster.name.clone(), roaster.created_at);
    t.visualizer_id.clone_from(&roaster.visualizer_id);
    t.metadata = serde_json::json!({});
    t.updated_at = roaster.updated_at;
    t.deleted_at = Some(roaster.deleted_at.unwrap_or(now_ms));
    t
}

/// JSON-bridged [`roaster_tombstone`]: a [`Roaster`] JSON in, its tombstone
/// out.
///
/// # Errors
/// The JSON parse error string on a malformed `roaster_json`.
pub fn roaster_tombstone_json(roaster_json: &str, now_ms: i64) -> Result<String, String> {
    let roaster: Roaster = serde_json::from_str(roaster_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&roaster_tombstone(&roaster, now_ms)).map_err(|e| e.to_string())
}

/// The UTC calendar date of `now_ms` as ISO `yyyy-mm-dd`.
#[allow(clippy::cast_sign_loss)]
fn iso_date_from_ms(now_ms: i64) -> String {
    let days = now_ms.div_euclid(MS_PER_DAY).max(0) as u64;
    let (y, m, d) = crate::history_export::civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}")
}

/// `bean` with its Frozen switch set to `frozen` — the freeze / defrost /
/// refreeze rule every shell's switch and Freeze / Defrost action uses. Only
/// `frozen_on` and `defrosted_on` change (the shell stamps `updated_at`), and
/// the switch never moves [`days_off_roast`] on the day it is flipped:
///
/// - **Freeze** a bag that was never frozen: `frozen_on` = today.
/// - **Defrost** (switch off): `defrosted_on` = today and `frozen_on` is
///   kept, so the frozen span stays subtracted. A freeze date after today is
///   pulled back to today (the count already treated it as today).
/// - **Refreeze** a defrosted bag: `defrosted_on` is cleared and `frozen_on`
///   moves forward by the days the bag spent thawed, so the earlier frozen
///   span still doesn't count as age. The model holds one freeze window; this
///   keeps the count right at the cost of a `frozen_on` that is no longer the
///   first freeze date. Undoing a same-day defrost restores the original
///   `frozen_on`. A freeze/defrost pair the count ignores (unparseable,
///   before the roast, defrost before freeze) refreezes from today.
///
/// Setting the state the bag is already in (`frozen` = currently frozen)
/// returns it unchanged. "Currently frozen" is `frozen_on` set and no
/// `defrosted_on`, the shells' `isFrozen`.
#[must_use]
pub fn set_bean_frozen(bean: &Bean, frozen: bool, now_ms: i64) -> Bean {
    let is_frozen = bean.frozen_on.is_some() && bean.defrosted_on.is_none();
    let mut out = bean.clone();
    if frozen == is_frozen {
        return out;
    }
    let today_ms = now_ms.div_euclid(MS_PER_DAY) * MS_PER_DAY;
    let today = iso_date_from_ms(now_ms);
    let roast = bean
        .roasted_on
        .as_deref()
        .and_then(parse_iso_date_to_unix_ms);
    // The freeze date as the count sees it: parsed and not before the roast.
    let counted_freeze = bean
        .frozen_on
        .as_deref()
        .and_then(parse_iso_date_to_unix_ms)
        .filter(|f| roast.is_none_or(|r| *f >= r));
    if frozen {
        let thawed_since = bean
            .defrosted_on
            .as_deref()
            .and_then(parse_iso_date_to_unix_ms);
        out.frozen_on = Some(match (counted_freeze, thawed_since) {
            (Some(f), Some(d)) if d >= f => {
                iso_date_from_ms((f + (today_ms - d).max(0)).min(today_ms))
            }
            _ => today,
        });
        out.defrosted_on = None;
    } else {
        if counted_freeze.is_some_and(|f| f > today_ms) {
            out.frozen_on = Some(today.clone());
        }
        out.defrosted_on = Some(today);
    }
    out
}

/// JSON-bridged [`set_bean_frozen`]. Input: a [`Bean`] JSON; output: the
/// updated [`Bean`] JSON.
///
/// # Errors
/// The JSON parse error string on a malformed `bean_json`.
pub fn set_bean_frozen_json(bean_json: &str, frozen: bool, now_ms: i64) -> Result<String, String> {
    let bean: Bean = serde_json::from_str(bean_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&set_bean_frozen(&bean, frozen, now_ms)).map_err(|e| e.to_string())
}

impl Bean {
    /// Build a brand-new bag with a freshly minted id and `name`. Every
    /// other field starts at its default (empty / `None` / `false` / `0`).
    /// `created_at` and `updated_at` are stamped to `now_unix_ms`.
    pub fn new(id: String, name: String, now_unix_ms: i64) -> Bean {
        Bean {
            id,
            name,
            roaster_id: None,
            roasted_on: None,
            opened_on: None,
            frozen_on: None,
            defrosted_on: None,
            roast_level: None,
            mix: None,
            roast_type: None,
            decaf: false,
            origin: BeanOrigin::default(),
            bag_size: 0.0,
            remaining: 0.0,
            quality_score: String::new(),
            tasting_notes: String::new(),
            rating: 0,
            place_of_purchase: None,
            cost: None,
            url: None,
            notes: String::new(),
            favourite: false,
            archived_at: None,
            grinder: String::new(),
            grinder_setting: String::new(),
            grinds: None,
            legacy_grind_pending: None,
            tags: Vec::new(),
            linked_profile_id: None,
            visualizer_id: None,
            canonical_coffee_bag_id: None,
            canonical_roaster_id: None,
            deleted_at: None,
            beanconqueror_id: None,
            image_ref: None,
            metadata: serde_json::Value::Null,
            created_at: now_unix_ms,
            updated_at: now_unix_ms,
        }
    }

    /// The bag's [`RoastBand`] if its `roast_level` is set, else `None`.
    /// Bag classification rides on the same `roast_band` helper the
    /// brew-page card uses.
    pub fn freshness_band(&self) -> Option<RoastBand> {
        self.roast_level.map(|n| roast_band(i32::from(n)))
    }

    /// `true` once the bag's rest verdict is [`RoastFreshness::Bad`] —
    /// past its band's stale-out window. `false` while inside the
    /// best / ok window, and `false` (defensively) when the bean has
    /// no `roast_level` or `roasted_on` set so the UI does not flag a
    /// bag the user just hasn't filled in yet.
    pub fn is_off_roast(&self, now_unix_ms: i64) -> bool {
        let Some(band) = self.freshness_band() else {
            return false;
        };
        let Some(roasted_on) = self.roasted_on.as_deref() else {
            return false;
        };
        let Some(days) = days_off_roast(
            roasted_on,
            self.frozen_on.as_deref(),
            self.defrosted_on.as_deref(),
            now_unix_ms,
        ) else {
            return false;
        };
        matches!(roast_freshness(band, days), RoastFreshness::Bad)
    }

    /// One-line label summarising the bag — `"Ethiopia Yirgacheffe ·
    /// Counter Culture · 14d off roast"`. Slots in the bean-chip on
    /// the brew-page picker and the library card subline. Pieces that
    /// are unset are simply omitted; the dot-separator collapses.
    pub fn display_summary(&self, roaster_name: Option<&str>, now_unix_ms: i64) -> String {
        let mut parts: Vec<String> = Vec::with_capacity(3);
        if !self.name.trim().is_empty() {
            parts.push(self.name.trim().to_owned());
        } else if let Some(country) = self.origin.country.as_deref()
            && !country.trim().is_empty()
        {
            parts.push(country.trim().to_owned());
        }
        if let Some(roaster) = roaster_name
            && !roaster.trim().is_empty()
        {
            parts.push(roaster.trim().to_owned());
        }
        if let Some(roasted_on) = self.roasted_on.as_deref()
            && let Some(days) = days_off_roast(
                roasted_on,
                self.frozen_on.as_deref(),
                self.defrosted_on.as_deref(),
                now_unix_ms,
            )
        {
            parts.push(format!("{days}d off roast"));
        }
        parts.join(" · ")
    }
}

/// One roastery — a record in the roaster directory. Sparse on
/// purpose, mirroring Visualizer's `RoasterDetail` (which is itself
/// minimal: id + name + website + image). Beanconqueror has no
/// first-class roaster entity — its `bean.roaster` is free text; the
/// shell promotes unique strings into [`Roaster`] rows on import.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Roaster {
    /// Stable id — `"roaster:<uuid>"`.
    pub id: String,
    /// Roastery name. **Required.**
    pub name: String,
    /// Roastery website / store URL.
    pub website: Option<String>,
    /// Logo / hero image URL. Mirrors Visualizer's `RoasterDetail.image_url`
    /// — round-trips losslessly on sync. Renders as a small thumbnail in
    /// the roaster card and the editor's preview slot.
    #[serde(default)]
    pub image_url: Option<String>,
    /// City — e.g. `"Portland"`. Crema-only; rides in `metadata.crema.city`
    /// on Visualizer round-trip so the wire format stays lossless.
    #[serde(default)]
    pub city: Option<String>,
    /// Country / state / region — free text. Crema-only.
    pub country: Option<String>,
    /// Free-form notes (private to the user — not pushed to Visualizer).
    pub notes: String,
    /// Pointer to the canonical **local** roaster row (`roaster:<uuid>`)
    /// when this row was tagged as a duplicate in the roaster directory.
    /// `None` = this row is itself canonical (or has not been deduped).
    /// Local-only: Visualizer's `canonical_roaster_id` is a link into its
    /// shared roaster catalogue, which lives in
    /// [`Roaster::catalogue_roaster_id`] instead.
    #[serde(default)]
    pub canonical_roaster_id: Option<String>,
    /// Visualizer **catalogue** roaster id — the wire's
    /// `RoasterDetail.canonical_roaster_id`. Set from a catalogue pick in the
    /// bean form (or pulled from Visualizer) and sent on the roaster write.
    /// `None` = not linked. Defaults so older JSON deserialises cleanly.
    #[serde(default)]
    pub catalogue_roaster_id: Option<String>,
    /// Visualizer `roaster.id` once pushed.
    pub visualizer_id: Option<String>,
    /// Unix epoch ms when this roaster was soft-deleted, or `None` when
    /// active. See [`Bean::deleted_at`] for the rationale. Defaults to
    /// `None` so older JSON deserialises cleanly.
    #[serde(default)]
    #[typeshare(serialized_as = "Option<I64>")]
    pub deleted_at: Option<i64>,
    /// Open JSON metadata — escape valve symmetric with [`Bean::metadata`].
    #[typeshare(serialized_as = "Json")]
    pub metadata: serde_json::Value,
    /// Unix epoch ms.
    #[typeshare(serialized_as = "I64")]
    pub created_at: i64,
    /// Unix epoch ms.
    #[typeshare(serialized_as = "I64")]
    pub updated_at: i64,
}

impl Roaster {
    /// Build a brand-new roaster row with name + id stamped to `now_unix_ms`.
    pub fn new(id: String, name: String, now_unix_ms: i64) -> Roaster {
        Roaster {
            id,
            name,
            website: None,
            image_url: None,
            city: None,
            country: None,
            notes: String::new(),
            canonical_roaster_id: None,
            catalogue_roaster_id: None,
            visualizer_id: None,
            deleted_at: None,
            metadata: serde_json::Value::Null,
            created_at: now_unix_ms,
            updated_at: now_unix_ms,
        }
    }
}

/// A snapshot of the active bean at the moment a shot was pulled.
/// Frozen onto each [`crate::history::StoredShot`] (in the shell's
/// extended record) so a later rename / archive / delete of the bag
/// does not retroactively rewrite history.
///
/// Beanconqueror reads the bean *live* off the brew (`Brew.bean: uuid`,
/// see `Beanconqueror/src/classes/brew/brew.ts:60`). Crema takes the
/// other approach: snapshot wins. A shot recorded under "Onyx Geisha"
/// stays "Onyx Geisha" forever, even if the user later renames the bag.
///
/// Holds the strict minimum the History list / detail panel needs to
/// render the shot without re-fetching the bag — the user-facing
/// strings plus the dates that drive the freshness pill.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShotBean {
    /// FK back to the [`Bean`] in the library, if it still exists. The
    /// History row can resolve the link to open the bean detail; an
    /// archived / deleted bean falls back to the snapshot strings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bean_id: Option<String>,
    /// Bag name at the time of the shot — `"Geisha Esmeralda Lot 3"`.
    pub name: String,
    /// Roaster name at the time of the shot. Not the roaster id — the
    /// id might dangle, but a string survives.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roaster_name: Option<String>,
    /// ISO `yyyy-mm-dd` roast date at the time of the shot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roasted_on: Option<String>,
    /// Roast level (1..10) at the time of the shot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roast_level: Option<u8>,
    /// The bean's tags at the time of the shot.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// Per-bean grinder setting at the time of the shot — distinct
    /// from the equipment-level `grinder_model` on [`StoredShot`]
    /// (the *machine* used) and `ShotMetadata::grinder_setting`
    /// (the *dial used for this shot*). This is the bean's own
    /// recommended dial recorded with the bag.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grinder_setting: Option<String>,
    /// The bean's grinder NAME at the time of the shot (e.g. "Niche
    /// Zero") — so history can say which grinder pulled the shot even
    /// after the bag's grinder is edited (issue #16; the snapshot used
    /// to carry only the dial). Additive + optional, so pre-existing
    /// stored shots decode unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grinder: Option<String>,
    /// The bag's free-form notes at the time of the shot — exported as the
    /// v2 `metadata.crema.bean_notes` (the web snapshot always carried them;
    /// the core type didn't, so every backup lost them). Additive + optional.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
}

impl ShotBean {
    /// Snapshot a [`Bean`] for storage on a shot. The shell passes the
    /// resolved roaster name (looked up in the directory) alongside —
    /// the core stays sans-IO and does not own the roaster table.
    ///
    /// The bag's legacy `grinder_setting` / `grinder` are not copied
    /// (REVIEW-FINAL S2): since #488 a shot's grind and grinder are its own
    /// ([`crate::ShotSelections`]), and the old-row fallbacks to the snapshot's
    /// fields read nothing for a new row.
    pub fn snapshot_of(bean: &Bean, roaster_name: Option<&str>) -> ShotBean {
        ShotBean {
            bean_id: Some(bean.id.clone()),
            name: bean.name.clone(),
            roaster_name: roaster_name
                .map(str::trim)
                .filter(|r| !r.is_empty())
                .map(str::to_owned),
            roasted_on: bean.roasted_on.clone(),
            roast_level: bean.roast_level,
            tags: bean.tags.clone(),
            grinder_setting: None,
            grinder: None,
            notes: if bean.notes.is_empty() {
                None
            } else {
                Some(bean.notes.clone())
            },
        }
    }
}

/// JSON-bridged [`ShotBean::snapshot_of`]: a `Bean` JSON and the roaster's
/// name (blank = none) in, a `ShotBean` JSON out — the one snapshot both
/// shells store on a shot, a logged brew and a shot moved to another bag.
///
/// # Errors
/// The JSON parse error string on a malformed bag.
pub fn shot_bean_snapshot_json(bean_json: &str, roaster_name: &str) -> Result<String, String> {
    let bean: Bean = serde_json::from_str(bean_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&ShotBean::snapshot_of(&bean, Some(roaster_name)))
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    // -- roast_band ---------------------------------------------------

    #[test]
    fn roast_band_classifies_named_thresholds() {
        assert_eq!(roast_band(1), RoastBand::Light);
        assert_eq!(roast_band(3), RoastBand::Light);
        assert_eq!(roast_band(4), RoastBand::Medium);
        assert_eq!(roast_band(5), RoastBand::Medium);
        assert_eq!(roast_band(6), RoastBand::Medium);
        assert_eq!(roast_band(7), RoastBand::Dark);
        assert_eq!(roast_band(10), RoastBand::Dark);
    }

    #[test]
    fn roast_band_clamps_out_of_range() {
        assert_eq!(roast_band(0), RoastBand::Light);
        assert_eq!(roast_band(-5), RoastBand::Light);
        assert_eq!(roast_band(11), RoastBand::Dark);
        assert_eq!(roast_band(999), RoastBand::Dark);
    }

    #[test]
    fn roast_band_serializes_lowercase() {
        assert_eq!(
            serde_json::to_string(&RoastBand::Light).unwrap(),
            "\"light\""
        );
        assert_eq!(
            serde_json::to_string(&RoastBand::Medium).unwrap(),
            "\"medium\""
        );
        assert_eq!(serde_json::to_string(&RoastBand::Dark).unwrap(), "\"dark\"");
    }

    #[test]
    fn roast_band_from_wire_str_round_trips_as_str() {
        for band in [RoastBand::Light, RoastBand::Medium, RoastBand::Dark] {
            assert_eq!(RoastBand::from_wire_str(band.as_str()), Some(band));
        }
        // Unknown / wrong-case spellings reject (the wire is lowercase).
        assert_eq!(RoastBand::from_wire_str("Light"), None);
        assert_eq!(RoastBand::from_wire_str("medium-dark"), None);
        assert_eq!(RoastBand::from_wire_str(""), None);
    }

    // -- days_off_roast -----------------------------------------------

    /// `2026-05-22T12:00:00Z` — a stable reference "now" for the tests.
    const NOW: i64 = 1_779_451_200_000;
    /// `2026-05-22T00:00:00Z` — the UTC-midnight of the reference now.
    const TODAY_MIDNIGHT: i64 = 1_779_408_000_000;

    /// Plain calendar diff — no freeze window.
    fn days_plain(roasted_on: &str, now: i64) -> Option<i64> {
        days_off_roast(roasted_on, None, None, now)
    }

    #[test]
    fn days_off_roast_zero_today() {
        assert_eq!(days_plain("2026-05-22", NOW), Some(0));
    }

    #[test]
    fn days_off_roast_handles_time_of_day_consistently() {
        // Same calendar day, any time of day → same answer.
        assert_eq!(days_plain("2026-05-22", TODAY_MIDNIGHT), Some(0));
        // 23:59:59 UTC on the same day still reads 0.
        assert_eq!(
            days_plain("2026-05-22", TODAY_MIDNIGHT + (86_400_000 - 1)),
            Some(0)
        );
    }

    #[test]
    fn days_off_roast_counts_whole_days() {
        // 7 days earlier reads as 7.
        assert_eq!(days_plain("2026-05-15", NOW), Some(7));
        // 1 day earlier reads as 1.
        assert_eq!(days_plain("2026-05-21", NOW), Some(1));
    }

    #[test]
    fn days_off_roast_clamps_future_dates_to_zero() {
        // A future roast date never reads negative.
        assert_eq!(days_plain("2026-06-01", NOW), Some(0));
        assert_eq!(days_plain("2099-01-01", NOW), Some(0));
    }

    #[test]
    fn days_off_roast_crosses_year_boundary() {
        // 2026-05-22 vs 2025-05-22 → 365 days (2025 is not a leap year).
        assert_eq!(days_plain("2025-05-22", NOW), Some(365));
        // Across a leap day: 2024-02-28 → 2024-03-01 is 2 days.
        let mar_1_2024 = days_from_civil(2024, 3, 1).unwrap() * MS_PER_DAY;
        assert_eq!(days_plain("2024-02-28", mar_1_2024), Some(2));
    }

    #[test]
    fn days_off_roast_rejects_malformed_strings() {
        assert_eq!(days_plain("", NOW), None);
        assert_eq!(days_plain("not-a-date", NOW), None);
        assert_eq!(days_plain("2026/05/22", NOW), None);
        assert_eq!(days_plain("2026-5-22", NOW), None); // single-digit month
        assert_eq!(days_plain("2026-13-01", NOW), None); // month out of range
        assert_eq!(days_plain("2026-05-32", NOW), None); // day out of range
        assert_eq!(days_plain("20260522xx", NOW), None); // shape mismatch
    }

    #[test]
    fn days_off_roast_pauses_while_frozen() {
        // Roasted 2026-05-01, frozen 2026-05-08, still frozen "now"
        // (2026-05-22): the counter stopped at 7 days.
        assert_eq!(
            days_off_roast("2026-05-01", Some("2026-05-08"), None, NOW),
            Some(7)
        );
        // Frozen the day it was roasted → 0, forever.
        assert_eq!(
            days_off_roast("2026-05-01", Some("2026-05-01"), None, NOW),
            Some(0)
        );
    }

    #[test]
    fn days_off_roast_subtracts_a_thawed_span() {
        // Roasted 05-01, frozen 05-08..05-18 (10 days), now 05-22:
        // 21 total − 10 frozen = 11.
        assert_eq!(
            days_off_roast("2026-05-01", Some("2026-05-08"), Some("2026-05-18"), NOW),
            Some(11)
        );
        // Defrosted the same day it froze → span 0, plain count.
        assert_eq!(
            days_off_roast("2026-05-01", Some("2026-05-08"), Some("2026-05-08"), NOW),
            Some(21)
        );
    }

    #[test]
    fn days_off_roast_ignores_bad_freeze_windows() {
        // Malformed freeze date → plain count.
        assert_eq!(
            days_off_roast("2026-05-01", Some("not-a-date"), None, NOW),
            Some(21)
        );
        // Freeze before the roast → ignored.
        assert_eq!(
            days_off_roast("2026-05-01", Some("2026-04-01"), None, NOW),
            Some(21)
        );
        // Defrost before the freeze → ignored.
        assert_eq!(
            days_off_roast("2026-05-01", Some("2026-05-10"), Some("2026-05-02"), NOW),
            Some(21)
        );
        // Future-dated freeze cannot inflate the count past today.
        assert_eq!(
            days_off_roast("2026-05-01", Some("2026-06-01"), None, NOW),
            Some(21)
        );
    }

    // -- roast_freshness ----------------------------------------------

    #[test]
    fn roast_freshness_inside_green_window_is_best() {
        // Dark: green = [4, 10].
        assert_eq!(roast_freshness(RoastBand::Dark, 4), RoastFreshness::Best);
        assert_eq!(roast_freshness(RoastBand::Dark, 7), RoastFreshness::Best);
        assert_eq!(roast_freshness(RoastBand::Dark, 10), RoastFreshness::Best);
        // Medium: green = [6, 14].
        assert_eq!(roast_freshness(RoastBand::Medium, 6), RoastFreshness::Best);
        assert_eq!(roast_freshness(RoastBand::Medium, 14), RoastFreshness::Best);
        // Light: green = [10, 24].
        assert_eq!(roast_freshness(RoastBand::Light, 10), RoastFreshness::Best);
        assert_eq!(roast_freshness(RoastBand::Light, 24), RoastFreshness::Best);
    }

    #[test]
    fn roast_freshness_below_green_window_is_ok() {
        assert_eq!(roast_freshness(RoastBand::Dark, 0), RoastFreshness::Ok);
        assert_eq!(roast_freshness(RoastBand::Dark, 3), RoastFreshness::Ok);
        assert_eq!(roast_freshness(RoastBand::Medium, 5), RoastFreshness::Ok);
        assert_eq!(roast_freshness(RoastBand::Light, 9), RoastFreshness::Ok);
    }

    #[test]
    fn roast_freshness_above_green_within_ok_is_ok() {
        // Dark: ok_high = 14.
        assert_eq!(roast_freshness(RoastBand::Dark, 11), RoastFreshness::Ok);
        assert_eq!(roast_freshness(RoastBand::Dark, 14), RoastFreshness::Ok);
        // Medium: ok_high = 21.
        assert_eq!(roast_freshness(RoastBand::Medium, 15), RoastFreshness::Ok);
        assert_eq!(roast_freshness(RoastBand::Medium, 21), RoastFreshness::Ok);
        // Light: ok_high = 35.
        assert_eq!(roast_freshness(RoastBand::Light, 25), RoastFreshness::Ok);
        assert_eq!(roast_freshness(RoastBand::Light, 35), RoastFreshness::Ok);
    }

    #[test]
    fn roast_freshness_past_ok_window_is_bad() {
        assert_eq!(roast_freshness(RoastBand::Dark, 15), RoastFreshness::Bad);
        assert_eq!(roast_freshness(RoastBand::Medium, 22), RoastFreshness::Bad);
        assert_eq!(roast_freshness(RoastBand::Light, 36), RoastFreshness::Bad);
        assert_eq!(roast_freshness(RoastBand::Light, 365), RoastFreshness::Bad);
    }

    #[test]
    fn roast_freshness_serializes_lowercase() {
        assert_eq!(
            serde_json::to_string(&RoastFreshness::Best).unwrap(),
            "\"best\""
        );
        assert_eq!(
            serde_json::to_string(&RoastFreshness::Ok).unwrap(),
            "\"ok\""
        );
        assert_eq!(
            serde_json::to_string(&RoastFreshness::Bad).unwrap(),
            "\"bad\""
        );
    }

    // -- days_from_civil sanity --------------------------------------

    #[test]
    fn days_from_civil_matches_known_unix_epoch_dates() {
        // 1970-01-01 → 0 (the Unix epoch).
        assert_eq!(days_from_civil(1970, 1, 1), Some(0));
        // 1970-01-02 → 1.
        assert_eq!(days_from_civil(1970, 1, 2), Some(1));
        // 2000-01-01 → 10957.
        assert_eq!(days_from_civil(2000, 1, 1), Some(10_957));
        // 2024-02-29 (leap day) is valid.
        assert!(days_from_civil(2024, 2, 29).is_some());
    }

    // -- bean library round-trips + helpers ---------------------------

    fn sample_bean() -> Bean {
        let mut bean = Bean::new("bean:abc".to_owned(), "Yirgacheffe".to_owned(), NOW);
        bean.roaster_id = Some("roaster:xyz".to_owned());
        bean.roasted_on = Some("2026-05-08".to_owned());
        bean.roast_level = Some(3);
        bean.mix = Some(BeanMix::Single);
        bean.decaf = false;
        bean.origin = BeanOrigin {
            country: Some("Ethiopia".to_owned()),
            region: Some("Yirgacheffe".to_owned()),
            processing: Some("Washed".to_owned()),
            ..BeanOrigin::default()
        };
        bean.bag_size = 250.0;
        bean.remaining = 142.0;
        bean.tasting_notes = "stone fruit, jasmine".to_owned();
        bean.rating = 4;
        bean.favourite = true;
        bean.grinder = "Niche Zero".to_owned();
        bean.grinder_setting = "1.2".to_owned();
        bean.metadata = serde_json::json!({"co2eKg": 1.4});
        bean
    }

    // -- set_bean_frozen ------------------------------------------------

    /// `NOW` is 2026-05-22 12:00 UTC; `day(n)` is the ISO date `n` days later.
    fn day(n: i64) -> String {
        iso_date_from_ms(NOW + n * MS_PER_DAY)
    }

    fn frozen_bag(roasted: i64, frozen: Option<i64>, defrosted: Option<i64>) -> Bean {
        let mut bean = Bean::new("bean:f".to_owned(), "Frozen".to_owned(), NOW);
        bean.roasted_on = Some(day(roasted));
        bean.frozen_on = frozen.map(day);
        bean.defrosted_on = defrosted.map(day);
        bean
    }

    fn count(bean: &Bean) -> Option<i64> {
        days_off_roast(
            bean.roasted_on.as_deref()?,
            bean.frozen_on.as_deref(),
            bean.defrosted_on.as_deref(),
            NOW,
        )
    }

    #[test]
    fn days_off_roast_never_adds_days_for_a_freeze_dated_after_today() {
        // Freeze and defrost both typed 3 days ahead: the bag hasn't been
        // frozen yet, so the count is the plain 30, not 33.
        assert_eq!(count(&frozen_bag(-30, Some(3), Some(3))), Some(30));
    }

    #[test]
    fn iso_date_from_ms_formats_the_utc_day() {
        assert_eq!(iso_date_from_ms(NOW), "2026-05-22");
        assert_eq!(iso_date_from_ms(0), "1970-01-01");
        assert_eq!(day(-22), "2026-04-30");
    }

    /// The review's case: roasted 28 days ago, frozen 13 days in. Switching
    /// Frozen off used to erase the dates (13 → 28 days off roast).
    #[test]
    fn toggling_frozen_off_defrosts_today_and_keeps_the_freeze_date() {
        let bag = frozen_bag(-28, Some(-15), None);
        assert_eq!(count(&bag), Some(13));
        let off = set_bean_frozen(&bag, false, NOW);
        assert_eq!(off.frozen_on, bag.frozen_on);
        assert_eq!(off.defrosted_on.as_deref(), Some("2026-05-22"));
        assert_eq!(count(&off), Some(13));
        // Nothing else moves; the shell stamps updated_at.
        assert_eq!(
            Bean {
                defrosted_on: None,
                ..off
            },
            bag
        );
    }

    #[test]
    fn freezing_a_never_frozen_bag_stamps_today() {
        let bag = frozen_bag(-10, None, None);
        let on = set_bean_frozen(&bag, true, NOW);
        assert_eq!(on.frozen_on.as_deref(), Some("2026-05-22"));
        assert_eq!(on.defrosted_on, None);
        assert_eq!(count(&on), Some(10));
    }

    #[test]
    fn refreezing_carries_the_earlier_frozen_span() {
        // Roasted 28 days ago, frozen days -15..-10, thawed since: 23 days.
        let bag = frozen_bag(-28, Some(-15), Some(-10));
        assert_eq!(count(&bag), Some(23));
        let on = set_bean_frozen(&bag, true, NOW);
        assert_eq!(on.frozen_on, Some(day(-5)));
        assert_eq!(on.defrosted_on, None);
        assert_eq!(count(&on), Some(23));
        // Off then on the same day restores the original freeze date.
        let frozen = frozen_bag(-28, Some(-15), None);
        let back = set_bean_frozen(&set_bean_frozen(&frozen, false, NOW), true, NOW);
        assert_eq!(back, frozen);
    }

    #[test]
    fn set_bean_frozen_is_a_no_op_in_the_current_state_and_clamps_a_future_freeze() {
        let frozen = frozen_bag(-20, Some(-5), None);
        assert_eq!(set_bean_frozen(&frozen, true, NOW), frozen);
        let thawed = frozen_bag(-20, Some(-5), Some(-2));
        assert_eq!(set_bean_frozen(&thawed, false, NOW), thawed);
        let plain = frozen_bag(-20, None, None);
        assert_eq!(set_bean_frozen(&plain, false, NOW), plain);
        // A freeze typed in the future is pulled back to today on defrost.
        let future = frozen_bag(-20, Some(3), None);
        let off = set_bean_frozen(&future, false, NOW);
        assert_eq!(off.frozen_on.as_deref(), Some("2026-05-22"));
        assert_eq!(count(&off), count(&future));
    }

    /// AC-F13: no flip of the switch moves the count, over every mix of
    /// roast / freeze / defrost dates, including the pairs the count ignores.
    #[test]
    fn toggling_frozen_never_changes_days_off_roast() {
        let offsets = [
            None,
            Some(-40),
            Some(-28),
            Some(-15),
            Some(-10),
            Some(-1),
            Some(0),
            Some(3),
        ];
        for roasted in [-30, -10, 0, 5] {
            for frozen in offsets {
                for defrosted in offsets {
                    let mut variants = vec![frozen_bag(roasted, frozen, defrosted)];
                    let mut garbled = frozen_bag(roasted, frozen, defrosted);
                    if garbled.frozen_on.is_some() {
                        garbled.frozen_on = Some("not-a-date".to_owned());
                        variants.push(garbled);
                    }
                    for bag in variants {
                        for to in [true, false] {
                            let next = set_bean_frozen(&bag, to, NOW);
                            assert_eq!(count(&next), count(&bag), "{bag:?} -> {to}: {next:?}");
                            assert_eq!(
                                next.frozen_on.is_some() && next.defrosted_on.is_none(),
                                to,
                                "{bag:?} -> {to}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn set_bean_frozen_json_round_trips_and_rejects_garbage() {
        let bag = frozen_bag(-28, Some(-15), None);
        let out = set_bean_frozen_json(&serde_json::to_string(&bag).unwrap(), false, NOW).unwrap();
        let off: Bean = serde_json::from_str(&out).unwrap();
        assert_eq!(off, set_bean_frozen(&bag, false, NOW));
        assert!(set_bean_frozen_json("nope", true, NOW).is_err());
    }

    // -- duplicate_bean -------------------------------------------------

    /// A bag linked everywhere: Visualizer, Beanconqueror, catalogue, a
    /// photo, archived, pinned and tombstoned.
    fn linked_bean() -> Bean {
        let mut bean = sample_bean();
        bean.visualizer_id = Some("vb-orig".to_owned());
        bean.beanconqueror_id = Some("bc-orig".to_owned());
        bean.canonical_coffee_bag_id = Some("cat-bag-1".to_owned());
        bean.canonical_roaster_id = Some("cat-roaster-1".to_owned());
        bean.image_ref = Some("bean-image:bean:abc".to_owned());
        bean.archived_at = Some(NOW - 10);
        bean.deleted_at = Some(NOW - 5);
        bean.tags = vec!["daily".to_owned()];
        bean.linked_profile_id = Some("profile:x".to_owned());
        bean.frozen_on = Some("2026-05-10".to_owned());
        bean.opened_on = Some("2026-05-01".to_owned());
        bean.defrosted_on = Some("2026-05-12".to_owned());
        bean.remaining = 12.0;
        bean.grinds = Some(vec![crate::bag_grind::BagGrind {
            grinder_id: "grinder:nz".to_owned(),
            grinder_name: "Niche Zero".to_owned(),
            grind: "14".to_owned(),
            starred: true,
            family: None,
            settings: None,
        }]);
        bean
    }

    fn linked_roaster() -> Roaster {
        let mut r = Roaster::new("roaster:a".into(), "Sey".into(), NOW);
        r.website = Some("https://sey.coffee".into());
        r.city = Some("Brooklyn".into());
        r.country = Some("USA".into());
        r.notes = "Light roasts".into();
        r.canonical_roaster_id = Some("roaster:merged-into".into());
        r.catalogue_roaster_id = Some("cat-1".into());
        r.visualizer_id = Some("vis-1".into());
        r.metadata = serde_json::json!({"k": 1});
        r
    }

    #[test]
    fn duplicate_roaster_clears_the_links_and_keeps_the_details() {
        let src = linked_roaster();
        let copy = duplicate_roaster(&src, &["Sey".into()], "roaster:copy", NOW + 1);
        assert_eq!(copy.id, "roaster:copy");
        assert_eq!(copy.name, "Sey (copy)");
        assert_eq!((copy.created_at, copy.updated_at), (NOW + 1, NOW + 1));
        assert_eq!(copy.canonical_roaster_id, None);
        assert_eq!(copy.visualizer_id, None);
        assert_eq!(copy.deleted_at, None);
        let expected = Roaster {
            id: copy.id.clone(),
            name: copy.name.clone(),
            canonical_roaster_id: None,
            visualizer_id: None,
            created_at: NOW + 1,
            updated_at: NOW + 1,
            ..src
        };
        assert_eq!(copy, expected);
    }

    #[test]
    fn duplicate_roaster_names_the_first_free_copy() {
        let src = linked_roaster();
        let names = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        let copy = duplicate_roaster(&src, &names(&["Sey", " sey (COPY) "]), "r2", NOW);
        assert_eq!(copy.name, "Sey (copy 2)");
        let copy = duplicate_roaster(
            &src,
            &names(&["Sey", "Sey (copy)", "Sey (copy 2)"]),
            "r3",
            NOW,
        );
        assert_eq!(copy.name, "Sey (copy 3)");
        // A copy of a copy is named from its own name.
        let mut c = src.clone();
        c.name = "  Sey (copy) ".into();
        assert_eq!(
            duplicate_roaster(&c, &[], "r4", NOW).name,
            "Sey (copy) (copy)"
        );
    }

    #[test]
    fn duplicate_bean_drops_every_remote_link_and_keeps_the_details() {
        let src = linked_bean();
        let copy = duplicate_bean(&src, "bean:copy", NOW + 1);
        // New identity and stamps.
        assert_eq!(copy.id, "bean:copy");
        assert_eq!(copy.name, "Yirgacheffe (copy)");
        assert_eq!((copy.created_at, copy.updated_at), (NOW + 1, NOW + 1));
        // No remote record, import provenance, photo, tombstone or archive.
        assert_eq!(copy.visualizer_id, None);
        assert_eq!(copy.beanconqueror_id, None);
        assert_eq!(copy.image_ref, None);
        assert_eq!(copy.deleted_at, None);
        assert_eq!(copy.archived_at, None);
        assert!(!copy.favourite);
        // A fresh bag: full, unopened, not frozen (FINAL N4).
        assert_eq!(copy.remaining, src.bag_size);
        assert_eq!(
            (&copy.opened_on, &copy.frozen_on, &copy.defrosted_on),
            (&None, &None, &None)
        );
        // Everything else is the original's, saved grinds and catalogue
        // links included.
        assert_eq!(copy.grinds, src.grinds);
        assert_eq!(copy.linked_profile_id, src.linked_profile_id);
        let expected = Bean {
            id: copy.id.clone(),
            name: copy.name.clone(),
            created_at: copy.created_at,
            updated_at: copy.updated_at,
            remaining: src.bag_size,
            opened_on: None,
            frozen_on: None,
            defrosted_on: None,
            visualizer_id: None,
            beanconqueror_id: None,
            image_ref: None,
            deleted_at: None,
            archived_at: None,
            favourite: false,
            ..src.clone()
        };
        assert_eq!(copy, expected);
        assert_eq!(copy.canonical_coffee_bag_id.as_deref(), Some("cat-bag-1"));
        assert_eq!(copy.canonical_roaster_id.as_deref(), Some("cat-roaster-1"));
    }

    #[test]
    fn duplicate_bean_names_a_blank_bag_and_trims() {
        let mut src = Bean::new("bean:a".to_owned(), "   ".to_owned(), NOW);
        assert_eq!(
            duplicate_bean(&src, "bean:b", NOW).name,
            "Untitled bag (copy)"
        );
        src.name = "  Gesha ".to_owned();
        assert_eq!(duplicate_bean(&src, "bean:b", NOW).name, "Gesha (copy)");
        // A copy of a copy stacks the suffix, like the recipe copy.
        let again = duplicate_bean(&duplicate_bean(&src, "bean:b", NOW), "bean:c", NOW);
        assert_eq!(again.name, "Gesha (copy) (copy)");
    }

    #[test]
    fn duplicate_bean_json_round_trips_and_rejects_garbage() {
        let src = linked_bean();
        let out =
            duplicate_bean_json(&serde_json::to_string(&src).unwrap(), "bean:j", NOW).unwrap();
        let copy: Bean = serde_json::from_str(&out).unwrap();
        assert_eq!(copy, duplicate_bean(&src, "bean:j", NOW));
        assert!(duplicate_bean_json("nope", "bean:j", NOW).is_err());
    }

    #[test]
    fn bean_round_trips_through_json() {
        let bean = sample_bean();
        let json = serde_json::to_string(&bean).unwrap();
        let parsed: Bean = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, bean);
    }

    #[test]
    fn bean_tags_default_when_missing_from_json() {
        // Older persisted Bean records have no `tags` field; the
        // `#[serde(default)]` annotation must give us an empty Vec rather
        // than failing to deserialise. Round-trip a fresh Bean's JSON
        // with the `tags` field stripped to mimic the legacy wire shape.
        let bean = Bean::new("bean:legacy".to_owned(), "x".to_owned(), 0);
        let mut value = serde_json::to_value(&bean).unwrap();
        value.as_object_mut().unwrap().remove("tags");
        let parsed: Bean = serde_json::from_value(value).unwrap();
        assert!(parsed.tags.is_empty());
    }

    #[test]
    fn bean_legacy_metadata_fields_default_when_missing() {
        // Older persisted Bean records predate several non-Option metadata
        // fields. Each now carries `#[serde(default)]`, so a record that omits
        // them must still deserialise (only id + name stay required) rather than
        // failing the whole bean-library load. Mirrors the real-profile fix.
        let bean = Bean::new("bean:legacy".to_owned(), "x".to_owned(), 0);
        let mut value = serde_json::to_value(&bean).unwrap();
        {
            let obj = value.as_object_mut().unwrap();
            for field in [
                "decaf",
                "origin",
                "bagSize",
                "remaining",
                "qualityScore",
                "tastingNotes",
                "rating",
                "notes",
                "favourite",
                "grinder",
                "grinderSetting",
            ] {
                assert!(
                    obj.remove(field).is_some(),
                    "expected `{field}` in the wire shape"
                );
            }
        }
        let parsed: Bean = serde_json::from_value(value)
            .expect("a Bean missing legacy metadata fields must still deserialise");
        assert_eq!(parsed.grinder, "");
        assert_eq!(parsed.grinder_setting, "");
        assert!(!parsed.favourite);
        assert!(!parsed.decaf);
        assert_eq!(parsed.rating, 0);
    }

    #[test]
    fn bean_catalogue_links_round_trip_and_default_when_absent() {
        let mut bean = sample_bean();
        bean.canonical_coffee_bag_id = Some("cb-1".to_owned());
        bean.canonical_roaster_id = Some("cr-1".to_owned());
        let json = serde_json::to_string(&bean).unwrap();
        assert!(json.contains("\"canonicalCoffeeBagId\":\"cb-1\""));
        assert!(json.contains("\"canonicalRoasterId\":\"cr-1\""));
        assert_eq!(serde_json::from_str::<Bean>(&json).unwrap(), bean);
        // Pre-catalogue records (no keys) still parse, unlinked.
        let mut legacy: serde_json::Value = serde_json::to_value(sample_bean()).unwrap();
        let obj = legacy.as_object_mut().unwrap();
        obj.remove("canonicalCoffeeBagId");
        obj.remove("canonicalRoasterId");
        let parsed: Bean = serde_json::from_value(legacy).unwrap();
        assert_eq!(parsed.canonical_coffee_bag_id, None);
        assert_eq!(parsed.canonical_roaster_id, None);
    }

    #[test]
    fn bean_tags_round_trip() {
        let mut bean = sample_bean();
        bean.tags = vec!["daily-driver".to_owned(), "comp".to_owned()];
        let json = serde_json::to_string(&bean).unwrap();
        let parsed: Bean = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed.tags, bean.tags);
    }

    #[test]
    fn roaster_round_trips_through_json() {
        let mut roaster = Roaster::new("roaster:xyz".to_owned(), "Counter Culture".to_owned(), NOW);
        roaster.website = Some("https://counterculturecoffee.com".to_owned());
        roaster.country = Some("USA".to_owned());
        roaster.notes = "Durham NC roastery".to_owned();
        roaster.metadata = serde_json::json!({"founded": 1995});
        let json = serde_json::to_string(&roaster).unwrap();
        let parsed: Roaster = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, roaster);
    }

    #[test]
    fn roaster_round_trips_new_fields_through_json() {
        // The three roaster-CRUD extension fields (`image_url`, `city`,
        // `canonical_roaster_id`) must survive a serde round-trip with
        // their exact wire spelling so Visualizer-side fields land on the
        // right keys.
        let mut roaster = Roaster::new("roaster:xyz".to_owned(), "Onyx".to_owned(), NOW);
        roaster.image_url = Some("https://onyxcoffeelab.com/logo.png".to_owned());
        roaster.city = Some("Rogers".to_owned());
        roaster.country = Some("Arkansas, USA".to_owned());
        roaster.canonical_roaster_id = Some("roaster:canonical".to_owned());
        let json = serde_json::to_string(&roaster).unwrap();
        // Wire keys are camelCase — matches the TS shell's hand-written
        // Roaster shape in `web/src/lib/bean/model.ts`. The
        // Visualizer-side mapping (`visualizer-sync.ts`) reads
        // `bean.imageUrl` (camelCase) and writes its own snake_case
        // keys to Visualizer's API; this struct's serde shape never
        // reaches Visualizer directly.
        assert!(json.contains("\"imageUrl\":\"https://onyxcoffeelab.com/logo.png\""));
        assert!(json.contains("\"city\":\"Rogers\""));
        assert!(json.contains("\"canonicalRoasterId\":\"roaster:canonical\""));
        let parsed: Roaster = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, roaster);
    }

    #[test]
    fn roaster_deserialises_legacy_record_without_new_fields() {
        // Pre-extension Roaster records that ride through the JSONL
        // round-trip use the same camelCase shape as the TS shell.
        // The three new optional fields (image_url / canonical_roaster_id /
        // deleted_at) carry `#[serde(default)]` so legacy records
        // without them still parse.
        let legacy = serde_json::json!({
            "id": "roaster:legacy",
            "name": "Counter Culture",
            "website": "https://counterculturecoffee.com",
            "country": "USA",
            "notes": "Durham NC",
            "visualizerId": null,
            "metadata": null,
            "createdAt": 1700000000_i64,
            "updatedAt": 1700000000_i64
        });
        let parsed: Roaster = serde_json::from_value(legacy).unwrap();
        assert_eq!(parsed.id, "roaster:legacy");
        assert_eq!(parsed.name, "Counter Culture");
        assert_eq!(parsed.image_url, None);
        assert_eq!(parsed.city, None);
        assert_eq!(parsed.canonical_roaster_id, None);
    }

    #[test]
    fn shot_bean_round_trips_through_json() {
        let bean = sample_bean();
        let snap = ShotBean::snapshot_of(&bean, Some("Counter Culture"));
        let json = serde_json::to_string(&snap).unwrap();
        let parsed: ShotBean = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, snap);
        assert_eq!(parsed.bean_id.as_deref(), Some("bean:abc"));
        assert_eq!(parsed.name, "Yirgacheffe");
        assert_eq!(parsed.roaster_name.as_deref(), Some("Counter Culture"));
        assert_eq!(parsed.roasted_on.as_deref(), Some("2026-05-08"));
        assert_eq!(parsed.roast_level, Some(3));
    }

    #[test]
    fn a_shot_snapshot_drops_the_bags_legacy_grind_and_grinder() {
        // REVIEW-FINAL S2.
        let mut bean = sample_bean();
        bean.grinder_setting = "14".into();
        bean.grinder = "Niche Zero".into();
        bean.notes = "floral".into();
        let snap = ShotBean::snapshot_of(&bean, Some(" "));
        assert_eq!(snap.grinder_setting, None);
        assert_eq!(snap.grinder, None);
        assert_eq!(snap.roaster_name, None, "a blank roaster is none");
        assert_eq!(snap.notes.as_deref(), Some("floral"), "notes kept (N6)");
        let json = serde_json::to_string(&bean).unwrap();
        let out: ShotBean =
            serde_json::from_str(&shot_bean_snapshot_json(&json, "Counter Culture").unwrap())
                .unwrap();
        assert_eq!(out, ShotBean::snapshot_of(&bean, Some("Counter Culture")));
    }

    #[test]
    fn bean_freshness_band_buckets_via_roast_level() {
        let mut bean = Bean::new("bean:1".to_owned(), "x".to_owned(), 0);
        assert_eq!(bean.freshness_band(), None);
        bean.roast_level = Some(1);
        assert_eq!(bean.freshness_band(), Some(RoastBand::Light));
        bean.roast_level = Some(5);
        assert_eq!(bean.freshness_band(), Some(RoastBand::Medium));
        bean.roast_level = Some(9);
        assert_eq!(bean.freshness_band(), Some(RoastBand::Dark));
    }

    #[test]
    fn bean_is_off_roast_only_true_past_ok_window() {
        // A light roast goes Bad at day 36 (LIGHT_WINDOW.ok_high = 35).
        let mut bean = Bean::new("bean:1".to_owned(), "x".to_owned(), 0);
        bean.roast_level = Some(1);
        // 7 days ago — inside the green window.
        bean.roasted_on = Some("2026-05-15".to_owned());
        assert!(!bean.is_off_roast(NOW));
        // 40 days ago — past Light's ok_high (35).
        bean.roasted_on = Some("2026-04-12".to_owned());
        assert!(bean.is_off_roast(NOW));
        // No date → false (defensively).
        bean.roasted_on = None;
        assert!(!bean.is_off_roast(NOW));
        // No level → false.
        bean.roasted_on = Some("2026-04-12".to_owned());
        bean.roast_level = None;
        assert!(!bean.is_off_roast(NOW));
    }

    #[test]
    fn bean_display_summary_joins_name_roaster_days() {
        let bean = sample_bean();
        // Reference NOW is 2026-05-22; roasted_on is 2026-05-08 → 14 days.
        let summary = bean.display_summary(Some("Counter Culture"), NOW);
        assert_eq!(summary, "Yirgacheffe · Counter Culture · 14d off roast");
    }

    #[test]
    fn bean_display_summary_falls_back_to_country_when_name_empty() {
        let mut bean = Bean::new("bean:1".to_owned(), String::new(), NOW);
        bean.origin = BeanOrigin {
            country: Some("Ethiopia".to_owned()),
            ..BeanOrigin::default()
        };
        let summary = bean.display_summary(None, NOW);
        assert_eq!(summary, "Ethiopia");
    }

    #[test]
    fn bean_display_summary_skips_missing_pieces() {
        // No name, no roaster, no date → empty string.
        let bean = Bean::new("bean:1".to_owned(), String::new(), NOW);
        assert_eq!(bean.display_summary(None, NOW), "");
        // Just a name.
        let bean = Bean::new("bean:1".to_owned(), "Geisha".to_owned(), NOW);
        assert_eq!(bean.display_summary(None, NOW), "Geisha");
    }

    #[test]
    fn bean_mix_serialises_lowercase() {
        assert_eq!(
            serde_json::to_string(&BeanMix::Single).unwrap(),
            "\"single\""
        );
        assert_eq!(serde_json::to_string(&BeanMix::Blend).unwrap(), "\"blend\"");
    }

    #[test]
    fn debit_remaining_burns_down_and_floors_at_zero() {
        // Normal debit.
        assert_eq!(debit_remaining(200.0, 18.0), Some(182.0));
        // Exact empty → Some(0) (the run-out case).
        assert_eq!(debit_remaining(18.0, 18.0), Some(0.0));
        // Overshoot floors at 0, never negative.
        assert_eq!(debit_remaining(10.0, 18.0), Some(0.0));
    }

    #[test]
    fn debit_remaining_is_none_when_nothing_to_debit() {
        // Already empty → None: the caller must not re-persist / touch updated_at.
        assert_eq!(debit_remaining(0.0, 18.0), None);
        // Non-positive / non-finite dose → None.
        assert_eq!(debit_remaining(200.0, 0.0), None);
        assert_eq!(debit_remaining(200.0, f32::NAN), None);
        // Non-finite remaining → None.
        assert_eq!(debit_remaining(f32::NAN, 18.0), None);
    }

    #[test]
    fn credit_remaining_inverse_rules() {
        // Plain credit.
        assert_eq!(credit_remaining(182.0, 18.0, 250.0), Some(200.0));
        // Capped at the bag size (refilled/edited since the pull).
        assert_eq!(credit_remaining(245.0, 18.0, 250.0), Some(250.0));
        // Already at the cap — nothing to persist.
        assert_eq!(credit_remaining(250.0, 18.0, 250.0), None);
        // No declared bag size → uncapped.
        assert_eq!(credit_remaining(182.0, 18.0, 0.0), Some(200.0));
        // Empty-but-tracked bag credits back up (the debit floored at 0).
        assert_eq!(credit_remaining(0.0, 18.0, 250.0), Some(18.0));
        // Bad dose → no-op.
        assert_eq!(credit_remaining(182.0, 0.0, 250.0), None);
        assert_eq!(credit_remaining(182.0, f32::NAN, 250.0), None);
        assert_eq!(credit_remaining(f32::NAN, 18.0, 250.0), None);
    }

    #[test]
    fn a_sizeless_bag_takes_back_a_recorded_debit() {
        assert_eq!(credit_shot_debit(0.0, 0.0, Some(18.0), 18.0), Some(18.0));
    }

    #[test]
    fn a_sizeless_bag_takes_a_recorded_debit_back_on_a_dose_edit() {
        assert_eq!(
            resettle_remaining(0.0, 0.0, Some(18.0), 18.0, 10.0),
            Some(8.0)
        );
    }

    // ── bag_debit: what a row took, what a move gives back ────────────

    #[test]
    fn debit_taken_is_the_dose_while_the_bag_covers_it() {
        assert_eq!(debit_taken(200.0, 18.0), 18.0);
        assert_eq!(debit_taken(18.0, 18.0), 18.0);
    }

    #[test]
    fn debit_taken_clamps_a_partial_debit_to_what_was_left() {
        assert_eq!(debit_taken(10.0, 18.0), 10.0);
    }

    #[test]
    fn debit_taken_is_zero_when_nothing_was_debited() {
        assert_eq!(debit_taken(0.0, 18.0), 0.0);
        assert_eq!(debit_taken(200.0, 0.0), 0.0);
        assert_eq!(debit_taken(f32::NAN, 18.0), 0.0);
    }

    #[test]
    fn a_move_credits_only_what_the_row_took() {
        // A partial debit: 10 of an 18 g dose.
        assert_eq!(credit_shot_debit(0.0, 250.0, Some(10.0), 18.0), Some(10.0));
        // Took nothing: nothing to put back, full dose or not.
        assert_eq!(credit_shot_debit(100.0, 250.0, Some(0.0), 18.0), None);
        // Capped at the bag size.
        assert_eq!(
            credit_shot_debit(245.0, 250.0, Some(18.0), 18.0),
            Some(250.0)
        );
    }

    #[test]
    fn a_recorded_debit_refills_an_emptied_bag() {
        assert_eq!(credit_shot_debit(0.0, 250.0, Some(18.0), 18.0), Some(18.0));
    }

    #[test]
    fn a_move_never_credits_an_untracked_bag() {
        assert_eq!(credit_shot_debit(0.0, 0.0, None, 18.0), None);
        assert_eq!(credit_shot_debit(0.0, 0.0, Some(0.0), 18.0), None);
    }

    #[test]
    fn moving_five_old_shots_off_an_empty_bag_adds_nothing() {
        let mut remaining = 0.0;
        for _ in 0..5 {
            if let Some(next) = credit_shot_debit(remaining, 250.0, None, 18.0) {
                remaining = next;
            }
        }
        assert_eq!(remaining, 0.0);
    }

    #[test]
    fn an_old_row_credits_its_dose_while_the_bag_holds_grams() {
        assert_eq!(credit_shot_debit(100.0, 250.0, None, 18.0), Some(118.0));
    }

    #[test]
    fn an_old_row_is_capped_at_the_bag_size() {
        assert_eq!(credit_shot_debit(245.0, 250.0, None, 18.0), Some(250.0));
    }

    #[test]
    fn an_old_row_with_no_dose_credits_nothing() {
        assert_eq!(credit_shot_debit(100.0, 250.0, None, 0.0), None);
    }

    // ── resettle_remaining (dose edit, drift bug 7) ───────────────────

    #[test]
    fn resettle_is_a_no_op_when_the_dose_is_unchanged() {
        // The drift case: a full bag used to credit (capped → no change)
        // then debit, losing the dose.
        assert_eq!(resettle_remaining(250.0, 250.0, None, 18.0, 18.0), None);
        assert_eq!(resettle_remaining(182.0, 250.0, None, 18.0, 18.0), None);
        // "No dose" on both sides is also unchanged.
        assert_eq!(resettle_remaining(182.0, 250.0, None, 0.0, f32::NAN), None);
    }

    #[test]
    fn resettle_credits_the_old_dose_then_debits_the_new() {
        assert_eq!(
            resettle_remaining(182.0, 250.0, None, 18.0, 20.0),
            Some(180.0)
        );
        assert_eq!(
            resettle_remaining(182.0, 250.0, None, 18.0, 15.0),
            Some(185.0)
        );
        // Dose added to a row that had none: a plain debit.
        assert_eq!(
            resettle_remaining(182.0, 250.0, None, 0.0, 18.0),
            Some(164.0)
        );
        // Dose cleared: a plain credit.
        assert_eq!(
            resettle_remaining(182.0, 250.0, None, 18.0, 0.0),
            Some(200.0)
        );
    }

    #[test]
    fn resettle_keeps_the_floor_and_the_bag_size_cap() {
        // Only the net change moves: +2 g off a near-full bag.
        assert_eq!(
            resettle_remaining(245.0, 250.0, None, 18.0, 20.0),
            Some(243.0)
        );
        // A smaller dose credits the difference, capped at the bag size.
        assert_eq!(
            resettle_remaining(245.0, 250.0, None, 20.0, 10.0),
            Some(250.0)
        );
        // Debit floors at 0.
        assert_eq!(resettle_remaining(5.0, 250.0, None, 10.0, 40.0), Some(0.0));
        // Untracked size: no cap.
        assert_eq!(
            resettle_remaining(245.0, 0.0, None, 18.0, 10.0),
            Some(253.0)
        );
        // A full bag whose dose drops: the capped credit changes nothing,
        // so the edit nets out — nothing to persist.
        assert_eq!(resettle_remaining(250.0, 250.0, None, 20.0, 0.0), None);
        // Bad remaining.
        assert_eq!(resettle_remaining(f32::NAN, 250.0, None, 18.0, 20.0), None);
        assert_eq!(resettle_remaining(-1.0, 250.0, None, 18.0, 20.0), None);
    }

    #[test]
    fn resettle_round_trip_on_a_full_bag_loses_nothing() {
        // +0.5 g then back: the bag ends where it started, not 15 g lighter.
        let up = resettle_remaining(250.0, 250.0, None, 15.0, 15.5).unwrap();
        assert!((up - 249.5).abs() < 1e-4);
        assert_eq!(resettle_remaining(up, 250.0, None, 15.5, 15.0), Some(250.0));
    }

    #[test]
    fn resettle_gives_an_empty_bag_nothing_for_an_old_row() {
        assert_eq!(resettle_remaining(0.0, 250.0, None, 18.0, 10.0), None);
    }

    #[test]
    fn resettle_credits_only_below_what_the_row_took() {
        // Took 10 of 18 g: dropping the dose to 14 g still used all 10.
        assert_eq!(resettle_remaining(0.0, 250.0, Some(10.0), 18.0, 14.0), None);
        assert_eq!(
            resettled_bag_debit(0.0, 250.0, Some(10.0), 18.0, 14.0),
            10.0
        );
        // Dropping it to 5 g puts 5 back.
        assert_eq!(
            resettle_remaining(0.0, 250.0, Some(10.0), 18.0, 5.0),
            Some(5.0)
        );
        assert_eq!(resettled_bag_debit(0.0, 250.0, Some(10.0), 18.0, 5.0), 5.0);
    }

    #[test]
    fn resettle_records_only_the_grams_a_raised_dose_found() {
        // +10 g with 4 g left: the bag empties, the row gains 4.
        assert_eq!(
            resettle_remaining(4.0, 250.0, Some(18.0), 18.0, 28.0),
            Some(0.0)
        );
        assert_eq!(
            resettled_bag_debit(4.0, 250.0, Some(18.0), 18.0, 28.0),
            22.0
        );
    }

    #[test]
    fn resettle_leaves_an_unchanged_row_alone() {
        assert_eq!(
            resettled_bag_debit(100.0, 250.0, Some(10.0), 18.0, 18.0),
            10.0
        );
        // An old row settles on the assumed debit.
        assert_eq!(resettled_bag_debit(100.0, 250.0, None, 18.0, 18.0), 18.0);
    }

    // ── bag_stock (#302) ──────────────────────────────────────────────

    #[test]
    fn bag_stock_is_untracked_with_no_size_and_no_grams() {
        assert_eq!(bag_stock(0.0, 0.0, &[]), BagStock::Untracked);
        assert_eq!(bag_stock(f32::NAN, f32::NAN, &[]), BagStock::Untracked);
    }

    #[test]
    fn bag_stock_is_empty_for_a_sized_bag_at_zero() {
        assert_eq!(bag_stock(0.0, 250.0, &[18.0]), BagStock::Empty);
    }

    #[test]
    fn bag_stock_is_ok_above_two_brews() {
        assert_eq!(bag_stock(100.0, 250.0, &[18.0]), BagStock::Ok);
    }

    #[test]
    fn bag_stock_is_low_at_two_brews_or_fewer() {
        assert_eq!(bag_stock(36.0, 250.0, &[18.0]), BagStock::Low { brews: 2 });
        assert_eq!(bag_stock(20.0, 250.0, &[]), BagStock::Low { brews: 1 });
    }

    #[test]
    fn bag_stock_reports_zero_brews_under_one_dose() {
        assert_eq!(bag_stock(5.0, 250.0, &[18.0]), BagStock::Low { brews: 0 });
    }

    #[test]
    fn bag_stock_uses_the_bags_own_dose() {
        // 45 g is plenty of 18 g shots, and only 1 French press.
        assert_eq!(bag_stock(45.0, 250.0, &[18.0]), BagStock::Ok);
        assert_eq!(bag_stock(45.0, 250.0, &[30.0]), BagStock::Low { brews: 1 });
    }

    #[test]
    fn bag_stock_tracks_a_sizeless_bag_with_grams() {
        assert_eq!(bag_stock(100.0, 0.0, &[]), BagStock::Ok);
        assert_eq!(bag_stock(10.0, 0.0, &[]), BagStock::Low { brews: 0 });
    }

    #[test]
    fn bag_stock_json_uses_the_tagged_wire_shape() {
        assert_eq!(bag_stock_json(0.0, 0.0, &[]), r#"{"type":"Untracked"}"#);
        assert_eq!(
            bag_stock_json(36.0, 250.0, &[18.0]),
            r#"{"type":"Low","content":{"brews":2}}"#
        );
    }

    // ── brews_remaining_estimate ("≈N brews left") ────────────────────

    #[test]
    fn brews_left_uses_the_bags_own_recent_mean_dose() {
        // A French-press habit: 30 g brews.
        assert_eq!(brews_remaining_estimate(200.0, &[30.0, 30.0, 30.0]), 6);
        // Mixed doses: mean 20 g.
        assert_eq!(brews_remaining_estimate(100.0, &[18.0, 22.0]), 5);
    }

    #[test]
    fn brews_left_falls_back_to_18g_and_skips_unrecorded_doses() {
        assert_eq!(brews_remaining_estimate(180.0, &[]), 10);
        assert_eq!(brews_remaining_estimate(180.0, &[0.0, f32::NAN, -3.0]), 10);
        // Unrecorded entries don't drag the mean.
        assert_eq!(brews_remaining_estimate(150.0, &[0.0, 15.0, 15.0]), 10);
    }

    #[test]
    fn brews_left_only_counts_the_newest_ten_entries() {
        let mut doses = vec![20.0; 10];
        doses.extend([60.0; 5]); // older, ignored
        assert_eq!(brews_remaining_estimate(200.0, &doses), 10);
        // An unrecorded entry inside the window still uses up a slot.
        let mut doses = vec![0.0; 10];
        doses.push(50.0);
        assert_eq!(brews_remaining_estimate(180.0, &doses), 10);
    }

    #[test]
    fn brews_left_is_zero_for_an_empty_or_bad_bag() {
        assert_eq!(brews_remaining_estimate(0.0, &[18.0]), 0);
        assert_eq!(brews_remaining_estimate(-5.0, &[18.0]), 0);
        assert_eq!(brews_remaining_estimate(f32::NAN, &[18.0]), 0);
        assert_eq!(brews_remaining_estimate(17.9, &[18.0]), 0);
    }

    /// #488 review S5: a tombstone keeps what matching needs, nothing more.
    #[test]
    fn a_tombstone_keeps_only_what_matching_needs() {
        let mut b = Bean::new("bean:a".into(), "Yirg".into(), 10);
        b.roaster_id = Some("roaster:x".into());
        b.roasted_on = Some("2026-11-01".into());
        b.visualizer_id = Some("vz-a".into());
        b.notes = "lovely".into();
        b.tasting_notes = "jasmine".into();
        b.cost = Some(18.0);
        b.image_ref = Some("bean:a".into());
        b.tags = vec!["washed".into()];
        b.linked_profile_id = Some("custom-a".into());
        b.favourite = true;
        b.remaining = 120.0;
        b.metadata = serde_json::json!({ "note": "mine" });
        b.updated_at = 20;
        let t = bean_tombstone(&b, 99);
        let mut want = Bean::new("bean:a".into(), "Yirg".into(), 10);
        want.roaster_id = b.roaster_id.clone();
        want.roasted_on = b.roasted_on.clone();
        want.visualizer_id = b.visualizer_id.clone();
        want.grinds = Some(Vec::new());
        want.metadata = serde_json::json!({});
        want.updated_at = 20;
        want.deleted_at = Some(99);
        assert_eq!(t, want);
        // An older tombstone keeps its stamp.
        assert_eq!(bean_tombstone(&t, 500).deleted_at, Some(99));
        assert!(bean_tombstone_json("nope", 1).is_err());
    }

    #[test]
    fn a_roaster_tombstone_keeps_only_what_matching_needs() {
        let mut r = Roaster::new("roaster:1".into(), "Onyx".into(), 10);
        r.website = Some("https://onyx".into());
        r.image_url = Some("https://onyx/logo".into());
        r.city = Some("Rogers".into());
        r.country = Some("US".into());
        r.notes = "private".into();
        r.canonical_roaster_id = Some("roaster:0".into());
        r.catalogue_roaster_id = Some("cat:1".into());
        r.visualizer_id = Some("v1".into());
        r.metadata = serde_json::json!({ "crema": { "city": "Rogers" } });
        r.updated_at = 50;
        let t = roaster_tombstone(&r, 99);
        let mut want = Roaster::new("roaster:1".into(), "Onyx".into(), 10);
        want.visualizer_id = Some("v1".into());
        want.metadata = serde_json::json!({});
        want.updated_at = 50;
        want.deleted_at = Some(99);
        assert_eq!(t, want);
        assert_eq!(
            roaster_tombstone(&t, 500).deleted_at,
            Some(99),
            "the first stamp stays"
        );
        let json = roaster_tombstone_json(&serde_json::to_string(&r).unwrap(), 99).unwrap();
        assert_eq!(serde_json::from_str::<Roaster>(&json).unwrap(), want);
        assert!(roaster_tombstone_json("{", 1).is_err());
    }
}
