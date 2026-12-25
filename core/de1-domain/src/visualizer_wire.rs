//! # visualizer-wire
//!
//! Bidirectional converters between Crema's [`Bean`] / [`Roaster`] domain
//! types and Visualizer's `/coffee_bags` + `/roasters` REST **wire**
//! shapes, plus the `ShotDetail` → [`WireShot`] / telemetry parsers.
//!
//! Ported from the web shell's `bean/visualizer-sync.ts`
//! (`beanToWire` / `beanFromWire` / `roasterToWire` / `roasterFromWire` /
//! `roastLevelToWire` / `roastLevelFromWire` / `mixFromMetadata`) and
//! `services/shot-sync.ts` (`wireShotFromDetail` /
//! `samplesFromVisualizerDetail`) so every shell shares one byte-identical
//! mapping instead of each re-deriving the gnarly Visualizer wire contract.
//!
//! Sans-IO and deterministic: the shell hands timestamps (`now_ms`) and the
//! already-resolved local roaster id in, and gets plain data out. The
//! wasm / FFI bridges marshal the payload as JSON at the boundary (matching
//! the rest of the `*_json` facade family), so the TS / Kotlin caller can
//! pass its own snake_case Visualizer shapes without type-coupling to the
//! core.
//!
//! **Round-trip discipline.** Crema tucks every Crema-only field into the
//! wire body's `metadata.crema` sub-block (Visualizer round-trips `metadata`
//! losslessly via `additionalProperties: true`), so a push→pull is lossless
//! for the fields Visualizer doesn't model. The roast-level mapping is the
//! one *lossy-by-design* exception (10 Crema levels → 5 Visualizer bands);
//! it is idempotent after the first hop (see [`roast_level_from_wire`]).
//!
//! The `ShotDetail` parsers navigate a loose [`serde_json::Value`] rather
//! than a rigid struct: Visualizer's detail is a two-variant union (its
//! native serializer + the Beanconqueror serializer) read defensively in the
//! TS, and a `Value` walk mirrors the TS's optional-chaining access exactly
//! while never failing to parse.

use crate::bean::{Bean, BeanMix, BeanOrigin, Roaster};
use crate::shot::TimedSample;
use crate::visualizer_sync::{WireShot, WireShotBean};
use de1_protocol::ShotSample;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::time::Duration;
use typeshare::typeshare;

// ── Visualizer wire shapes ───────────────────────────────────────────────
//
// The Crema-side merged shapes the converters produce / consume. Mirror the
// TS `BagWire` / `RoasterWire` in `bean/visualizer-sync.ts` (themselves
// `CoffeeBagDetail` / `RoasterDetail` from the vendored OpenAPI spec, with
// `id` / `name` loosened so the encode side can build a body for a `POST`
// that has no id yet). Snake_case wire keys — this IS the Visualizer JSON.
//
// Optional fields carry `#[serde(default)]` so a server response that omits
// them deserialises cleanly; they serialise as `null` (not omitted) to match
// the TS encode side, which writes an explicit `null` for an unset field.
// `id` is the lone exception — the TS writes `bean.visualizerId ?? undefined`
// (key omitted), so it skips serialising when `None`.

/// Crema-side merged shape for a Visualizer coffee bag — the body
/// [`bean_to_wire`] produces and [`bean_from_wire`] consumes.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct BagWire {
    /// Visualizer bag id — omitted (not `null`) when absent, matching the
    /// TS `bean.visualizerId ?? undefined`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Bag name. Required on the wire; the encode side falls back to
    /// `"Untitled bag"`.
    #[serde(default)]
    pub name: String,
    /// The bag's roaster's Visualizer id.
    #[serde(default)]
    pub roaster_id: Option<String>,
    /// Visualizer catalogue coffee-bag link (`canonical_coffee_bag_id`) —
    /// present on the bag list summaries and the write request.
    #[serde(default)]
    pub canonical_coffee_bag_id: Option<String>,
    /// ISO `yyyy-mm-dd` roast date.
    #[serde(default)]
    pub roast_date: Option<String>,
    /// ISO `yyyy-mm-dd` frozen date.
    #[serde(default)]
    pub frozen_date: Option<String>,
    /// ISO `yyyy-mm-dd` defrosted date.
    #[serde(default)]
    pub defrosted_date: Option<String>,
    /// Free-text roast band (`"Light"` … `"Dark"`).
    #[serde(default)]
    pub roast_level: Option<String>,
    /// Country of origin.
    #[serde(default)]
    pub country: Option<String>,
    /// Region within the country.
    #[serde(default)]
    pub region: Option<String>,
    /// Farm name.
    #[serde(default)]
    pub farm: Option<String>,
    /// Farmer / producer.
    #[serde(default)]
    pub farmer: Option<String>,
    /// Cultivar / variety.
    #[serde(default)]
    pub variety: Option<String>,
    /// Elevation, free text.
    #[serde(default)]
    pub elevation: Option<String>,
    /// Process, free text.
    #[serde(default)]
    pub processing: Option<String>,
    /// Harvest time, free text.
    #[serde(default)]
    pub harvest_time: Option<String>,
    /// Quality score, free text.
    #[serde(default)]
    pub quality_score: Option<String>,
    /// Tasting notes, free text.
    #[serde(default)]
    pub tasting_notes: Option<String>,
    /// Where the bag was bought.
    #[serde(default)]
    pub place_of_purchase: Option<String>,
    /// Buy-again URL.
    #[serde(default)]
    pub url: Option<String>,
    /// Free-form notes.
    #[serde(default)]
    pub notes: Option<String>,
    /// ISO 8601 archived-at timestamp (Crema concept; round-trips through
    /// the wire as a full datetime string).
    #[serde(default)]
    pub archived_at: Option<String>,
    /// Server-side last-update ISO 8601 timestamp. Read-only on the pull
    /// (the encode side never writes it); a fallback for `bean.updatedAt`.
    #[serde(default)]
    pub updated_at: Option<String>,
    /// Open `metadata` object — the lossless escape valve carrying the
    /// `crema` sub-block. Always an object on the encode side.
    #[serde(default)]
    pub metadata: Option<Value>,
}

/// Crema-side merged shape for a Visualizer roaster — the body
/// [`roaster_to_wire`] produces and [`roaster_from_wire`] consumes.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RoasterWire {
    /// Visualizer roaster id — omitted when absent (TS `?? undefined`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Roaster name.
    #[serde(default)]
    pub name: String,
    /// Website / store URL.
    #[serde(default)]
    pub website: Option<String>,
    /// Logo / hero image URL.
    #[serde(default)]
    pub image_url: Option<String>,
    /// Visualizer catalogue roaster link (`canonical_roaster_id`).
    #[serde(default)]
    pub canonical_roaster_id: Option<String>,
}

// ── Roast-level banding ──────────────────────────────────────────────────

/// Crema's 1..10 roast scale → Visualizer's free-text `roast_level`.
///
/// **Lossy by design**: 10 Crema levels collapse to 5 Visualizer bands.
/// Mirrors the TS `roastLevelToWire`. A `None` level (or non-finite) is
/// `None` out.
#[must_use]
pub fn roast_level_to_wire(level: Option<f64>) -> Option<String> {
    let level = level?;
    if !level.is_finite() {
        return None;
    }
    let band = if level <= 2.0 {
        "Light"
    } else if level <= 4.0 {
        "Medium-Light"
    } else if level <= 6.0 {
        "Medium"
    } else if level <= 8.0 {
        "Medium-Dark"
    } else {
        "Dark"
    };
    Some(band.to_owned())
}

/// Visualizer's free-text `roast_level` → Crema's 1..10 scale.
///
/// Decodes to the in-band representative that keeps the round-trip
/// idempotent after the first hop (GEN1): Light→2, Medium-Light→3,
/// Medium→5, Medium-Dark→7, Dark→9. Unrecognised / empty → `None`.
///
/// The clause order is load-bearing and ported verbatim from the TS — e.g.
/// `"full city"` is caught by the `contains("city")` test (→ 3) before the
/// later `"full city"` clause, so that clause is dead, exactly as in the TS.
#[must_use]
pub fn roast_level_from_wire(label: Option<&str>) -> Option<u8> {
    let label = label?;
    if label.is_empty() {
        return None;
    }
    let norm = label.trim().to_lowercase();
    if norm.contains("cinnamon") || norm == "light" {
        Some(2)
    } else if norm.contains("medium-light") || norm.contains("city") {
        Some(3)
    } else if norm.contains("medium-dark") || norm.contains("full city") {
        Some(7)
    } else if norm.contains("dark") || norm.contains("french") || norm.contains("italian") {
        Some(9)
    } else if norm.contains("medium") {
        Some(5)
    } else {
        None
    }
}

// ── Bean ⇄ wire ──────────────────────────────────────────────────────────

/// Encode a Crema [`Bean`] → Visualizer's POST/PATCH wire body, tucking the
/// Crema-only fields into `metadata.crema`. `roaster_remote_id` is the bag's
/// roaster's Visualizer id (the shell resolves it). Mirrors `beanToWire`.
#[must_use]
pub fn bean_to_wire(bean: &Bean, roaster_remote_id: Option<&str>) -> BagWire {
    let crema = serde_json::json!({
        "crema_id": bean.id,
        "crema_mix": bean.mix,
        "crema_decaf": bean.decaf,
        "crema_favourite": bean.favourite,
        "crema_bag_size_g": bean.bag_size,
        "crema_remaining_g": bean.remaining,
        "crema_rating": bean.rating,
        "crema_grinder": bean.grinder,
        "crema_grinder_setting": bean.grinder_setting,
        "crema_beanconqueror_id": bean.beanconqueror_id,
        "crema_opened_on": bean.opened_on,
        "crema_canonical_roaster_id": bean.canonical_roaster_id,
        "crema_updated_at": bean.updated_at,
    });
    // Round-trip the user's metadata blob too (lossless escape valve): spread
    // its keys, then add the `crema` block.
    let mut meta = match &bean.metadata {
        Value::Object(map) => map.clone(),
        _ => Map::new(),
    };
    meta.insert("crema".to_owned(), crema);

    BagWire {
        id: bean.visualizer_id.clone(),
        name: if bean.name.is_empty() {
            "Untitled bag".to_owned()
        } else {
            bean.name.clone()
        },
        roaster_id: roaster_remote_id.map(str::to_owned),
        canonical_coffee_bag_id: bean.canonical_coffee_bag_id.clone(),
        roast_date: bean.roasted_on.clone(),
        frozen_date: bean.frozen_on.clone(),
        defrosted_date: bean.defrosted_on.clone(),
        roast_level: roast_level_to_wire(bean.roast_level.map(f64::from)),
        country: bean.origin.country.clone(),
        region: bean.origin.region.clone(),
        farm: bean.origin.farm.clone(),
        farmer: bean.origin.farmer.clone(),
        variety: bean.origin.variety.clone(),
        elevation: bean.origin.elevation.clone(),
        processing: bean.origin.processing.clone(),
        harvest_time: bean.origin.harvest_time.clone(),
        quality_score: non_empty(&bean.quality_score),
        tasting_notes: non_empty(&bean.tasting_notes),
        place_of_purchase: bean.place_of_purchase.clone(),
        url: bean.url.clone(),
        // Coffee-bag notes are rich text (HTML) since visualizer d4ba57d3.
        notes: non_empty(&bean.notes).map(|n| plain_to_html(&n)),
        archived_at: bean.archived_at.map(format_iso_datetime_ms),
        updated_at: None,
        metadata: Some(Value::Object(meta)),
    }
}

/// Decode a Visualizer bag → Crema [`Bean`]. `local_roaster_id` is the
/// shell-resolved local roaster id (the TS applies its `roasterIdLookup`
/// closure to `wire.roaster_id` before calling). `fallback_id` is a
/// shell-minted `bean:<uuid>` used only when no `crema_id` rides in the
/// metadata; `now_ms` seeds `created_at` and the `updated_at` fallback.
/// Mirrors `beanFromWire` — including the GEN-class fix that reads
/// `crema_mix` from the `metadata.crema` sub-block (not top-level metadata).
// Sound casts: `crema_bag_size_g` / `crema_remaining_g` are grams (well
// within f32 range — `Bean` itself stores them as f32) and `crema_rating`
// is a 0..5 star count → u8.
#[allow(clippy::cast_possible_truncation)]
#[must_use]
pub fn bean_from_wire(
    wire: &BagWire,
    local_roaster_id: Option<&str>,
    fallback_id: &str,
    now_ms: i64,
) -> Bean {
    // The full user metadata object and its `crema` sub-block.
    let meta = match &wire.metadata {
        Some(Value::Object(map)) => map.clone(),
        _ => Map::new(),
    };
    let crema = match meta.get("crema") {
        Some(Value::Object(map)) => map.clone(),
        _ => Map::new(),
    };

    let id = crema
        .get("crema_id")
        .and_then(Value::as_str)
        .unwrap_or(fallback_id)
        .to_owned();

    let mut bean = Bean::new(id, wire.name.clone(), now_ms);
    bean.visualizer_id = wire.id.clone();
    bean.canonical_coffee_bag_id = wire.canonical_coffee_bag_id.clone();
    bean.canonical_roaster_id = crema
        .get("crema_canonical_roaster_id")
        .and_then(Value::as_str)
        .map(str::to_owned);
    bean.roaster_id = local_roaster_id.map(str::to_owned);
    bean.roasted_on = wire.roast_date.clone();
    bean.frozen_on = wire.frozen_date.clone();
    bean.defrosted_on = wire.defrosted_date.clone();
    bean.opened_on = crema
        .get("crema_opened_on")
        .and_then(Value::as_str)
        .map(str::to_owned);
    bean.roast_level = roast_level_from_wire(wire.roast_level.as_deref());
    // GEN fix: read `crema_mix` from the `crema` sub-block where
    // `bean_to_wire` writes it (the old TS read top-level metadata, so `mix`
    // silently never round-tripped).
    bean.mix = crema.get("crema_mix").and_then(mix_from_value);
    bean.decaf = crema.get("crema_decaf") == Some(&Value::Bool(true));
    bean.origin = BeanOrigin {
        country: wire.country.clone(),
        region: wire.region.clone(),
        farm: wire.farm.clone(),
        farmer: wire.farmer.clone(),
        variety: wire.variety.clone(),
        elevation: wire.elevation.clone(),
        processing: wire.processing.clone(),
        harvest_time: wire.harvest_time.clone(),
    };
    bean.bag_size = crema
        .get("crema_bag_size_g")
        .and_then(Value::as_f64)
        .map_or(0.0, |n| n as f32);
    bean.remaining = crema
        .get("crema_remaining_g")
        .and_then(Value::as_f64)
        .map_or(0.0, |n| n as f32);
    bean.quality_score = wire.quality_score.clone().unwrap_or_default();
    bean.tasting_notes = wire.tasting_notes.clone().unwrap_or_default();
    bean.rating = crema
        .get("crema_rating")
        .and_then(Value::as_f64)
        .filter(|n| n.is_finite())
        .map_or(0, |n| n as u8);
    bean.place_of_purchase = wire.place_of_purchase.clone();
    bean.url = wire.url.clone();
    bean.notes = wire.notes.as_deref().map(html_to_plain).unwrap_or_default();
    bean.favourite = crema.get("crema_favourite") == Some(&Value::Bool(true));
    bean.archived_at = wire.archived_at.as_deref().and_then(parse_iso_datetime_ms);
    bean.grinder = crema
        .get("crema_grinder")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    bean.grinder_setting = crema
        .get("crema_grinder_setting")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    bean.beanconqueror_id = crema
        .get("crema_beanconqueror_id")
        .and_then(Value::as_str)
        .map(str::to_owned);
    bean.updated_at = crema
        .get("crema_updated_at")
        .and_then(Value::as_i64)
        .or_else(|| wire.updated_at.as_deref().and_then(parse_iso_datetime_ms))
        .unwrap_or(now_ms);
    // Keep the Crema-only block out of the visible blob.
    let mut visible = meta;
    visible.remove("crema");
    bean.metadata = Value::Object(visible);
    bean
}

/// `crema_mix` value (`"single"` / `"blend"`) → [`BeanMix`], else `None`.
/// Mirrors the TS `mixFromMetadata`.
fn mix_from_value(v: &Value) -> Option<BeanMix> {
    match v.as_str() {
        Some("single") => Some(BeanMix::Single),
        Some("blend") => Some(BeanMix::Blend),
        _ => None,
    }
}

// ── Roaster ⇄ wire ───────────────────────────────────────────────────────

/// Encode a Crema [`Roaster`] → Visualizer's wire body. The Crema-only
/// `city` field stays local (Visualizer doesn't model it), and so does the
/// local dedup pointer ([`Roaster::canonical_roaster_id`], a `roaster:<uuid>`
/// row id): the wire's `canonical_roaster_id` is the Visualizer catalogue
/// link, [`Roaster::catalogue_roaster_id`]. Mirrors `roasterToWire`.
#[must_use]
pub fn roaster_to_wire(roaster: &Roaster) -> RoasterWire {
    RoasterWire {
        id: roaster.visualizer_id.clone(),
        name: roaster.name.clone(),
        website: roaster.website.clone(),
        image_url: roaster.image_url.clone(),
        canonical_roaster_id: roaster.catalogue_roaster_id.clone(),
    }
}

/// Decode a Visualizer roaster → Crema [`Roaster`]. `fallback_id` is a
/// shell-minted `roaster:<uuid>`; `now_ms` seeds the timestamps. Mirrors
/// `roasterFromWire` (which builds a `blankRoaster` then overlays the wire
/// fields — so unset Crema-only fields keep their blank defaults).
#[must_use]
pub fn roaster_from_wire(wire: &RoasterWire, fallback_id: &str, now_ms: i64) -> Roaster {
    let mut roaster = Roaster::new(fallback_id.to_owned(), wire.name.clone(), now_ms);
    roaster.visualizer_id = wire.id.clone();
    roaster.website = wire.website.clone();
    roaster.image_url = wire.image_url.clone();
    roaster.catalogue_roaster_id = wire.canonical_roaster_id.clone();
    roaster
}

// ── ShotDetail → WireShot / telemetry ────────────────────────────────────
//
// These read Visualizer's two-variant `ShotDetail` (its native serializer
// flattens scoring + journal fields onto the row; the Beanconqueror variant
// nests them under `meta.visualizer`) defensively from a loose `Value`.

/// Convert a Visualizer `ShotSummary` (`id` + unix-**sec** `clock` /
/// `updated_at`) plus the full `ShotDetail` body into Crema's [`WireShot`]
/// (unix **ms**, normalised field names). Mirrors `wireShotFromDetail`.
// Sound casts: `duration` (sec) × 1000 → ms `i64`; `drink_weight` is grams
// → f32; `flavor`/3 is clamped to 0..5 → i32. Out-of-range floats saturate
// (Rust `as`), which the subsequent clamp / use tolerates.
#[allow(clippy::cast_possible_truncation)]
#[must_use]
pub fn wire_shot_from_detail(
    summary_id: &str,
    summary_clock_sec: i64,
    summary_updated_at_sec: i64,
    detail: &Value,
) -> WireShot {
    let bc = detail.pointer("/meta/visualizer");
    let bc_get = |key: &str| bc.and_then(|m| m.get(key));

    let profile_title = detail.get("profile_title").and_then(value_as_string);

    // `duration` is seconds on both variants; → ms.
    let duration_sec = detail
        .get("duration")
        .and_then(Value::as_f64)
        .or_else(|| bc_get("duration").and_then(Value::as_f64));
    let duration_ms = duration_sec.map_or(0, |s| (s * 1000.0).round() as i64);

    // `drink_weight` is a stringified gram value in the default response.
    let final_weight_g = detail
        .get("drink_weight")
        .and_then(js_number_finite)
        .map(|n| n as f32);

    // Notes are sanitized HTML since visualizer d4ba57d3 (the Beanconqueror
    // variant serialises plain text); `html_to_plain` handles both.
    let espresso_notes = detail
        .get("private_notes")
        .and_then(value_as_string)
        .or_else(|| bc_get("private_notes").and_then(value_as_string))
        .or_else(|| detail.get("espresso_notes").and_then(value_as_string))
        .map(|n| html_to_plain(&n));

    // Crema rating is 0..5; the wire's cupping slots are 0..15. The PATCH
    // writes `flavor = rating * 3`, so the pull does the inverse: prefer
    // `flavor`, fall back to the legacy `espresso_enjoyment`, then map back.
    let flavor_raw = detail
        .get("flavor")
        .and_then(Value::as_f64)
        .or_else(|| bc_get("flavor").and_then(Value::as_f64))
        .or_else(|| detail.get("espresso_enjoyment").and_then(Value::as_f64))
        .or_else(|| bc_get("espresso_enjoyment").and_then(Value::as_f64));
    let rating = flavor_raw.map(|f| ((f / 3.0).round() as i32).clamp(0, 5));

    // Read-side detail field is `tags`; the BC variant carries none.
    // Absent is `None`; `[]` is `Some([])`, which says nothing either: a free
    // account always answers `[]`.
    let tag_list: Option<Vec<String>> = match detail.get("tags") {
        Some(Value::Array(arr)) => Some(
            arr.iter()
                .filter_map(|t| t.as_str().map(str::to_owned))
                .collect(),
        ),
        _ => None,
    };

    // Bean / grinder journal fields — Visualizer's native serializer
    // flattens them onto the detail row. Blank strings collapse to `None`
    // (the remote emits "" for unset fields); a numeric `roast_level`
    // stringifies. Issue #44: these were dropped on pull, so a shot
    // synced down from Visualizer lost its bean info.
    let bean_field = |key: &str| -> Option<String> {
        let v = detail.get(key).or_else(|| bc_get(key))?;
        match v {
            Value::String(s) => {
                let t = s.trim();
                (!t.is_empty()).then(|| t.to_owned())
            }
            Value::Number(n) => Some(n.to_string()),
            _ => None,
        }
    };
    // "480 700rpm" is a grind and a speed (owner decision 6).
    let grinder_setting = bean_field("grinder_setting");
    let bean = WireShotBean {
        bean_brand: bean_field("bean_brand"),
        bean_type: bean_field("bean_type"),
        roast_date: bean_field("roast_date"),
        roast_level: bean_field("roast_level"),
        bean_notes: bean_field("bean_notes")
            .map(|n| html_to_plain(&n))
            .filter(|n| !n.is_empty()),
        grinder_model: bean_field("grinder_model"),
        // Whole, as the remote has it; the speed is read off it too.
        grind_rpm: grinder_setting
            .as_deref()
            .and_then(|g| crate::shot_grinder::split_visualizer_grind(g).1),
        grinder_setting,
    };
    let bean = (bean != WireShotBean::default()).then_some(bean);

    // Who made the shot — a free-account field on both variants. Blank
    // collapses to `None` like the journal fields (final review 06 #1).
    let barista = bean_field("barista");

    WireShot {
        id: summary_id.to_owned(),
        clock: summary_clock_sec * 1000,
        duration_ms,
        profile_title,
        final_weight_g,
        notes: espresso_notes,
        rating,
        updated_at_ms: Some(summary_updated_at_sec * 1000),
        tag_list,
        bean,
        barista,
    }
}

/// Reconstruct Crema's per-sample telemetry from a Visualizer shot detail.
///
/// Visualizer stores the curve as parallel columns — a `timeframe` axis
/// (seconds) plus one array per channel — zipped by index into the
/// row-shaped [`TimedSample`] the history chart consumes. The only
/// conversion is the time axis (seconds → ms). A detail with no time axis (a
/// Beanconqueror row, or a curveless shot) yields `[]`. Mirrors
/// `samplesFromVisualizerDetail`.
// Sound casts: telemetry channel values → f32 (the chart's native
// precision); `timeframe` (sec) × 1000 → ms `u64` for `Duration` (a
// negative time saturates to 0, which the chart tolerates).
#[allow(clippy::cast_possible_truncation)]
#[must_use]
pub fn samples_from_visualizer_detail(detail: &Value) -> Vec<TimedSample> {
    let time = match detail.get("timeframe") {
        Some(Value::Array(arr)) if !arr.is_empty() => arr,
        _ => return Vec::new(),
    };
    let data = detail.get("data");
    let channel = |name: &str| -> Option<&Vec<Value>> {
        data.and_then(|d| d.get(name)).and_then(Value::as_array)
    };

    // `num`: index a channel, coerce JS-`Number`-style, non-finite → 0.
    let num = |arr: Option<&Vec<Value>>, i: usize| -> f32 {
        arr.and_then(|a| a.get(i))
            .and_then(js_number_finite)
            .unwrap_or(0.0) as f32
    };
    // `opt`: like `num`, but a non-positive reading means "no signal" → None.
    let opt = |arr: Option<&Vec<Value>>, i: usize| -> Option<f32> {
        let n = num(arr, i);
        if n > 0.0 { Some(n) } else { None }
    };

    let pressure = channel("espresso_pressure");
    let flow = channel("espresso_flow");
    let weight = channel("espresso_weight");
    let flow_weight = channel("espresso_flow_weight");
    let pressure_goal = channel("espresso_pressure_goal");
    let flow_goal = channel("espresso_flow_goal");
    let temp_goal = channel("espresso_temperature_goal");
    let temp_mix = channel("espresso_temperature_mix");
    let temp_basket = channel("espresso_temperature_basket");
    let water = channel("espresso_water_dispensed");

    let mut out = Vec::with_capacity(time.len());
    for i in 0..time.len() {
        let t_sec = num(Some(time), i);
        out.push(TimedSample {
            elapsed: Duration::from_millis((f64::from(t_sec) * 1000.0).round() as u64),
            sample: ShotSample {
                sample_time: 0,
                group_pressure: num(pressure, i),
                group_flow: num(flow, i),
                head_temp: num(temp_basket, i),
                mix_temp: num(temp_mix, i),
                set_head_temp: num(temp_goal, i),
                set_mix_temp: 0.0,
                set_group_pressure: num(pressure_goal, i),
                set_group_flow: num(flow_goal, i),
                frame_number: 0,
                steam_temp: 0.0,
            },
            scale_weight: opt(weight, i),
            scale_flow_weight: opt(flow_weight, i),
            // 0.1x on the wire — a de1app shot pulled raw would read at a
            // tenth of its real volume (geota/crema#48).
            dispensed_volume: opt(water, i).map(crate::shot::water_dispensed_from_wire),
            resistance: None,
            resistance_weight: None,
        });
    }
    out
}

// ── JS-number coercion ───────────────────────────────────────────────────

/// JS `Number(v)` with a finiteness gate: returns `Some(n)` when `v` coerces
/// to a finite number, else `None`. Matches the TS boundary's
/// `typeof v === 'number' ? v : Number(v)` followed by `Number.isFinite`.
///
/// - number → itself · bool → 1/0 · null → 0
/// - string → trimmed; `""` → 0, else parse (non-numeric → `None`)
/// - array / object → `None`
fn js_number_finite(v: &Value) -> Option<f64> {
    let n = match v {
        Value::Number(n) => n.as_f64()?,
        Value::Bool(b) => {
            if *b {
                1.0
            } else {
                0.0
            }
        }
        Value::Null => 0.0,
        Value::String(s) => {
            let t = s.trim();
            if t.is_empty() {
                0.0
            } else {
                t.parse::<f64>().ok()?
            }
        }
        _ => return None,
    };
    n.is_finite().then_some(n)
}

/// `Value::as_str` → owned `String`, mirroring the TS `?? null` access that
/// only accepts a real string (a non-string field reads as absent).
fn value_as_string(v: &Value) -> Option<String> {
    v.as_str().map(str::to_owned)
}

/// `bean.qualityScore || null` — an empty string is falsy → `None`.
fn non_empty(s: &str) -> Option<String> {
    if s.is_empty() {
        None
    } else {
        Some(s.to_owned())
    }
}

// ── ISO 8601 datetime ⇄ unix ms ──────────────────────────────────────────
//
// `bean.archivedAt` round-trips as the JS `new Date(ms).toISOString()` form
// (`YYYY-MM-DDTHH:MM:SS.sssZ`, always UTC). The decode side mirrors
// `Date.parse` for that canonical shape (plus a couple of lenient variants
// the server might emit).

const MS_PER_DAY: i64 = 86_400_000;

/// Days since the Unix epoch for a UTC civil date (Howard Hinnant's
/// `days_from_civil`). Returns `None` only on `i64` overflow.
pub(crate) fn days_from_civil(y: i64, m: i64, d: i64) -> Option<i64> {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 }.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era.checked_mul(146_097)?
        .checked_add(doe)?
        .checked_sub(719_468)
}

/// Inverse of [`days_from_civil`] — a day count since the epoch back to a
/// `(year, month, day)` UTC civil date.
fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 }.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Unix epoch ms → `YYYY-MM-DDTHH:MM:SS.sssZ` (UTC), matching JS
/// `new Date(ms).toISOString()`.
#[must_use]
pub fn format_iso_datetime_ms(ms: i64) -> String {
    let day = ms.div_euclid(MS_PER_DAY);
    let mut rem = ms.rem_euclid(MS_PER_DAY); // [0, 86_400_000)
    let (y, mo, d) = civil_from_days(day);
    let millis = rem % 1000;
    rem /= 1000;
    let secs = rem % 60;
    rem /= 60;
    let mins = rem % 60;
    let hours = rem / 60;
    format!("{y:04}-{mo:02}-{d:02}T{hours:02}:{mins:02}:{secs:02}.{millis:03}Z")
}

/// `YYYY-MM-DDTHH:MM:SS(.sss)?(Z|±HH:MM)?` → unix epoch ms. Mirrors
/// `Date.parse` for the canonical `toISOString` output plus the common
/// no-millis / offset variants. Returns `None` on anything it can't parse
/// (→ a `null` `archivedAt`, matching the TS `wire.archived_at ? … : null`).
#[must_use]
pub fn parse_iso_datetime_ms(s: &str) -> Option<i64> {
    let s = s.trim();
    let bytes = s.as_bytes();
    // Date part: `YYYY-MM-DD`.
    if bytes.len() < 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return None;
    }
    let year: i64 = s.get(0..4)?.parse().ok()?;
    let month: i64 = s.get(5..7)?.parse().ok()?;
    let day: i64 = s.get(8..10)?.parse().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let date_ms = days_from_civil(year, month, day)?.checked_mul(MS_PER_DAY)?;

    let rest = &s[10..];
    if rest.is_empty() {
        return Some(date_ms);
    }
    // Time part follows a `T` (or space) separator.
    let sep = rest.as_bytes()[0];
    if sep != b'T' && sep != b't' && sep != b' ' {
        return None;
    }
    let mut time = &rest[1..];

    // Trailing timezone: `Z` or `±HH:MM` / `±HHMM`. We only honour `Z` /
    // `+00:00` (UTC) — a non-UTC offset is parsed but its minutes applied.
    let mut offset_min: i64 = 0;
    if let Some(stripped) = time.strip_suffix('Z').or_else(|| time.strip_suffix('z')) {
        time = stripped;
    } else if let Some(idx) = time.rfind(['+', '-']) {
        // Guard: the `-`/`+` must be in the timezone tail, not part of time.
        let (head, tz) = time.split_at(idx);
        let sign = if tz.starts_with('-') { -1 } else { 1 };
        let tz = &tz[1..].replace(':', "");
        if tz.len() == 4 {
            let oh: i64 = tz.get(0..2)?.parse().ok()?;
            let om: i64 = tz.get(2..4)?.parse().ok()?;
            offset_min = sign * (oh * 60 + om);
            time = head;
        }
    }

    let mut parts = time.split(':');
    let hours: i64 = parts.next()?.parse().ok()?;
    let mins: i64 = parts.next().unwrap_or("0").parse().ok()?;
    let sec_field = parts.next().unwrap_or("0");
    let (secs, millis): (i64, i64) = match sec_field.split_once('.') {
        Some((s, frac)) => {
            // Untrusted text: a cut inside a longer character would panic.
            if !frac.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            // Pad / truncate the fraction to exactly 3 digits (ms).
            let mut f = frac.to_owned();
            f.truncate(3);
            while f.len() < 3 {
                f.push('0');
            }
            (s.parse().ok()?, f.parse().ok()?)
        }
        None => (sec_field.parse().ok()?, 0),
    };
    if !(0..=24).contains(&hours) || !(0..=59).contains(&mins) || !(0..=60).contains(&secs) {
        return None;
    }
    let time_ms = ((hours * 60 + mins) * 60 + secs) * 1000 + millis - offset_min * 60_000;
    Some(date_ms + time_ms)
}

// ── JSON facades for the wasm / FFI bridges ──────────────────────────────

/// JSON-bridged [`bean_to_wire`]. Input: a [`Bean`] JSON + the roaster's
/// remote id. Output: the [`BagWire`] JSON.
///
/// # Errors
/// The JSON parse / serialise error string on a malformed `bean_json`.
pub fn bean_to_wire_json(
    bean_json: &str,
    roaster_remote_id: Option<&str>,
) -> Result<String, String> {
    let bean: Bean = serde_json::from_str(bean_json).map_err(|e| e.to_string())?;
    let wire = bean_to_wire(&bean, roaster_remote_id);
    serde_json::to_string(&wire).map_err(|e| e.to_string())
}

/// JSON-bridged [`bean_from_wire`]. Input: a [`BagWire`] JSON. Output: the
/// decoded [`Bean`] JSON.
///
/// # Errors
/// The JSON parse / serialise error string on a malformed `wire_json`.
pub fn bean_from_wire_json(
    wire_json: &str,
    local_roaster_id: Option<&str>,
    fallback_id: &str,
    now_ms: i64,
) -> Result<String, String> {
    let wire: BagWire = serde_json::from_str(wire_json).map_err(|e| e.to_string())?;
    let bean = bean_from_wire(&wire, local_roaster_id, fallback_id, now_ms);
    serde_json::to_string(&bean).map_err(|e| e.to_string())
}

/// JSON-bridged [`roaster_to_wire`].
///
/// # Errors
/// The JSON parse / serialise error string on a malformed `roaster_json`.
pub fn roaster_to_wire_json(roaster_json: &str) -> Result<String, String> {
    let roaster: Roaster = serde_json::from_str(roaster_json).map_err(|e| e.to_string())?;
    let wire = roaster_to_wire(&roaster);
    serde_json::to_string(&wire).map_err(|e| e.to_string())
}

/// JSON-bridged [`roaster_from_wire`].
///
/// # Errors
/// The JSON parse / serialise error string on a malformed `wire_json`.
pub fn roaster_from_wire_json(
    wire_json: &str,
    fallback_id: &str,
    now_ms: i64,
) -> Result<String, String> {
    let wire: RoasterWire = serde_json::from_str(wire_json).map_err(|e| e.to_string())?;
    let roaster = roaster_from_wire(&wire, fallback_id, now_ms);
    serde_json::to_string(&roaster).map_err(|e| e.to_string())
}

/// JSON-bridged [`wire_shot_from_detail`]. Input:
/// `{"summary": {"id", "clock", "updated_at"}, "detail": <ShotDetail>}`
/// (`clock` / `updated_at` are unix **sec**). Output: the [`WireShot`] JSON.
///
/// # Errors
/// The JSON parse / serialise error string on malformed input.
pub fn wire_shot_from_detail_json(payload: &str) -> Result<String, String> {
    #[derive(Deserialize)]
    struct Summary {
        id: String,
        clock: i64,
        updated_at: i64,
    }
    #[derive(Deserialize)]
    struct In {
        summary: Summary,
        detail: Value,
    }
    let inp: In = serde_json::from_str(payload).map_err(|e| e.to_string())?;
    let wire = wire_shot_from_detail(
        &inp.summary.id,
        inp.summary.clock,
        inp.summary.updated_at,
        &inp.detail,
    );
    serde_json::to_string(&wire).map_err(|e| e.to_string())
}

/// JSON-bridged [`samples_from_visualizer_detail`]. Input: a `ShotDetail`
/// JSON. Output: a `TimedSample[]` JSON.
///
/// # Errors
/// The JSON parse / serialise error string on a malformed `detail_json`.
pub fn samples_from_visualizer_detail_json(detail_json: &str) -> Result<String, String> {
    let detail: Value = serde_json::from_str(detail_json).map_err(|e| e.to_string())?;
    let samples = samples_from_visualizer_detail(&detail);
    serde_json::to_string(&samples).map_err(|e| e.to_string())
}

// ── Shot PATCH body ──────────────────────────────────────────────────────

/// Crema star rating (0..=5) → Visualizer `flavor` (0..=15) — the exact
/// inverse of the pull-side `rating = clamp(round(flavor / 3), 0, 5)` in
/// [`wire_shot_from_detail`], kept adjacent so the pair can't drift.
#[must_use]
pub fn rating_to_flavor(rating: u8) -> u8 {
    (rating.min(5)) * 3
}

/// Everything a shot-annotation PATCH can carry, gathered by the shell
/// (which owns the config lookups — include-notes opt-out, effective
/// privacy, bag/tag resolution) and assembled here so both shells emit
/// an identical wire body (review #42: the two builders had drifted —
/// Android sent only `bean_brand`/`bean_type` of the inline-bean block,
/// and the shells disagreed on what a cleared rating does to `flavor`).
/// All fields optional: an absent field is omitted from the body, never
/// sent as `null`.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ShotPatchInputs {
    /// Star rating 0..=5. `None` OR `0` = unrated → `flavor` is omitted,
    /// never sent as 0 — a cleared local rating must not clobber a
    /// cupping score the user set on visualizer.coffee directly.
    pub rating: Option<u8>,
    /// Tasting notes → `private_notes`. The shell gates this on its
    /// include-notes pref (an opt-out must not leak via an edit); an
    /// empty string is sent as-is (it clears the remote notes).
    pub notes: Option<String>,
    /// Effective per-shot visibility (`"public" | "unlisted" | "private"`).
    pub privacy: Option<String>,
    /// Equipment-level grinder model → `grinder_model`.
    pub grinder_model: Option<String>,
    /// Visualizer coffee-bag id to (re)link → `coffee_bag_id`.
    pub coffee_bag_id: Option<String>,
    /// Tags → `tag_list`, an absolute list. `None` omits it; `Some([])` sends
    /// `[]`, which clears the remote tags, so only a tag push should pass one.
    pub tag_list: Option<Vec<String>>,
    /// Inline bean: roaster display name → `bean_brand`.
    pub bean_brand: Option<String>,
    /// Inline bean: bean/bag name → `bean_type`.
    pub bean_type: Option<String>,
    /// Inline bean: ISO `yyyy-mm-dd` roast date → `roast_date`.
    pub roast_date: Option<String>,
    /// Inline bean: Crema roast level 1..=10, RAW — the lossy 5-band
    /// mapping ([`roast_level_to_wire`]) lives here, not in the shell.
    pub roast_level: Option<f64>,
    /// Inline bean: the bean's free-form notes → `bean_notes`.
    pub bean_notes: Option<String>,
    /// Inline bean: the bean's recorded dial → `grinder_setting`.
    pub grinder_setting: Option<String>,
    /// The shot's grinding speed, rpm: appended to `grinder_setting` as
    /// "480 700rpm" (owner decision 6). `None` sends the dial alone.
    #[serde(default)]
    pub grind_rpm: Option<u32>,
    /// Who made the shot → `barista` (editable on free accounts too).
    /// `None` = leave the remote value alone; a blank string is sent as
    /// `""`, which clears it. The shells pass `Some` only when the barista
    /// was edited locally (the name, or `""` once cleared) and `None` for
    /// any other edit, so a rating change never overwrites — or, for a shot
    /// whose barista was set elsewhere, wipes — the remote barista (final
    /// review 06 #1).
    pub barista: Option<String>,
    /// The shot's dose, grams → `bean_weight` (#899), so a dose edit reaches
    /// the uploaded copy as a grind edit does. A free-account field. `None`,
    /// zero or not finite leaves the remote value alone.
    #[serde(default)]
    pub bean_weight: Option<f64>,
    /// The TDS or the extraction was edited here: send [`Self::tds`] and
    /// [`Self::extraction_yield`] (free-account fields). Otherwise the remote
    /// values stay, since Crema doesn't pull them (#767).
    #[serde(default)]
    pub send_extraction: Option<bool>,
    /// Total dissolved solids, percent → `drink_tds`. With
    /// [`Self::send_extraction`], `None` clears the remote one.
    #[serde(default)]
    pub tds: Option<f64>,
    /// Extraction yield, percent → `drink_ey`, as [`Self::tds`].
    #[serde(default)]
    pub extraction_yield: Option<f64>,
}

/// Assemble the `PATCH /shots/{id}` body (the inner object — the shell
/// wraps it in the spec's `{ "shot": … }` envelope). Blank-after-trim
/// strings are omitted like absent ones, except `notes` (see
/// [`ShotPatchInputs::notes`]) and `barista` (see
/// [`ShotPatchInputs::barista`]), whose blank value clears the remote one.
#[must_use]
pub fn visualizer_shot_patch(inputs: &ShotPatchInputs) -> Value {
    let mut body = Map::new();
    let mut put_trimmed = |key: &str, v: &Option<String>| {
        if let Some(s) = v {
            let t = s.trim();
            if !t.is_empty() {
                body.insert(key.to_owned(), Value::String(t.to_owned()));
            }
        }
    };
    put_trimmed("bean_brand", &inputs.bean_brand);
    put_trimmed("bean_type", &inputs.bean_type);
    put_trimmed("roast_date", &inputs.roast_date);
    // `bean_notes` / `private_notes` are rich text since visualizer d4ba57d3.
    put_trimmed(
        "bean_notes",
        &inputs.bean_notes.as_deref().map(plain_to_html),
    );
    put_trimmed(
        "grinder_setting",
        &crate::shot_grinder::visualizer_grind_text(
            inputs.grinder_setting.as_deref(),
            inputs.grind_rpm,
        ),
    );
    put_trimmed("grinder_model", &inputs.grinder_model);
    if let Some(barista) = &inputs.barista {
        body.insert(
            "barista".to_owned(),
            Value::String(barista.trim().to_owned()),
        );
    }
    if let Some(dose) = inputs.bean_weight.filter(|g| g.is_finite() && *g > 0.0) {
        // A dose kept as f32 crosses as 18.200000762939453: to the hundredth,
        // as the upload's `bean_weight` reads.
        let rounded = (dose * 100.0).round() / 100.0;
        if let Some(n) = serde_json::Number::from_f64(rounded) {
            body.insert("bean_weight".to_owned(), Value::Number(n));
        }
    }
    if inputs.send_extraction == Some(true) {
        // String columns: `""` clears one, as for the barista.
        for (key, value) in [
            ("drink_tds", inputs.tds),
            ("drink_ey", inputs.extraction_yield),
        ] {
            let text = value
                .filter(|v| v.is_finite())
                .map(|v| ((v * 100.0).round() / 100.0).to_string())
                .unwrap_or_default();
            body.insert(key.to_owned(), Value::String(text));
        }
    }
    if let Some(level) = roast_level_to_wire(inputs.roast_level) {
        body.insert("roast_level".to_owned(), Value::String(level));
    }
    if let Some(rating) = inputs.rating.filter(|r| *r > 0) {
        body.insert(
            "flavor".to_owned(),
            Value::Number(rating_to_flavor(rating).into()),
        );
    }
    if let Some(notes) = &inputs.notes {
        body.insert(
            "private_notes".to_owned(),
            Value::String(plain_to_html(notes)),
        );
    }
    if let Some(bag) = &inputs.coffee_bag_id {
        body.insert("coffee_bag_id".to_owned(), Value::String(bag.clone()));
    }
    if let Some(tags) = &inputs.tag_list {
        body.insert(
            "tag_list".to_owned(),
            Value::Array(tags.iter().map(|t| Value::String(t.clone())).collect()),
        );
    }
    if let Some(privacy) = &inputs.privacy {
        body.insert("privacy".to_owned(), Value::String(privacy.clone()));
    }
    Value::Object(body)
}

/// `PATCH /shots/{id}` keys Visualizer accepts from **premium** accounts
/// only — `Shot.editable_attributes(user)` (visualizer `app/models/shot.rb`)
/// adds `image`, `private_notes`, the eight tasting scores
/// (`TASTING_ASSESSMENT_ATTRIBUTES`), `tag_list` and `metadata` only when
/// `user.premium?`, and `coffee_bag_id` only when
/// `user.coffee_management_enabled?` (which itself requires premium). For a
/// free account these keys are dropped server-side, and a PATCH left with
/// nothing permitted fails 400 (`ParameterMissing`).
pub const VISUALIZER_PREMIUM_SHOT_FIELDS: &[&str] = &[
    "private_notes",
    "image",
    "fragrance",
    "aroma",
    "flavor",
    "aftertaste",
    "acidity",
    "bitterness",
    "sweetness",
    "mouthfeel",
    "tag_list",
    "metadata",
    "coffee_bag_id",
];

/// `PATCH /shots/{id}` keys every account may write — the base of
/// `Shot.editable_attributes`: `profile_title`, `barista`, `bean_weight`,
/// `canonical_coffee_bag_id` and `Parsers::Base::EXTRA_DATA_METHODS`.
/// Anything outside this list and [`VISUALIZER_PREMIUM_SHOT_FIELDS`] (e.g.
/// `privacy`, which the API does not take on a PATCH) is ignored upstream.
pub const VISUALIZER_SHOT_FIELDS: &[&str] = &[
    "profile_title",
    "barista",
    "bean_weight",
    "canonical_coffee_bag_id",
    "drink_weight",
    "grinder_model",
    "grinder_setting",
    "bean_brand",
    "bean_type",
    "roast_level",
    "roast_date",
    "drink_tds",
    "drink_ey",
    "espresso_enjoyment",
    "espresso_notes",
    "bean_notes",
];

/// Fit an edit-sync `PATCH /shots/{id}` body (the inner object) to the
/// account's tier.
///
/// - `premium` — the cached premium flag: `Some(true)` keeps the body as
///   is; `Some(false)` **and `None` (not probed yet)** drop every
///   [`VISUALIZER_PREMIUM_SHOT_FIELDS`] key, silently — the server would
///   drop them anyway, and an unknown tier must never make the PATCH fail.
///
/// Returns `None` — skip the request, no error — when nothing the server
/// would apply is left (no [`VISUALIZER_SHOT_FIELDS`] key, nor a premium
/// key on a premium account): such a PATCH is a no-op at best and a 400 at
/// worst. A non-object `body` is `None` too.
#[must_use]
pub fn visualizer_shot_patch_for_account(body: Value, premium: Option<bool>) -> Option<Value> {
    let Value::Object(mut map) = body else {
        return None;
    };
    let premium = premium == Some(true);
    if !premium {
        map.retain(|k, _| !VISUALIZER_PREMIUM_SHOT_FIELDS.contains(&k.as_str()));
    }
    let applies = map.keys().any(|k| {
        VISUALIZER_SHOT_FIELDS.contains(&k.as_str())
            || (premium && VISUALIZER_PREMIUM_SHOT_FIELDS.contains(&k.as_str()))
    });
    applies.then_some(Value::Object(map))
}

/// JSON-bridged [`visualizer_shot_patch`] + [`visualizer_shot_patch_for_account`]
/// — the edit-sync PATCH body for this account. Input: a [`ShotPatchInputs`]
/// JSON and the cached premium flag (`None` = unknown → treated as free).
/// Output: the PATCH body JSON, or `None` when the shell must skip the
/// request (nothing the server would apply).
///
/// # Errors
/// The JSON parse error string on a malformed `inputs_json`.
pub fn visualizer_shot_patch_json(
    inputs_json: &str,
    premium: Option<bool>,
) -> Result<Option<String>, String> {
    let inputs: ShotPatchInputs = serde_json::from_str(inputs_json).map_err(|e| e.to_string())?;
    visualizer_shot_patch_for_account(visualizer_shot_patch(&inputs), premium)
        .map(|body| serde_json::to_string(&body).map_err(|e| e.to_string()))
        .transpose()
}

// ── Rich-text notes (Visualizer ≥ d4ba57d3) ───────────────────────────────
//
// Since visualizer d4ba57d3 (2026-07-31, API 1.16.0) the shot notes
// (`bean_notes`, `espresso_notes`, `private_notes`) and the coffee-bag
// `notes` are ActionText rich text: `GET` returns sanitized HTML and
// `PATCH`/`POST` take HTML (run through `RichTextSanitizer.sanitize`, which
// keeps the Rails safe-list tags and drops scripts/media). Crema keeps
// notes as plain text, so it converts at the wire: [`html_to_plain`] on
// every pull, [`plain_to_html`] on every push.

/// Plain text → the HTML Visualizer stores, byte-for-byte what visualizer's
/// own `RichTextSanitizer.from_plain_text` produces: HTML-escape, split into
/// paragraphs on blank lines (`\n{2,}`), wrap each in `<p>…</p>` and turn the
/// remaining single newlines into `<br>`. E.g. `"First <line>\nSecond\n\nNext"`
/// → `"<p>First &lt;line&gt;<br>Second</p><p>Next</p>"`.
///
/// Normalises first so the round trip through [`html_to_plain`] is stable:
/// CRLF/CR → LF, the whole text trimmed, whitespace-only paragraphs dropped.
/// An empty / whitespace-only input yields `""` (a PATCH with `""` clears
/// the remote notes).
#[must_use]
pub fn plain_to_html(plain: &str) -> String {
    let text = plain.replace("\r\n", "\n").replace('\r', "\n");
    let mut out = String::new();
    let mut para = String::new();
    let flush = |para: &mut String, out: &mut String| {
        let p = para.trim_matches('\n');
        if !p.trim().is_empty() {
            out.push_str("<p>");
            out.push_str(&escape_html(p).replace('\n', "<br>"));
            out.push_str("</p>");
        }
        para.clear();
    };
    for line in text.trim().split('\n') {
        if line.trim().is_empty() {
            // A blank (or whitespace-only) line ends the paragraph.
            flush(&mut para, &mut out);
        } else {
            if !para.is_empty() {
                para.push('\n');
            }
            para.push_str(line);
        }
    }
    flush(&mut para, &mut out);
    out
}

/// HTML-escape like Ruby's `ERB::Util.html_escape` (`& < > " '`).
fn escape_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

/// Visualizer's sanitized HTML notes → plain text.
///
/// Keeps the structure a plain-text note can carry: paragraphs and block
/// elements (`p`, `div`, headings, `blockquote`, `pre`, `ul`/`ol`, `hr`) end
/// with a blank line, `<br>` is a newline, list items become `- item` /
/// `1. item` lines, `<pre>` keeps its newlines. Every other tag (`strong`,
/// `em`, `a`, `span`, …) is dropped and its text kept; `script` / `style`
/// content is dropped. Entities are decoded (`&amp; &lt; &gt; &quot;
/// &apos; &#39; &nbsp;` and other common named ones, plus numeric
/// `&#NNN;` / `&#xHH;`); an unknown entity is left as written.
///
/// Old plain-text replies (pre-d4ba57d3, cached rows, or the Beanconqueror
/// format, which still serialises plain text) pass through: a string with
/// no tag is only entity-decoded and trimmed. (Visualizer's sanitizer also
/// returns tagless text for a note PATCHed as bare text, but escapes `&`/`<`
/// in it — hence the decode.)
///
/// Inverse of [`plain_to_html`]: `html_to_plain(plain_to_html(p))` is `p`
/// for any normalised `p` (trimmed, LF line ends, no whitespace-only
/// paragraphs, no runs of 3+ newlines).
#[must_use]
pub fn html_to_plain(html: &str) -> String {
    if !looks_like_html(html) {
        return decode_entities(html).trim().to_owned();
    }
    let mut w = PlainWriter::default();
    let bytes = html.as_bytes();
    let mut i = 0;
    let mut text_start = 0;
    while i < bytes.len() {
        if bytes[i] != b'<' {
            i += 1;
            continue;
        }
        let Some((tag, end)) = parse_tag(html, i) else {
            i += 1;
            continue;
        };
        w.text(&html[text_start..i]);
        i = end;
        match tag {
            Tag::Comment => {}
            Tag::Element { name, closing } => {
                if !closing && (name == "script" || name == "style") {
                    // Skip to the matching close tag (defensive — the
                    // sanitizer already strips these).
                    let close = format!("</{name}");
                    let rest = html[i..].to_ascii_lowercase();
                    i = rest.find(&close).map_or(html.len(), |at| {
                        html[i + at..]
                            .find('>')
                            .map_or(html.len(), |gt| i + at + gt + 1)
                    });
                } else {
                    w.tag(&name, closing);
                }
            }
        }
        text_start = i;
    }
    w.text(&html[text_start..]);
    w.finish()
}

/// Whether `s` contains at least one HTML tag (`<name`, `</name`, `<!--`).
fn looks_like_html(s: &str) -> bool {
    let b = s.as_bytes();
    b.windows(2)
        .any(|w| w[0] == b'<' && (w[1].is_ascii_alphabetic() || w[1] == b'/' || w[1] == b'!'))
        && (0..b.len()).any(|i| b[i] == b'<' && parse_tag(s, i).is_some())
}

enum Tag {
    Comment,
    Element { name: String, closing: bool },
}

/// Parse the tag starting at `s[at] == '<'`; returns it and the index just
/// past its `>`. Quoted attribute values may contain `>`.
fn parse_tag(s: &str, at: usize) -> Option<(Tag, usize)> {
    let rest = &s[at..];
    if let Some(body) = rest.strip_prefix("<!--") {
        let end = body.find("-->").map_or(s.len(), |e| at + 4 + e + 3);
        return Some((Tag::Comment, end));
    }
    let b = rest.as_bytes();
    let mut j = 1;
    let closing = b.get(j) == Some(&b'/');
    if closing {
        j += 1;
    }
    let name_start = j;
    while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'-') {
        j += 1;
    }
    if j == name_start || !b[name_start].is_ascii_alphabetic() {
        return None;
    }
    let name = rest[name_start..j].to_ascii_lowercase();
    let mut quote: Option<u8> = None;
    while j < b.len() {
        match (quote, b[j]) {
            (None, b'>') => return Some((Tag::Element { name, closing }, at + j + 1)),
            (None, q @ (b'"' | b'\'')) => quote = Some(q),
            (Some(q), c) if c == q => quote = None,
            (None, b'<') => return None, // a stray `<`, not a tag
            _ => {}
        }
        j += 1;
    }
    None
}

/// Accumulates plain text from the tag stream.
#[derive(Default)]
struct PlainWriter {
    out: String,
    /// Open lists: `None` = `ul`, `Some(n)` = `ol` with the next number.
    lists: Vec<Option<u32>>,
    /// Inside `<pre>` (keep raw newlines).
    pre: usize,
}

impl PlainWriter {
    fn text(&mut self, raw: &str) {
        if raw.is_empty() {
            return;
        }
        let decoded = decode_entities(raw);
        if self.pre > 0 {
            self.out.push_str(&decoded);
            return;
        }
        // Outside <pre>, a raw newline is markup whitespace (Kramdown emits
        // `<br />\n`, `<ul>\n  <li>`): drop whitespace-only runs that hold a
        // newline, and turn any other newline into a space.
        if decoded.contains('\n') && decoded.trim().is_empty() {
            return;
        }
        let mut t = decoded.as_str();
        if t.starts_with(['\n', '\r']) || (self.at_line_start() && t.trim_start() != t) {
            let trimmed = t.trim_start();
            if t[..t.len() - trimmed.len()].contains('\n') {
                t = trimmed;
            }
        }
        let tail = t.trim_end();
        if t[tail.len()..].contains('\n') {
            t = tail;
        }
        self.out
            .push_str(&t.replace("\r\n", " ").replace(['\n', '\r'], " "));
    }

    fn at_line_start(&self) -> bool {
        self.out.is_empty() || self.out.ends_with('\n')
    }

    fn newline(&mut self) {
        if !self.out.is_empty() && !self.out.ends_with('\n') {
            self.out.push('\n');
        }
    }

    fn paragraph_break(&mut self) {
        if self.out.is_empty() {
            return;
        }
        self.newline();
        if !self.out.ends_with("\n\n") {
            self.out.push('\n');
        }
    }

    fn tag(&mut self, name: &str, closing: bool) {
        match name {
            "br" => self.out.push('\n'),
            "hr" => self.paragraph_break(),
            "p" | "div" | "blockquote" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "figure"
            | "figcaption" | "table" | "dl" => self.paragraph_break(),
            "pre" => {
                self.paragraph_break();
                if closing {
                    self.pre = self.pre.saturating_sub(1);
                } else {
                    self.pre += 1;
                }
            }
            "ul" | "ol" => {
                if closing {
                    self.lists.pop();
                    if self.lists.is_empty() {
                        self.paragraph_break();
                    } else {
                        self.newline();
                    }
                } else {
                    if self.lists.is_empty() {
                        self.paragraph_break();
                    } else {
                        self.newline();
                    }
                    self.lists.push((name == "ol").then_some(1));
                }
            }
            "li" if !closing => {
                self.newline();
                let depth = self.lists.len().saturating_sub(1);
                self.out.push_str(&"  ".repeat(depth));
                match self.lists.last_mut() {
                    Some(Some(n)) => {
                        self.out.push_str(&format!("{n}. "));
                        *n += 1;
                    }
                    _ => self.out.push_str("- "),
                }
            }
            "li" | "tr" | "dt" | "dd" => self.newline(),
            _ => {}
        }
    }

    fn finish(self) -> String {
        // Trim trailing spaces on each line, collapse 3+ newlines to a blank
        // line, trim the whole.
        let mut out = String::with_capacity(self.out.len());
        let mut newlines = 0;
        for line in self.out.split('\n') {
            let line = line.trim_end();
            if line.is_empty() {
                newlines += 1;
                continue;
            }
            if !out.is_empty() {
                out.push_str(if newlines >= 2 { "\n\n" } else { "\n" });
            }
            out.push_str(line);
            newlines = 1;
        }
        out
    }
}

/// Decode HTML character references. Unknown named entities stay verbatim.
fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_owned();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        let decoded = after.find(';').filter(|&semi| semi <= 10).and_then(|semi| {
            let name = &after[..semi];
            let c = if let Some(num) = name.strip_prefix('#') {
                let code = if let Some(hex) = num.strip_prefix(['x', 'X']) {
                    u32::from_str_radix(hex, 16).ok()
                } else {
                    num.parse::<u32>().ok()
                };
                code.and_then(char::from_u32).map(String::from)
            } else {
                named_entity(name).map(str::to_owned)
            };
            c.map(|c| (c, semi))
        });
        match decoded {
            Some((c, semi)) => {
                out.push_str(&c);
                rest = &after[semi + 1..];
            }
            None => {
                out.push('&');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// The named entities Visualizer's serializer (Nokogiri) emits (`amp lt gt
/// quot nbsp`) plus common typographic ones a pasted note may carry. A
/// non-breaking space becomes a plain space (it's what a plain-text note
/// means by it).
fn named_entity(name: &str) -> Option<&'static str> {
    Some(match name {
        "amp" => "&",
        "lt" => "<",
        "gt" => ">",
        "quot" => "\"",
        "apos" => "'",
        "nbsp" => " ",
        "ndash" => "\u{2013}",
        "mdash" => "\u{2014}",
        "hellip" => "\u{2026}",
        "lsquo" => "\u{2018}",
        "rsquo" => "\u{2019}",
        "ldquo" => "\u{201C}",
        "rdquo" => "\u{201D}",
        "deg" => "\u{00B0}",
        "middot" => "\u{00B7}",
        "times" => "\u{00D7}",
        "copy" => "\u{00A9}",
        "reg" => "\u{00AE}",
        "trade" => "\u{2122}",
        "bull" => "\u{2022}",
        "frac12" => "\u{00BD}",
        "frac14" => "\u{00BC}",
        "frac34" => "\u{00BE}",
        _ => return None,
    })
}

// ── Tests ────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    // ── roast-level banding (GEN1) ─────────────────────────────────────

    #[test]
    fn roast_level_lands_every_level_on_an_in_band_rep() {
        let reps = [2u8, 3, 5, 7, 9];
        for lvl in 1..=10 {
            let back = roast_level_from_wire(roast_level_to_wire(Some(f64::from(lvl))).as_deref())
                .unwrap();
            assert!(reps.contains(&back), "level {lvl} → {back}");
        }
    }

    #[test]
    fn roast_level_is_idempotent_after_first_hop() {
        for lvl in 1..=10 {
            let once = roast_level_from_wire(roast_level_to_wire(Some(f64::from(lvl))).as_deref())
                .unwrap();
            let twice =
                roast_level_from_wire(roast_level_to_wire(Some(f64::from(once))).as_deref())
                    .unwrap();
            assert_eq!(once, twice, "level {lvl}");
        }
    }

    #[test]
    fn roast_level_maps_canonical_labels_medium_dark_to_7() {
        assert_eq!(roast_level_from_wire(Some("Light")), Some(2));
        assert_eq!(roast_level_from_wire(Some("Medium-Light")), Some(3));
        assert_eq!(roast_level_from_wire(Some("Medium")), Some(5));
        assert_eq!(roast_level_from_wire(Some("Medium-Dark")), Some(7));
        assert_eq!(roast_level_from_wire(Some("Dark")), Some(9));
    }

    #[test]
    fn roast_level_null_for_unset_or_unrecognised() {
        assert_eq!(roast_level_to_wire(None), None);
        assert_eq!(roast_level_from_wire(None), None);
        assert_eq!(roast_level_from_wire(Some("")), None);
        assert_eq!(roast_level_from_wire(Some("chartreuse")), None);
    }

    // ── bean wire round-trip (mirrors the TS vitest) ───────────────────

    fn round_trip_bean() -> Bean {
        let mut bean = Bean::new(
            "bean-1".to_owned(),
            "Yirgacheffe".to_owned(),
            1_700_000_000_000,
        );
        bean.roaster_id = Some("r-local".to_owned());
        bean.roasted_on = Some("2026-05-01".to_owned());
        bean.roast_level = Some(5); // a band rep, survives losslessly
        bean.mix = Some(BeanMix::Single);
        bean.decaf = true;
        bean.favourite = true;
        bean.bag_size = 250.0;
        bean.remaining = 137.0;
        bean.grinder = "Niche Zero".to_owned();
        bean.grinder_setting = "18".to_owned();
        bean.origin = BeanOrigin {
            country: Some("Ethiopia".to_owned()),
            variety: Some("Heirloom".to_owned()),
            ..BeanOrigin::default()
        };
        bean.notes = "floral".to_owned();
        bean.beanconqueror_id = Some("bc-9".to_owned());
        bean.metadata = serde_json::json!({ "custom": "keep-me" });
        bean
    }

    #[test]
    fn bean_round_trips_through_metadata_crema() {
        let bean = round_trip_bean();
        let wire = bean_to_wire(&bean, Some("rv-1"));
        // Local lookup: rv-1 → r-local (mirrors the TS closure).
        let back = bean_from_wire(&wire, Some("r-local"), "bean-fallback", 1_700_000_000_000);

        assert_eq!(back.name, "Yirgacheffe");
        assert_eq!(back.roaster_id.as_deref(), Some("r-local"));
        assert_eq!(back.roasted_on.as_deref(), Some("2026-05-01"));
        assert_eq!(back.roast_level, Some(5));
        assert_eq!(back.mix, Some(BeanMix::Single));
        assert!(back.decaf);
        assert!(back.favourite);
        assert_eq!(back.bag_size, 250.0);
        assert_eq!(back.remaining, 137.0);
        assert_eq!(back.grinder, "Niche Zero");
        assert_eq!(back.grinder_setting, "18");
        assert_eq!(back.origin.country.as_deref(), Some("Ethiopia"));
        assert_eq!(back.origin.variety.as_deref(), Some("Heirloom"));
        assert_eq!(back.notes, "floral");
        assert_eq!(back.beanconqueror_id.as_deref(), Some("bc-9"));
        // The user metadata blob round-trips; the Crema-only block is stripped.
        assert_eq!(back.metadata, serde_json::json!({ "custom": "keep-me" }));
    }

    #[test]
    fn bean_uses_crema_id_when_present_else_fallback() {
        let bean = round_trip_bean();
        let wire = bean_to_wire(&bean, None);
        let back = bean_from_wire(&wire, None, "bean-fallback", 0);
        // `crema_id` rode through the metadata → the original id wins.
        assert_eq!(back.id, "bean-1");

        // A wire with no `crema` block falls back to the shell-minted id.
        let bare = BagWire {
            name: "x".to_owned(),
            ..BagWire::default()
        };
        let decoded = bean_from_wire(&bare, None, "bean-fallback", 0);
        assert_eq!(decoded.id, "bean-fallback");
    }

    #[test]
    fn bean_mix_round_trips_from_the_crema_block() {
        // GEN regression: a single/blend mix must survive the round-trip
        // (the old TS read the wrong metadata path so `mix` came back null).
        for mix in [BeanMix::Single, BeanMix::Blend] {
            let mut bean = round_trip_bean();
            bean.mix = Some(mix);
            let wire = bean_to_wire(&bean, None);
            let back = bean_from_wire(&wire, None, "f", 0);
            assert_eq!(back.mix, Some(mix));
        }
    }

    // ── roaster wire round-trip ────────────────────────────────────────

    #[test]
    fn roaster_round_trips_visualizer_fields() {
        let mut roaster = Roaster::new("roaster-1".to_owned(), "Onyx".to_owned(), 0);
        roaster.visualizer_id = Some("rv-7".to_owned());
        roaster.website = Some("https://onyx.coffee".to_owned());
        roaster.image_url = Some("https://onyx.coffee/logo.png".to_owned());
        roaster.catalogue_roaster_id = Some("canon-3".to_owned());

        let back = roaster_from_wire(&roaster_to_wire(&roaster), "fallback", 0);
        assert_eq!(back.name, "Onyx");
        assert_eq!(back.visualizer_id.as_deref(), Some("rv-7"));
        assert_eq!(back.website.as_deref(), Some("https://onyx.coffee"));
        assert_eq!(
            back.image_url.as_deref(),
            Some("https://onyx.coffee/logo.png")
        );
        assert_eq!(back.catalogue_roaster_id.as_deref(), Some("canon-3"));
        assert_eq!(back.canonical_roaster_id, None);
    }

    #[test]
    fn roaster_local_dedup_pointer_never_reaches_the_wire() {
        // The local dedup pointer is a `roaster:<uuid>` row id — sending it
        // as Visualizer's catalogue link would be wrong (and not a UUID).
        let mut roaster = Roaster::new("roaster-2".to_owned(), "Onyx".to_owned(), 0);
        roaster.canonical_roaster_id = Some("roaster:other".to_owned());
        assert_eq!(roaster_to_wire(&roaster).canonical_roaster_id, None);
        roaster.catalogue_roaster_id = Some("cr-9".to_owned());
        assert_eq!(
            roaster_to_wire(&roaster).canonical_roaster_id.as_deref(),
            Some("cr-9")
        );
    }

    // ── catalogue links on the bag wire ────────────────────────────────

    #[test]
    fn bean_catalogue_links_round_trip() {
        let mut bean = round_trip_bean();
        bean.canonical_coffee_bag_id = Some("cb-1".to_owned());
        bean.canonical_roaster_id = Some("cr-1".to_owned());
        let wire = bean_to_wire(&bean, Some("rv-1"));
        assert_eq!(wire.canonical_coffee_bag_id.as_deref(), Some("cb-1"));
        let json = serde_json::to_value(&wire).unwrap();
        assert_eq!(json["canonical_coffee_bag_id"], "cb-1");
        assert_eq!(
            json["metadata"]["crema"]["crema_canonical_roaster_id"],
            "cr-1"
        );
        let back = bean_from_wire(&wire, None, "f", 0);
        assert_eq!(back.canonical_coffee_bag_id.as_deref(), Some("cb-1"));
        assert_eq!(back.canonical_roaster_id.as_deref(), Some("cr-1"));
    }

    #[test]
    fn bean_without_catalogue_links_encodes_null_and_reads_the_list_summary() {
        let wire = bean_to_wire(&round_trip_bean(), None);
        assert_eq!(wire.canonical_coffee_bag_id, None);
        // A bag-list summary (no `crema` block) carrying a link set on the
        // Visualizer side is kept on pull.
        let summary: BagWire = serde_json::from_value(serde_json::json!({
            "id": "vb-1", "name": "Gesha", "roaster_id": "rv-1",
            "canonical_coffee_bag_id": "cb-7"
        }))
        .unwrap();
        let back = bean_from_wire(&summary, None, "f", 0);
        assert_eq!(back.canonical_coffee_bag_id.as_deref(), Some("cb-7"));
        assert_eq!(back.canonical_roaster_id, None);
    }

    // ── ISO datetime round-trip ────────────────────────────────────────

    #[test]
    fn iso_datetime_round_trips() {
        // 2026-05-01T12:34:56.789Z
        let ms = parse_iso_datetime_ms("2026-05-01T12:34:56.789Z").unwrap();
        assert_eq!(format_iso_datetime_ms(ms), "2026-05-01T12:34:56.789Z");
        // The epoch.
        assert_eq!(format_iso_datetime_ms(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(parse_iso_datetime_ms("1970-01-01T00:00:00.000Z"), Some(0));
    }

    #[test]
    fn iso_datetime_parses_lenient_variants() {
        // No millis.
        assert_eq!(
            parse_iso_datetime_ms("2026-05-01T00:00:00Z"),
            Some(parse_iso_datetime_ms("2026-05-01T00:00:00.000Z").unwrap())
        );
        // Date only.
        assert_eq!(
            parse_iso_datetime_ms("2026-05-01"),
            Some(days_from_civil(2026, 5, 1).unwrap() * MS_PER_DAY)
        );
        // Positive offset shifts back to UTC.
        let z = parse_iso_datetime_ms("2026-05-01T01:00:00+01:00").unwrap();
        assert_eq!(z, parse_iso_datetime_ms("2026-05-01T00:00:00Z").unwrap());
        // Garbage → None.
        assert_eq!(parse_iso_datetime_ms("not-a-date"), None);
    }

    #[test]
    fn bean_archived_at_round_trips() {
        let mut bean = round_trip_bean();
        bean.archived_at = Some(1_700_000_123_456);
        let wire = bean_to_wire(&bean, None);
        let back = bean_from_wire(&wire, None, "f", 0);
        assert_eq!(back.archived_at, Some(1_700_000_123_456));
    }

    // ── wireShotFromDetail (Default + Beanconqueror variants) ──────────

    #[test]
    fn wire_shot_from_default_detail() {
        let detail = serde_json::json!({
            "profile_title": "best of decent",
            "duration": 30.5,                 // seconds
            "drink_weight": "36.2",           // stringified grams
            "private_notes": "tasty",
            "flavor": 12,                     // 0..15 → rating 4
            "tags": ["daily-driver", 7, "lever"]
        });
        let w = wire_shot_from_detail("r-1", 1_700_000_000, 1_700_000_050, &detail);
        assert_eq!(w.id, "r-1");
        assert_eq!(w.clock, 1_700_000_000_000);
        assert_eq!(w.updated_at_ms, Some(1_700_000_050_000));
        assert_eq!(w.duration_ms, 30_500);
        assert_eq!(w.profile_title.as_deref(), Some("best of decent"));
        assert_eq!(w.final_weight_g, Some(36.2));
        assert_eq!(w.notes.as_deref(), Some("tasty"));
        assert_eq!(w.rating, Some(4));
        assert_eq!(
            w.tag_list,
            Some(vec!["daily-driver".to_owned(), "lever".to_owned()])
        ); // non-strings dropped
    }

    #[test]
    fn wire_shot_from_beanconqueror_detail_reads_nested_meta() {
        let detail = serde_json::json!({
            "profile_title": "bc shot",
            "meta": { "visualizer": {
                "duration": 27.0,
                "private_notes": "bc notes",
                "espresso_enjoyment": 9      // → rating 3
            }}
        });
        let w = wire_shot_from_detail("bc-1", 1_700_000_000, 1_700_000_000, &detail);
        assert_eq!(w.duration_ms, 27_000);
        assert_eq!(w.notes.as_deref(), Some("bc notes"));
        assert_eq!(w.rating, Some(3));
        assert_eq!(w.final_weight_g, None); // no drink_weight
        assert!(w.tag_list.is_none_or(|t| t.is_empty()));
    }

    #[test]
    fn wire_shot_missing_duration_is_zero() {
        let w = wire_shot_from_detail("x", 0, 0, &serde_json::json!({}));
        assert_eq!(w.duration_ms, 0);
        assert_eq!(w.profile_title, None);
        assert_eq!(w.rating, None);
        assert_eq!(w.bean, None);
    }

    /// Review #554 M1: a pulled grind keeps its text whole; its speed is
    /// read off it too.
    #[test]
    fn a_pulled_grind_with_a_speed_stays_whole() {
        for (text, rpm) in [
            ("480 700rpm", Some(700)),
            ("1200rpm", Some(1200)),
            ("18 clicks", None),
        ] {
            let w =
                wire_shot_from_detail("x", 0, 0, &serde_json::json!({ "grinder_setting": text }));
            let bean = w.bean.expect("bean");
            assert_eq!(
                (bean.grinder_setting.as_deref(), bean.grind_rpm),
                (Some(text), rpm)
            );
        }
    }

    #[test]
    fn wire_shot_reads_the_bean_journal_fields() {
        // Issue #44: the pull used to drop these entirely.
        let detail = serde_json::json!({
            "duration": 30.0,
            "bean_brand": "Sey",
            "bean_type": "Gesha Village",
            "roast_date": "2026-07-01",
            "roast_level": 3,               // numeric → stringified
            "bean_notes": "floral",
            "grinder_model": "Niche Zero",
            "grinder_setting": "2.4"
        });
        let w = wire_shot_from_detail("r-1", 1_700_000_000, 1_700_000_000, &detail);
        let bean = w.bean.expect("bean fields present");
        assert_eq!(bean.bean_brand.as_deref(), Some("Sey"));
        assert_eq!(bean.bean_type.as_deref(), Some("Gesha Village"));
        assert_eq!(bean.roast_date.as_deref(), Some("2026-07-01"));
        assert_eq!(bean.roast_level.as_deref(), Some("3"));
        assert_eq!(bean.bean_notes.as_deref(), Some("floral"));
        assert_eq!(bean.grinder_model.as_deref(), Some("Niche Zero"));
        assert_eq!(bean.grinder_setting.as_deref(), Some("2.4"));
    }

    #[test]
    fn wire_shot_with_blank_bean_fields_has_no_bean() {
        let detail = serde_json::json!({
            "duration": 30.0,
            "bean_brand": "",
            "bean_type": "   "
        });
        let w = wire_shot_from_detail("r-1", 0, 0, &detail);
        assert_eq!(w.bean, None);
    }

    // ── samplesFromVisualizerDetail ────────────────────────────────────

    #[test]
    fn samples_zip_columns_into_rows() {
        let detail = serde_json::json!({
            "timeframe": [0, 0.5, 1.0],
            "data": {
                "espresso_pressure": [0, 6.0, 9.0],
                "espresso_flow": [0, 1.5, 2.0],
                "espresso_temperature_basket": [90, 92, 93],
                "espresso_temperature_mix": [88, 89, 90],
                "espresso_temperature_goal": [93, 93, 93],
                "espresso_pressure_goal": [9, 9, 9],
                "espresso_flow_goal": [2, 2, 2],
                "espresso_weight": [0, 5.0, 18.0],
                "espresso_flow_weight": [0, 1.2, 1.8],
                "espresso_water_dispensed": [0, 6.0, 20.0]
            }
        });
        let samples = samples_from_visualizer_detail(&detail);
        assert_eq!(samples.len(), 3);

        // Time axis seconds → ms.
        assert_eq!(samples[1].elapsed, Duration::from_millis(500));
        assert_eq!(samples[2].elapsed, Duration::from_millis(1000));

        // Channel mapping for the second row.
        let s = &samples[1];
        assert_eq!(s.sample.group_pressure, 6.0);
        assert_eq!(s.sample.group_flow, 1.5);
        assert_eq!(s.sample.head_temp, 92.0); // from basket
        assert_eq!(s.sample.mix_temp, 89.0);
        assert_eq!(s.sample.set_head_temp, 93.0); // from temp goal
        assert_eq!(s.sample.set_group_pressure, 9.0);
        assert_eq!(s.sample.set_group_flow, 2.0);
        assert_eq!(s.sample.set_mix_temp, 0.0);
        assert_eq!(s.sample.frame_number, 0);

        // opt(): a positive reading is Some; the zeroth row's zeros are None.
        assert_eq!(s.scale_weight, Some(5.0));
        assert_eq!(s.scale_flow_weight, Some(1.2));
        // Dispensed water is the one channel that is NOT 1:1 — the wire
        // carries a tenth of the real volume, so 6.0 on the wire is 60 ml
        // (geota/crema#48).
        assert_eq!(s.dispensed_volume, Some(60.0));
        assert_eq!(samples[0].scale_weight, None);
        assert_eq!(samples[0].dispensed_volume, None);
    }

    #[test]
    fn samples_empty_without_timeframe() {
        assert!(samples_from_visualizer_detail(&serde_json::json!({})).is_empty());
        assert!(samples_from_visualizer_detail(&serde_json::json!({ "timeframe": [] })).is_empty());
        // A Beanconqueror row (no curve) yields no samples.
        assert!(
            samples_from_visualizer_detail(&serde_json::json!({ "meta": { "visualizer": {} } }))
                .is_empty()
        );
    }

    #[test]
    fn samples_coerce_stringified_numbers_and_short_columns() {
        // A channel shorter than `timeframe` reads 0 past its end; string
        // numerics coerce like JS `Number(...)`.
        let detail = serde_json::json!({
            "timeframe": ["0", "1"],
            "data": { "espresso_pressure": ["6.5"] }
        });
        let samples = samples_from_visualizer_detail(&detail);
        assert_eq!(samples.len(), 2);
        assert_eq!(samples[0].sample.group_pressure, 6.5);
        assert_eq!(samples[1].sample.group_pressure, 0.0); // past the column end
        assert_eq!(samples[1].elapsed, Duration::from_millis(1000));
    }

    // ── JSON facades ───────────────────────────────────────────────────

    #[test]
    fn json_facades_round_trip() {
        let bean = round_trip_bean();
        let bean_json = serde_json::to_string(&bean).unwrap();
        let wire_json = bean_to_wire_json(&bean_json, Some("rv-1")).unwrap();
        let back_json = bean_from_wire_json(&wire_json, Some("r-local"), "f", 0).unwrap();
        let back: Bean = serde_json::from_str(&back_json).unwrap();
        assert_eq!(back.name, "Yirgacheffe");
        assert_eq!(back.mix, Some(BeanMix::Single));
        assert_eq!(back.roaster_id.as_deref(), Some("r-local"));
    }

    #[test]
    fn json_facades_surface_parse_errors() {
        assert!(bean_to_wire_json("not json", None).is_err());
        assert!(bean_from_wire_json("not json", None, "f", 0).is_err());
        assert!(wire_shot_from_detail_json("not json").is_err());
        assert!(samples_from_visualizer_detail_json("not json").is_err());
    }

    #[test]
    fn wire_shot_json_facade_parses_summary_and_detail() {
        let payload = serde_json::json!({
            "summary": { "id": "r-1", "clock": 1_700_000_000, "updated_at": 1_700_000_050 },
            "detail": { "profile_title": "p", "duration": 25.0, "drink_weight": "40" }
        })
        .to_string();
        let out = wire_shot_from_detail_json(&payload).unwrap();
        let w: WireShot = serde_json::from_str(&out).unwrap();
        assert_eq!(w.id, "r-1");
        assert_eq!(w.duration_ms, 25_000);
        assert_eq!(w.final_weight_g, Some(40.0));
    }

    #[test]
    #[allow(clippy::cast_possible_truncation)] // f64 0..=15 → i32, exact
    fn rating_to_flavor_inverts_the_pull_mapping() {
        // Forward × inverse round-trips every rating the UI can produce.
        for rating in 0..=5u8 {
            let flavor = f64::from(rating_to_flavor(rating));
            let back = ((flavor / 3.0).round() as i32).clamp(0, 5);
            assert_eq!(back, i32::from(rating));
        }
        // Saturation on garbage input.
        assert_eq!(rating_to_flavor(200), 15);
    }

    #[test]
    fn the_dose_goes_as_bean_weight_to_the_hundredth() {
        let body = visualizer_shot_patch(&ShotPatchInputs {
            bean_weight: Some(f64::from(18.2_f32)),
            ..ShotPatchInputs::default()
        });
        assert_eq!(body["bean_weight"], serde_json::json!(18.2));
        // A free-account field: a free account keeps it.
        let free = visualizer_shot_patch_for_account(body, Some(false)).unwrap();
        assert_eq!(free["bean_weight"], serde_json::json!(18.2));
        for none in [None, Some(0.0), Some(-1.0), Some(f64::NAN)] {
            let body = visualizer_shot_patch(&ShotPatchInputs {
                bean_weight: none,
                ..ShotPatchInputs::default()
            });
            assert!(body.get("bean_weight").is_none(), "{none:?}");
        }
    }

    #[test]
    fn the_grind_speed_rides_on_the_grind_text() {
        let body = visualizer_shot_patch(&ShotPatchInputs {
            grinder_setting: Some("480".to_owned()),
            grind_rpm: Some(700),
            ..ShotPatchInputs::default()
        });
        assert_eq!(body["grinder_setting"], "480 700rpm");
        let body = visualizer_shot_patch(&ShotPatchInputs {
            grinder_setting: Some("480".to_owned()),
            ..ShotPatchInputs::default()
        });
        assert_eq!(body["grinder_setting"], "480");
    }

    #[test]
    fn shot_patch_body_carries_the_typed_slots() {
        let body = visualizer_shot_patch(&ShotPatchInputs {
            rating: Some(4),
            notes: Some("syrupy".to_owned()),
            privacy: Some("unlisted".to_owned()),
            grinder_model: Some("Niche Zero".to_owned()),
            coffee_bag_id: Some("bag-1".to_owned()),
            tag_list: Some(vec!["crema".to_owned()]),
            bean_brand: Some("Sey".to_owned()),
            bean_type: Some("Kenya AA".to_owned()),
            roast_date: Some("2026-06-17".to_owned()),
            roast_level: Some(3.0),
            bean_notes: Some("washed".to_owned()),
            grinder_setting: Some("14".to_owned()),
            grind_rpm: None,
            barista: Some(" Ana ".to_owned()),
            bean_weight: Some(18.0),
            ..ShotPatchInputs::default()
        });
        assert_eq!(body["bean_weight"], serde_json::json!(18.0));
        assert_eq!(body["flavor"], 12);
        assert_eq!(body["private_notes"], "<p>syrupy</p>");
        assert_eq!(body["privacy"], "unlisted");
        assert_eq!(body["grinder_model"], "Niche Zero");
        assert_eq!(body["coffee_bag_id"], "bag-1");
        assert_eq!(body["tag_list"], serde_json::json!(["crema"]));
        assert_eq!(body["bean_brand"], "Sey");
        assert_eq!(body["bean_type"], "Kenya AA");
        assert_eq!(body["roast_date"], "2026-06-17");
        assert_eq!(body["roast_level"], "Medium-Light");
        assert_eq!(body["bean_notes"], "<p>washed</p>");
        assert_eq!(body["grinder_setting"], "14");
        assert_eq!(body["barista"], "Ana");
    }

    #[test]
    fn cleared_rating_omits_flavor_and_empty_fields_are_absent() {
        // Rating 0 (and None) must OMIT `flavor` — a cleared local rating
        // must not clobber a server-side cupping score. Blank strings and
        // an empty tag list vanish rather than riding as ""/[]/null.
        let body = visualizer_shot_patch(&ShotPatchInputs {
            rating: Some(0),
            bean_brand: Some("  ".to_owned()),
            ..ShotPatchInputs::default()
        });
        assert_eq!(body, serde_json::json!({}));
        // Explicitly empty notes DO ride (they clear the remote notes).
        let body = visualizer_shot_patch(&ShotPatchInputs {
            notes: Some(String::new()),
            ..ShotPatchInputs::default()
        });
        assert_eq!(body, serde_json::json!({ "private_notes": "" }));
    }

    #[test]
    fn a_cleared_barista_rides_as_empty_and_an_absent_one_is_omitted() {
        // Cohort review 2026-10-25 (06 #8): clearing a shot's barista must
        // reach Visualizer, which accepts `""` for its string column.
        let cleared = visualizer_shot_patch(&ShotPatchInputs {
            barista: Some("  ".to_owned()),
            ..ShotPatchInputs::default()
        });
        assert_eq!(cleared, serde_json::json!({ "barista": "" }));
        // And it survives the free-account fit (barista is a free field).
        assert_eq!(
            visualizer_shot_patch_for_account(cleared, Some(false)),
            Some(serde_json::json!({ "barista": "" }))
        );
        let absent = visualizer_shot_patch(&ShotPatchInputs::default());
        assert!(absent.get("barista").is_none());
    }

    #[test]
    fn an_extraction_edit_rides_on_every_tier_and_only_when_edited() {
        let inputs = ShotPatchInputs {
            tds: Some(f64::from(9.35_f32)),
            extraction_yield: Some(19.84),
            ..ShotPatchInputs::default()
        };
        assert_eq!(visualizer_shot_patch(&inputs), serde_json::json!({}));
        let edited = visualizer_shot_patch(&ShotPatchInputs {
            send_extraction: Some(true),
            ..inputs
        });
        let sent = serde_json::json!({ "drink_tds": "9.35", "drink_ey": "19.84" });
        assert_eq!(edited, sent);
        assert_eq!(
            visualizer_shot_patch_for_account(edited, Some(false)),
            Some(sent)
        );
        let cleared = visualizer_shot_patch(&ShotPatchInputs {
            send_extraction: Some(true),
            ..ShotPatchInputs::default()
        });
        assert_eq!(
            cleared,
            serde_json::json!({ "drink_tds": "", "drink_ey": "" })
        );
    }

    #[test]
    fn a_pulled_detail_carries_its_barista_trimmed_and_blank_as_none() {
        // Final review 06 #1: the pull dropped the barista, so the local shot
        // never had one and an edit in Crema wiped the remote value.
        let w = wire_shot_from_detail("r-1", 1, 2, &serde_json::json!({ "barista": " Ana " }));
        assert_eq!(w.barista.as_deref(), Some("Ana"));
        let blank = wire_shot_from_detail("r-1", 1, 2, &serde_json::json!({ "barista": "  " }));
        assert_eq!(blank.barista, None);
        let absent = wire_shot_from_detail("r-1", 1, 2, &serde_json::json!({}));
        assert_eq!(absent.barista, None);
        // The Beanconqueror variant nests its fields under meta.visualizer.
        let bc = wire_shot_from_detail(
            "bc-1",
            1,
            2,
            &serde_json::json!({ "meta": { "visualizer": { "barista": "Bo" } } }),
        );
        assert_eq!(bc.barista.as_deref(), Some("Bo"));
        // And it rides the JSON bridge the shells call.
        let out = wire_shot_from_detail_json(
            r#"{"summary":{"id":"r-2","clock":1,"updated_at":2},"detail":{"barista":"Ana"}}"#,
        )
        .unwrap();
        let v: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["barista"], "Ana");
    }

    #[test]
    fn an_edit_that_did_not_touch_the_barista_leaves_the_remote_one_alone() {
        // Final review 06 #1: a rating edit carries no barista (None), so the
        // patch has no `barista` key, on either account tier.
        let body = visualizer_shot_patch(&ShotPatchInputs {
            rating: Some(4),
            ..ShotPatchInputs::default()
        });
        assert!(body.get("barista").is_none());
        let free = visualizer_shot_patch_for_account(body, Some(false));
        assert!(free.is_none_or(|b| b.get("barista").is_none()));
    }

    #[test]
    fn shot_patch_json_facade_round_trips() {
        let out = visualizer_shot_patch_json(r#"{"rating":5,"privacy":"private"}"#, Some(true))
            .unwrap()
            .unwrap();
        let v: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["flavor"], 15);
        assert_eq!(v["privacy"], "private");
        // A free (or not-yet-probed) account: `flavor` is premium-only and
        // `privacy` alone is nothing the server applies → skip.
        for tier in [Some(false), None] {
            assert_eq!(
                visualizer_shot_patch_json(r#"{"rating":5,"privacy":"private"}"#, tier).unwrap(),
                None
            );
        }
        let out = visualizer_shot_patch_json(r#"{"rating":5,"grinderModel":"EG-1"}"#, None)
            .unwrap()
            .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&out).unwrap(),
            serde_json::json!({ "grinder_model": "EG-1" })
        );
        assert!(visualizer_shot_patch_json("not json", Some(true)).is_err());
    }

    /// Every field the edit sync can send, premium-only ones included.
    fn full_patch() -> Value {
        visualizer_shot_patch(&ShotPatchInputs {
            rating: Some(4),
            notes: Some("syrupy".to_owned()),
            privacy: Some("unlisted".to_owned()),
            grinder_model: Some("Niche Zero".to_owned()),
            coffee_bag_id: Some("bag-1".to_owned()),
            tag_list: Some(vec!["crema".to_owned()]),
            bean_brand: Some("Sey".to_owned()),
            bean_type: Some("Kenya AA".to_owned()),
            roast_date: Some("2026-06-17".to_owned()),
            roast_level: Some(3.0),
            bean_notes: Some("washed".to_owned()),
            grinder_setting: Some("14".to_owned()),
            grind_rpm: None,
            barista: Some("Ana".to_owned()),
            bean_weight: Some(18.0),
            send_extraction: Some(true),
            tds: Some(9.35),
            extraction_yield: Some(19.84),
        })
    }

    #[test]
    fn premium_account_keeps_the_whole_patch() {
        let body = full_patch();
        assert_eq!(
            visualizer_shot_patch_for_account(body.clone(), Some(true)),
            Some(body)
        );
    }

    #[test]
    fn free_or_unknown_account_drops_the_premium_only_fields() {
        for tier in [Some(false), None] {
            let out = visualizer_shot_patch_for_account(full_patch(), tier).unwrap();
            for key in VISUALIZER_PREMIUM_SHOT_FIELDS {
                assert!(out.get(key).is_none(), "{key} leaked for {tier:?}");
            }
            assert_eq!(
                out,
                serde_json::json!({
                    "bean_brand": "Sey",
                    "bean_type": "Kenya AA",
                    "roast_date": "2026-06-17",
                    "roast_level": "Medium-Light",
                    "bean_notes": "<p>washed</p>",
                    "grinder_setting": "14",
                    "bean_weight": 18.0,
                    "drink_tds": "9.35",
                    "drink_ey": "19.84",
                    "grinder_model": "Niche Zero",
                    "barista": "Ana",
                    "privacy": "unlisted"
                })
            );
        }
    }

    #[test]
    fn a_patch_of_only_premium_fields_is_skipped_for_a_free_account() {
        let only_premium = visualizer_shot_patch(&ShotPatchInputs {
            rating: Some(5),
            notes: Some("juicy".to_owned()),
            tag_list: Some(vec!["x".to_owned()]),
            coffee_bag_id: Some("bag-1".to_owned()),
            privacy: Some("public".to_owned()),
            ..ShotPatchInputs::default()
        });
        assert_eq!(
            visualizer_shot_patch_for_account(only_premium.clone(), Some(false)),
            None
        );
        assert_eq!(
            visualizer_shot_patch_for_account(only_premium.clone(), None),
            None
        );
        assert_eq!(
            visualizer_shot_patch_for_account(only_premium.clone(), Some(true)),
            Some(only_premium)
        );
        // An empty body / a non-object is never sent either.
        assert_eq!(
            visualizer_shot_patch_for_account(serde_json::json!({}), Some(true)),
            None
        );
        assert_eq!(
            visualizer_shot_patch_for_account(Value::Null, Some(true)),
            None
        );
    }

    #[test]
    fn the_field_lists_are_disjoint_and_cover_what_the_builder_emits() {
        for key in VISUALIZER_PREMIUM_SHOT_FIELDS {
            assert!(!VISUALIZER_SHOT_FIELDS.contains(key), "{key} in both lists");
        }
        let Value::Object(map) = full_patch() else {
            panic!("object")
        };
        for key in map.keys() {
            let known = VISUALIZER_SHOT_FIELDS.contains(&key.as_str())
                || VISUALIZER_PREMIUM_SHOT_FIELDS.contains(&key.as_str())
                || key == "privacy";
            assert!(known, "builder emits unclassified key {key}");
        }
    }

    // ── Rich-text notes ─────────────────────────────────────────────────

    #[test]
    fn plain_to_html_matches_visualizer_from_plain_text() {
        // visualizer test/models/rich_text_sanitizer_test.rb
        // "converts plain text into paragraphs and line breaks".
        assert_eq!(
            plain_to_html("First <line>\nSecond line\n\nNext paragraph"),
            "<p>First &lt;line&gt;<br>Second line</p><p>Next paragraph</p>"
        );
        assert_eq!(
            plain_to_html("a & b \"q\" it's"),
            "<p>a &amp; b &quot;q&quot; it&#39;s</p>"
        );
        assert_eq!(plain_to_html(""), "");
        assert_eq!(plain_to_html("  \n \n"), "");
        assert_eq!(
            plain_to_html("a\r\nb\r\n\r\n\r\nc"),
            "<p>a<br>b</p><p>c</p>"
        );
    }

    #[test]
    fn html_to_plain_reads_visualizer_shapes() {
        // Shapes from the visualizer d4ba57d3 tests and RichTextSanitizer.
        assert_eq!(html_to_plain("<p><strong>Sweet</strong></p>"), "Sweet");
        assert_eq!(html_to_plain("<p><em>Floral</em></p>"), "Floral");
        assert_eq!(
            html_to_plain("<p>First &lt;line&gt;<br>Second line</p><p>Next paragraph</p>"),
            "First <line>\nSecond line\n\nNext paragraph"
        );
        // Kramdown (GFM) output for a Markdown list + code block, with its
        // inter-tag newlines and `<br />`.
        let kramdown = "<ul>\n  <li>Chocolate</li>\n  <li>Floral</li>\n</ul>\n\n<p>line one<br />\nline two</p>\n<pre data-language=\"ruby\"><code class=\"language-ruby\">puts :coffee\nputs :tea\n</code></pre>\n";
        assert_eq!(
            html_to_plain(kramdown),
            "- Chocolate\n- Floral\n\nline one\nline two\n\nputs :coffee\nputs :tea"
        );
        assert_eq!(
            html_to_plain("<ol><li>one</li><li>two</li></ol>"),
            "1. one\n2. two"
        );
        // Links keep their text; attributes with `>` inside quotes are skipped.
        assert_eq!(
            html_to_plain(
                r#"<p>See <a href="https://x.y/?a>b" title='t'>this</a> &amp; that&nbsp;now</p>"#
            ),
            "See this & that now"
        );
        // Numeric + typographic entities.
        assert_eq!(
            html_to_plain("<p>93&#176;C &#x2014; caf&eacute; &hellip;</p>"),
            "93°C — caf&eacute; …"
        );
        // Script / style content and comments are dropped.
        assert_eq!(
            html_to_plain("<p>ok<script>alert(1)</script><!-- c --></p>"),
            "ok"
        );
        // Trix-style div wrapper + empty paragraphs collapse.
        assert_eq!(
            html_to_plain(
                "<div class=\"trix-content\"><div>a</div><div><br></div><div>b</div></div>"
            ),
            "a\n\nb"
        );
    }

    #[test]
    fn html_to_plain_passes_old_plain_text_through() {
        // Pre-d4ba57d3 / cached / Beanconqueror-format replies are plain.
        assert_eq!(html_to_plain("tasty"), "tasty");
        assert_eq!(
            html_to_plain("  line 1\nline 2\n\npara  "),
            "line 1\nline 2\n\npara"
        );
        assert_eq!(
            html_to_plain("ratio 1:2 <3 and x<y"),
            "ratio 1:2 <3 and x<y"
        );
        assert_eq!(html_to_plain("AT&T fine"), "AT&T fine");
        // Visualizer returns tagless-but-escaped text for a note PATCHed bare.
        assert_eq!(html_to_plain("a &amp; b"), "a & b");
        assert_eq!(html_to_plain(""), "");
    }

    #[test]
    fn notes_round_trip_plain_html_plain() {
        for plain in [
            "tasty",
            "First <line>\nSecond line\n\nNext paragraph",
            "a & b \"q\" it's <b>not bold</b>",
            "line\n  indented next",
            "- not a list\n1. still text",
            "93°C, 1:2.2 — café",
            "x\n\ny\n\nz",
        ] {
            let html = plain_to_html(plain);
            let back = html_to_plain(&html);
            assert_eq!(back, plain, "html was {html}");
            // And stable from there on.
            assert_eq!(plain_to_html(&back), html);
        }
        // Un-normalised input lands on its normal form and stays there.
        let once = html_to_plain(&plain_to_html("a\r\n\r\n\r\n\r\nb  \n"));
        assert_eq!(once, "a\n\nb");
        assert_eq!(html_to_plain(&plain_to_html(&once)), once);
    }

    #[test]
    fn pull_converts_html_notes_to_plain() {
        let detail = serde_json::json!({
            "private_notes": "<p>Sweet<br>syrupy</p><p>long finish</p>",
            "bean_notes": "<p><strong>Chocolate</strong> &amp; cherry</p>",
            "bean_brand": "Onyx"
        });
        let w = wire_shot_from_detail("v1", 1, 2, &detail);
        assert_eq!(w.notes.as_deref(), Some("Sweet\nsyrupy\n\nlong finish"));
        assert_eq!(
            w.bean.and_then(|b| b.bean_notes).as_deref(),
            Some("Chocolate & cherry")
        );
    }

    #[test]
    fn push_sends_html_notes() {
        let body = visualizer_shot_patch(&ShotPatchInputs {
            notes: Some("Sweet\n\nlong & clean".to_owned()),
            bean_notes: Some("washed <natural>".to_owned()),
            ..ShotPatchInputs::default()
        });
        assert_eq!(body["private_notes"], "<p>Sweet</p><p>long &amp; clean</p>");
        assert_eq!(body["bean_notes"], "<p>washed &lt;natural&gt;</p>");
    }

    #[test]
    fn bag_notes_round_trip_as_html() {
        let mut bean = round_trip_bean();
        bean.notes = "Floral\nbright\n\nbuy again".to_owned();
        let wire = bean_to_wire(&bean, None);
        assert_eq!(
            wire.notes.as_deref(),
            Some("<p>Floral<br>bright</p><p>buy again</p>")
        );
        let back = bean_from_wire(&wire, None, "bean:fallback", 1);
        assert_eq!(back.notes, bean.notes);
        // A bag still holding pre-d4ba57d3 plain notes reads unchanged.
        let mut old = wire.clone();
        old.notes = Some("plain old".to_owned());
        assert_eq!(
            bean_from_wire(&old, None, "bean:fallback", 1).notes,
            "plain old"
        );
    }

    #[test]
    fn tag_clear_reaches_remote() {
        let cleared = ShotPatchInputs {
            tag_list: Some(vec![]),
            ..ShotPatchInputs::default()
        };
        assert_eq!(
            visualizer_shot_patch(&cleared)["tag_list"],
            serde_json::json!([])
        );
        let untouched = ShotPatchInputs {
            rating: Some(4),
            ..ShotPatchInputs::default()
        };
        assert!(
            visualizer_shot_patch(&untouched).get("tag_list").is_none(),
            "a rating edit sends no tags"
        );
    }
}
