//! Import legacy de1app shot history into Crema [`StoredShot`]s.
//!
//! Reads two source formats users may export from the legacy de1app:
//!
//! - **Legacy TCL** (`.shot`) — the original de1app `history/` files,
//!   Tcl-dict format. Top-level keys are scalar values or parallel
//!   time-series arrays (`espresso_elapsed`, `espresso_pressure`,
//!   `espresso_flow`, …), with a nested `settings {…}` dict holding
//!   the barista metadata (bean / grinder / yield / TDS / EY / notes /
//!   rating).
//!
//! - **Modern v2 JSON** (`.shot.json`) — the v2 schema the de1app added
//!   when it grew structured profile metadata: a top-level document
//!   with `version`, `clock`, `elapsed`, `pressure`, `flow`,
//!   `temperature`, `totals`, `profile`, `meta`, and `app` keys. The
//!   `profile` block is the community v2 profile contract (matches
//!   `import_v2_json`).
//!
//! Both produce a [`StoredShot`] with `format_version =
//! STORED_SHOT_FORMAT_VERSION` so imports drop straight into Crema's
//! history store with no follow-up migration.
//!
//! Verified against reaprime's `lib/src/import/parsers/tcl_shot_parser.dart`
//! and `shot_v2_json_parser.dart`. Crema's importer maps the same
//! legacy keys to the same destinations; differences are documented
//! inline.

use std::time::Duration;

use serde::Deserialize;

use crate::error::ImportError;
use crate::history::{STORED_SHOT_FORMAT_VERSION, ShotMetadata, StoredShot};
use crate::profile::{BeverageType, Profile};
use crate::profile_import::TclDict;
use crate::shot::{ShotRecord, TimedSample};
use de1_protocol::ShotSample;

/// Import a legacy de1app `.shot` (Tcl-dict) history file.
///
/// # Errors
///
/// - [`ImportError::Tcl`] if the source is malformed.
/// - [`ImportError::MissingField`] if a required scalar (`clock`) is
///   absent.
/// - [`ImportError::Json`] never (path is pure Tcl).
pub fn import_legacy_tcl_shot(content: &str) -> Result<StoredShot, ImportError> {
    // de1app ends every `.shot` with `profile {…}`: the shot's whole v2
    // profile as JSON. Cut it out before the Tcl pass, since a brace inside a
    // JSON string is not balanced as Tcl (decaid 223a3512).
    let (tcl_source, profile_json) = split_profile_block(content);
    let dict = TclDict::parse(&tcl_source)?;

    // `clock` is Unix epoch seconds. The legacy app writes it as the
    // first field on every `.shot` file (de1plus/persistence.tcl).
    let clock_s: u64 = dict
        .get("clock")
        .ok_or(ImportError::MissingField("clock"))?
        .trim()
        .parse()
        .map_err(|_| ImportError::Tcl("`clock` is not an integer".into()))?;
    let recorded_at = clock_s.saturating_mul(1000);

    // Parallel time-series arrays, one value per sample. The sample count is
    // the shortest series that is present (see `sample_count`).
    let elapsed = parse_tcl_double_list(dict.get("espresso_elapsed"));
    let pressure = parse_tcl_double_list(dict.get("espresso_pressure"));
    let flow = parse_tcl_double_list(dict.get("espresso_flow"));
    let temp_basket = parse_tcl_double_list(dict.get("espresso_temperature_basket"));
    let temp_mix = parse_tcl_double_list(dict.get("espresso_temperature_mix"));
    let temp_goal = parse_tcl_double_list(dict.get("espresso_temperature_goal"));
    let pressure_goal = parse_tcl_double_list(dict.get("espresso_pressure_goal"));
    let flow_goal = parse_tcl_double_list(dict.get("espresso_flow_goal"));
    // de1app records no frame number, only `espresso_state_change`, whose
    // sign it flips at each frame change.
    let state_change = parse_tcl_double_list(dict.get("espresso_state_change"));
    // The legacy TCL log carries the scale-derived channels alongside
    // the DE1 ones — Crema imports them so the chart can read the
    // weight-based resistance for legacy shots too.
    let scale_weight = parse_tcl_double_list(dict.get("espresso_weight"));
    let scale_flow_weight = parse_tcl_double_list(dict.get("espresso_flow_weight"));
    let dispensed = parse_tcl_double_list(dict.get("espresso_water_dispensed"));

    let count = sample_count(
        &elapsed,
        &[
            &pressure,
            &flow,
            &temp_basket,
            &temp_mix,
            &temp_goal,
            &pressure_goal,
            &flow_goal,
        ],
    );

    let samples = build_samples(
        count,
        &elapsed,
        &pressure,
        &flow,
        &temp_basket,
        &temp_mix,
        &temp_goal,
        &pressure_goal,
        &flow_goal,
        &frames_from_state_change(&state_change, count),
        &scale_weight,
        &scale_flow_weight,
        &dispensed,
    );

    let duration = samples.last().map_or(Duration::ZERO, |t| t.elapsed);

    // The nested `settings {...}` dict.
    let settings = dict
        .get("settings")
        .map(TclDict::parse)
        .transpose()?
        .unwrap_or_else(|| TclDict::parse("").expect("empty TclDict parses"));

    let metadata = tcl_metadata(&settings);
    let profile = profile_json
        .and_then(embedded_tcl_profile)
        .or_else(|| tcl_profile(&settings, &metadata));

    // `clock` is the shot START; `completed_at` is the end — walk forward
    // by the recorded duration (the inverse of the exporter's walk back).
    let completed_at =
        recorded_at.saturating_add(u64::try_from(duration.as_millis()).unwrap_or(u64::MAX));
    let mut stored = StoredShot::new(completed_at, ShotRecord { duration, samples });
    stored.metadata = metadata;
    if let Some(profile) = profile {
        stored = stored.with_profile(profile);
    }
    stored.format_version = STORED_SHOT_FORMAT_VERSION;
    // "480 700rpm" (decision 6's Visualizer text) is a grind and a speed.
    crate::shot_grinder::take_rpm_from_grind(&mut stored);
    Ok(stored)
}

/// Import a modern de1app `.shot.json` (v2) history file. The v2 schema
/// nests a community v2 profile under `profile`; the rest is parallel
/// time-series + structured metadata blocks.
///
/// # Errors
///
/// - [`ImportError::Json`] if the source is not valid JSON or shape.
pub fn import_v2_json_shot(content: &str) -> Result<StoredShot, ImportError> {
    let raw: V2ShotJson =
        serde_json::from_str(content).map_err(|e| ImportError::Json(e.to_string()))?;

    let recorded_at = raw.clock.saturating_mul(1000);

    let count = sample_count(
        &raw.elapsed,
        &[
            &raw.pressure.pressure,
            &raw.flow.flow,
            &raw.temperature.basket,
            &raw.temperature.mix,
            &raw.temperature.goal,
            &raw.pressure.goal,
            &raw.flow.goal,
        ],
    );

    let samples = build_samples(
        count,
        &raw.elapsed,
        &raw.pressure.pressure,
        &raw.flow.flow,
        &raw.temperature.basket,
        &raw.temperature.mix,
        &raw.temperature.goal,
        &raw.pressure.goal,
        &raw.flow.goal,
        &frames_from_state_change(&raw.state_change, count),
        // v2 puts the scale-derived channels under `totals.weight` and
        // `flow.by_weight`; `totals.water_dispensed` carries the pump
        // volume integral. All three are sample-aligned to `elapsed`.
        &raw.totals.weight,
        &raw.flow.by_weight,
        &raw.totals.water_dispensed,
    );
    // Prefer the explicit `meta.time` flow-window duration (what the
    // exporter writes); fall back to the last sample's elapsed for
    // documents that omit it, or whose value is not a plausible shot time
    // (NaN, infinite, non-positive, or over a day). Clamping a garbage value
    // instead invented a 24 h shot ending a day after it started (final
    // cohort review 2026-10-28, 01 P3-2).
    let duration = raw
        .meta
        .time
        .filter(|t| t.is_finite() && *t > 0.0 && *t <= crate::duration::MAX_IMPORTED_SHOT_TIME_S)
        .map(duration_from_seconds)
        .unwrap_or_else(|| samples.last().map_or(Duration::ZERO, |t| t.elapsed));

    let metadata = v2_metadata(&raw);
    let profile = v2_profile(&raw);

    // `clock` is the shot START; `completed_at` is the end — walk forward
    // by the recorded duration (the inverse of the exporter's walk back).
    let completed_at =
        recorded_at.saturating_add(u64::try_from(duration.as_millis()).unwrap_or(u64::MAX));
    let mut stored = StoredShot::new(completed_at, ShotRecord { duration, samples });
    stored.metadata = metadata;
    if let Some(profile) = profile {
        stored = stored.with_profile(profile);
    }
    // Crema Brew Log extension keys, when the document carries them.
    if let Some(app) = &raw.app {
        if let Some(method) = &app.data.settings.crema_brew_method {
            stored.brew_method = crate::brew::normalize_brew_method(method);
        }
        stored.metadata.water_g = app.data.settings.crema_water_g.filter(|w| *w > 0.0);
        // de1app's person fields, which Crema's exporter also writes.
        stored.metadata.barista = settings_name(app.data.settings.my_name.as_ref());
        stored.metadata.drinker = settings_name(app.data.settings.drinker_name.as_ref());
    }
    stored.format_version = STORED_SHOT_FORMAT_VERSION;
    // "480 700rpm" (decision 6's Visualizer text) is a grind and a speed.
    crate::shot_grinder::take_rpm_from_grind(&mut stored);
    Ok(stored)
}

// ---------------------------------------------------------------------------
// Internal helpers
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn build_samples(
    count: usize,
    elapsed: &[f32],
    pressure: &[f32],
    flow: &[f32],
    temp_basket: &[f32],
    temp_mix: &[f32],
    temp_goal: &[f32],
    pressure_goal: &[f32],
    flow_goal: &[f32],
    frame_no: &[u8],
    scale_weight: &[f32],
    scale_flow_weight: &[f32],
    dispensed: &[f32],
) -> Vec<TimedSample> {
    // `count` never exceeds `elapsed`; any other machine series may be
    // absent, and reads as 0 (see `sample_count`).
    let at = |series: &[f32], i: usize| series.get(i).copied().unwrap_or(0.0);
    let mut out = Vec::with_capacity(count);
    for (i, &elapsed_s) in elapsed.iter().take(count).enumerate() {
        let elapsed_dur = duration_from_seconds(elapsed_s);
        let (pressure_i, flow_i) = (at(pressure, i), at(flow, i));
        // Build a ShotSample mirroring what the BLE decoder would have
        // produced live. The DE1 protocol fields the legacy app doesn't
        // record (sample_time, group_pressure_set_low, set_mix_temp /
        // set_head_temp split) are reconstructed from the available
        // goal/target series; absent fields default to 0.
        let sample = ShotSample {
            // `sample_time` is the DE1's BLE-side half-cycle counter; the
            // legacy log doesn't preserve it. Synthesize a monotonic value
            // from the sample index so downstream timing logic doesn't
            // divide by zero.
            sample_time: u16::try_from(i).unwrap_or(u16::MAX),
            group_pressure: pressure_i,
            group_flow: flow_i,
            head_temp: at(temp_basket, i),
            mix_temp: at(temp_mix, i),
            // The legacy log records a single `temperature_goal` series
            // (no separate mix / head split). Fan it out to both target
            // fields so consumers that read either get a value.
            set_head_temp: at(temp_goal, i),
            set_mix_temp: at(temp_goal, i),
            set_group_pressure: at(pressure_goal, i),
            set_group_flow: at(flow_goal, i),
            frame_number: frame_no.get(i).copied().unwrap_or(0),
            steam_temp: 0.0,
        };
        // Overlay channels — each `Some(value)` only when the source
        // array carried this index, so a file that omits the channel
        // (legacy `.shot` without a scale paired, pre-PR v2 export)
        // imports with `None` rather than a misleading `Some(0.0)`.
        let scale_weight_i = scale_weight.get(i).copied();
        let scale_flow_weight_i = scale_flow_weight.get(i).copied();
        // The one conversion point for BOTH import paths (legacy de1app
        // `.shot` Tcl and v2 JSON both funnel their series through here):
        // the wire channel is 0.1x real ml, so a de1app shot read raw
        // would land at a tenth of its true volume. See
        // `WATER_DISPENSED_WIRE_SCALE` (geota/crema#48).
        let dispensed_i = dispensed
            .get(i)
            .copied()
            .map(crate::shot::water_dispensed_from_wire);
        // Re-derive the resistance signals at import time so the chart
        // can render legacy shots through the same auto-switch path
        // live captures use. Same `P / F²` shape + sub-floor guard the
        // live `Event::Telemetry` path runs (see `de1_app::puck_resistance`
        // / `puck_resistance_weight`); kept inline to avoid de1-domain
        // depending back on de1-app.
        let resistance = derive_resistance(pressure_i, flow_i);
        let resistance_weight =
            scale_flow_weight_i.and_then(|wf| derive_resistance(pressure_i, wf));
        out.push(TimedSample {
            elapsed: elapsed_dur,
            sample,
            scale_weight: scale_weight_i,
            scale_flow_weight: scale_flow_weight_i,
            dispensed_volume: dispensed_i,
            resistance,
            resistance_weight,
        });
    }
    out
}

/// Sub-floor flow guard for the import-side resistance derivation —
/// matches the live core's `RESISTANCE_FLOW_FLOOR_ML_PER_S` (also reused
/// as the g/s floor since both magnitudes coincide at espresso flow
/// rates).
const RESISTANCE_FLOW_FLOOR: f32 = 0.1;

/// `P / F²` with the near-zero-flow guard and non-finite check both
/// resistance signals share. Inline copy of `de1_app::puck_resistance`
/// / `puck_resistance_weight` — kept here so `de1-domain` (which the
/// importer lives in) doesn't depend back on `de1-app`.
fn derive_resistance(pressure: f32, flow: f32) -> Option<f32> {
    if !pressure.is_finite() || !flow.is_finite() {
        return None;
    }
    if flow < RESISTANCE_FLOW_FLOOR {
        return None;
    }
    let r = pressure / (flow * flow);
    if r.is_finite() { Some(r) } else { None }
}

fn duration_from_seconds(s: f32) -> Duration {
    // Total over hostile input (review #31; cohort review 2026-10-25 01
    // P1-1): `from_secs_f32` PANICS on a non-finite value and on any finite
    // value above ~1.8e19 s, and both import paths accept such tokens from
    // f32::from_str — one corrupt .shot file must not abort the whole import
    // (wasm trap / FFI panic). NaN, infinities and negatives coerce to zero;
    // a huge finite time clamps to one day.
    crate::duration::secs_clamped(s, crate::duration::MAX_IMPORTED_SHOT_TIME_S)
}

/// How many samples a shot has: the length of `elapsed`, cut to the
/// shortest of the other machine series that is present. An absent or empty
/// series (another app's v2 file with no `flow.goal`, say) is skipped and its
/// values read as 0, rather than emptying the shot. The scale series never
/// bound the count: a scale that connected late leaves them short. Port of
/// decaid 223a3512 (`tcl_shot_parser.dart`, `where((l) => l.isNotEmpty)`).
fn sample_count(elapsed: &[f32], machine: &[&[f32]]) -> usize {
    machine
        .iter()
        .filter(|series| !series.is_empty())
        .map(|series| series.len())
        .fold(elapsed.len(), usize::min)
}

/// Profile frame per sample from a `state_change` series, or none when the
/// series does not cover all `count` samples. A partial series is not used
/// at all, so frame numbers never jump back where it runs out (decaid
/// 223a3512); those samples keep frame 0. Two writers:
///
/// - Crema (and decaid ≥ 8427fb07) write the profile frame + 1, so a series
///   that is entirely whole numbers in `1..=256` reads as those frames.
/// - de1app writes ±10000000 (`gui.tcl` `_state_change_chart_value`) and
///   flips the sign at each frame change the DE1 reports, with 0 before the
///   first. Each sign change is one frame on. A frame the machine skips
///   counts as one change, so later frames read low by the number skipped;
///   neither de1app format records the frame itself. Port of decaid
///   bdff4c3f (`state_change_frames.dart`).
///
/// Anything else (an older 0-based crema export, absent) has no sign change
/// and so reads as frame 0 throughout, as before.
fn frames_from_state_change(markers: &[f32], count: usize) -> Vec<u8> {
    let Some(markers) = markers.get(..count) else {
        return Vec::new();
    };
    let is_marker = |m: &f32| m.fract() == 0.0 && (1.0..=256.0).contains(m);
    if markers.iter().all(is_marker) {
        return markers
            .iter()
            .map(|m| frame_number_from_f32(m - 1.0))
            .collect();
    }
    let mut frame = 0u8;
    let mut previous_positive = None;
    markers
        .iter()
        .map(|m| {
            if *m != 0.0 && !m.is_nan() {
                let positive = *m > 0.0;
                if previous_positive.is_some_and(|p| p != positive) {
                    frame = frame.saturating_add(1);
                }
                previous_positive = Some(positive);
            }
            frame
        })
        .collect()
}

/// Round + clamp a recorded frame-index float into the byte range the
/// DE1's `frame_number` field uses. Legacy logs store the index as a
/// float (the recorded sample's frame at that elapsed time), so the
/// import path has to coerce — clamp explicit so the cast is
/// proof-carrying for clippy.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn frame_number_from_f32(f: f32) -> u8 {
    f.round().clamp(0.0, 255.0) as u8
}

/// Split a de1app `.shot` into its Tcl part and the JSON text of its
/// top-level `profile {…}` block, if it has one. The block starts at a line
/// beginning `profile {`; its end is found by counting braces outside JSON
/// strings, so a brace in a profile's notes cannot end it early. Port of
/// decaid 3b5b4d46 / 223a3512 (`tcl_shot_parser.dart` `_profileBlock`). With
/// no block, or one that never closes, the content is returned whole.
fn split_profile_block(content: &str) -> (std::borrow::Cow<'_, str>, Option<&str>) {
    const OPENING: &str = "profile {";
    let start = content
        .match_indices(OPENING)
        .map(|(i, _)| i)
        .find(|&i| i == 0 || content.as_bytes()[i - 1] == b'\n');
    let Some(start) = start else {
        return (content.into(), None);
    };
    let json_start = start + OPENING.len() - 1;
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    // Every byte this matches is ASCII, so the slice ends on a char boundary.
    for (offset, byte) in content.as_bytes()[json_start..].iter().enumerate() {
        if in_string {
            match byte {
                _ if escaped => escaped = false,
                b'\\' => escaped = true,
                b'"' => in_string = false,
                _ => {}
            }
            continue;
        }
        match byte {
            b'"' => in_string = true,
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    let end = json_start + offset + 1;
                    let tcl = format!("{}{}", &content[..start], &content[end..]);
                    return (tcl.into(), Some(&content[json_start..end]));
                }
            }
            _ => {}
        }
    }
    (content.into(), None)
}

/// The profile a de1app `.shot` embeds, decoded as a recorded v2 profile.
/// `None` when it does not decode or has no steps, so the caller falls back
/// to the stepless profile from `settings.profile_title`.
fn embedded_tcl_profile(json: &str) -> Option<Profile> {
    crate::profile_import::import_v2_json_embedded(json)
        .ok()
        .filter(|p| !p.steps.is_empty())
}

/// A dose, yield, TDS or EY as recorded, or `None` for de1app's `0`, which
/// it writes when the value was never entered (decaid 223a3512, merge design
/// "0 is empty"). A negative or NaN value means nothing either.
fn entered(value: Option<f32>) -> Option<f32> {
    value.filter(|v| *v > 0.0)
}

/// Parse a Tcl-list string like `"0.0 0.25 0.5"` into a `Vec<f32>`.
fn parse_tcl_double_list(raw: Option<&str>) -> Vec<f32> {
    let Some(s) = raw else { return Vec::new() };
    s.split_whitespace()
        .filter_map(|tok| tok.parse::<f32>().ok())
        .collect()
}

/// Build a [`ShotMetadata`] from the legacy `settings {…}` block.
fn tcl_metadata(settings: &TclDict) -> ShotMetadata {
    let dose = entered(settings.get_f32("grinder_dose_weight"));
    let yield_out = entered(settings.get_f32("drink_weight"));
    let tds = entered(settings.get_f32("drink_tds"));
    let extraction_yield = entered(settings.get_f32("drink_ey"));
    let enjoyment = settings.get_f32("espresso_enjoyment");
    let rating = enjoyment.and_then(enjoyment_to_rating);
    let notes = settings
        .get("espresso_notes")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let grinder_setting = settings
        .get("grinder_setting")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let beans = combine_bean_label(settings.get("bean_brand"), settings.get("bean_type"));
    let name = |key: &str| {
        settings
            .get(key)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };

    ShotMetadata {
        yield_mode: None,
        target_ratio: None,
        dose_source: None,
        dose_weighed: None,
        dose,
        yield_out,
        beans,
        grinder_setting,
        notes,
        next_plan: None,
        rating,
        tds,
        extraction_yield,
        water_g: None,
        barista: name("my_name"),
        drinker: name("drinker_name"),
    }
}

/// Build a stepless [`Profile`] from the legacy `settings.profile_title`,
/// or `None` if the title is empty / missing. The fallback for a `.shot`
/// whose embedded profile is absent or unreadable.
fn tcl_profile(settings: &TclDict, metadata: &ShotMetadata) -> Option<Profile> {
    let title = settings.get("profile_title").map(str::trim)?;
    if title.is_empty() {
        return None;
    }
    Some(Profile {
        yield_mode: crate::yield_target::YieldMode::Grams,
        target_ratio: 0.0,
        // A profile reconstructed from a legacy shot record carries no
        // stable ID (the legacy `.shot` format has no profile-id field);
        // the shell mints one if/when it persists the recovered profile.
        id: String::new(),
        title: title.to_string(),
        notes: String::new(),
        steps: Vec::new(),
        preinfuse_step_count: 0,
        minimum_pressure: 0.0,
        maximum_flow: 0.0,
        max_total_volume_ml: 0,
        target_weight: metadata.yield_out.unwrap_or(0.0),
        dose: metadata.dose.unwrap_or(0.0),
        author: String::new(),
        beverage_type: BeverageType::Espresso,
        tank_temperature: 0.0,
        version: "2".to_string(),
    })
}

/// Map the legacy 0-100 `espresso_enjoyment` slider to Crema's
/// 1-5 star rating. The conversion is the same the legacy app used in
/// its history rollup (`history.tcl`): 0 → 1, 100 → 5, linear in
/// between, rounded.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn enjoyment_to_rating(enj: f32) -> Option<u8> {
    // de1app's enjoyment slider defaults to 0 = never rated — importing
    // that as a fabricated 1-star polluted the rating rollup (review #31).
    // Only a positive enjoyment carries an actual opinion.
    if enj.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater) {
        return None;
    }
    let scaled = (enj.clamp(0.0, 100.0) / 25.0).round() as u8;
    Some(scaled.saturating_add(1).clamp(1, 5))
}

/// Concatenate `bean_brand` + `bean_type` into a single human label.
fn combine_bean_label(brand: Option<&str>, kind: Option<&str>) -> Option<String> {
    let brand = brand.map(str::trim).filter(|s| !s.is_empty());
    let kind = kind.map(str::trim).filter(|s| !s.is_empty());
    match (brand, kind) {
        (Some(b), Some(k)) => Some(format!("{b} · {k}")),
        (Some(b), None) => Some(b.to_string()),
        (None, Some(k)) => Some(k.to_string()),
        (None, None) => None,
    }
}

// ---------------------------------------------------------------------------
// v2 JSON shape (deserialize-only)
// ---------------------------------------------------------------------------

// The v2 shot's scalars + telemetry arrays come from de1app's `huddle jsondump`,
// which quotes every number (`"clock":"0"`, `"elapsed":["0.0",...]`); the
// community/visualizer `.shot.json` uses real numbers. The shared `crate::coerce`
// helpers accept either. (The embedded `profile` is already lenient — its
// numerics go through `profile_import`'s `Scalar`.)
use crate::coerce::{de_opt_f32, de_u64, de_vec_f32};

#[derive(Deserialize)]
struct V2ShotJson {
    /// Unix epoch seconds.
    #[serde(deserialize_with = "de_u64")]
    clock: u64,
    #[serde(default, deserialize_with = "de_vec_f32")]
    elapsed: Vec<f32>,
    #[serde(default)]
    pressure: V2Pressure,
    #[serde(default)]
    flow: V2Flow,
    #[serde(default)]
    temperature: V2Temperature,
    /// Scale weight series + pump-dispensed-volume series, both
    /// sample-aligned to `elapsed`. Pre-PR exports emitted these as
    /// zeros placeholders; post-PR they carry real values when a
    /// scale was paired / a DE1 was streaming.
    #[serde(default)]
    totals: V2Totals,
    /// Per-sample stage markers. Crema (and decaid ≥ 8427fb07) write the
    /// profile frame + 1; other apps write their own markers (de1app
    /// toggles ±10000000). See [`frames_from_state_change`].
    #[serde(default, deserialize_with = "de_vec_f32")]
    state_change: Vec<f32>,
    #[serde(default)]
    profile: Option<serde_json::Value>,
    #[serde(default)]
    meta: V2Meta,
    /// The exporting app's own block. Crema stashes its Brew Log
    /// extension keys under `app.data.settings` (`crema_brew_method`,
    /// `crema_water_g`) so a crema → v2 → crema round-trip keeps a
    /// logged V60 a V60. Foreign exports simply omit them.
    #[serde(default)]
    app: Option<V2App>,
}

#[derive(Deserialize, Default)]
struct V2App {
    #[serde(default)]
    data: V2AppData,
}

#[derive(Deserialize, Default)]
struct V2AppData {
    #[serde(default)]
    settings: V2AppSettings,
}

#[derive(Deserialize, Default)]
struct V2AppSettings {
    #[serde(default)]
    crema_brew_method: Option<String>,
    #[serde(default)]
    crema_water_g: Option<f32>,
    /// de1app's barista name (Visualizer reads it as `barista`).
    #[serde(default)]
    my_name: Option<serde_json::Value>,
    /// de1app's drinker name.
    #[serde(default)]
    drinker_name: Option<serde_json::Value>,
}

/// A de1app settings name value as a trimmed, non-empty string. Numbers are
/// stringified; anything else is ignored rather than failing the import.
fn settings_name(v: Option<&serde_json::Value>) -> Option<String> {
    let s = match v? {
        serde_json::Value::String(s) => s.trim().to_owned(),
        serde_json::Value::Number(n) => n.to_string(),
        _ => return None,
    };
    (!s.is_empty()).then_some(s)
}

#[derive(Deserialize, Default)]
struct V2Pressure {
    #[serde(default, deserialize_with = "de_vec_f32")]
    pressure: Vec<f32>,
    #[serde(default, deserialize_with = "de_vec_f32")]
    goal: Vec<f32>,
}

#[derive(Deserialize, Default)]
struct V2Flow {
    #[serde(default, deserialize_with = "de_vec_f32")]
    flow: Vec<f32>,
    #[serde(default, deserialize_with = "de_vec_f32")]
    goal: Vec<f32>,
    /// Scale-derived flow rate, sample-aligned to `elapsed`. Empty when
    /// the source export had no scale paired (or pre-PR placeholder
    /// zeros — same shape, just no useful values).
    #[serde(default, deserialize_with = "de_vec_f32")]
    by_weight: Vec<f32>,
}

#[derive(Deserialize, Default)]
struct V2Totals {
    /// Cumulative scale weight, grams.
    #[serde(default, deserialize_with = "de_vec_f32")]
    weight: Vec<f32>,
    /// Cumulative pump-dispensed water, at the ecosystem's 0.1x wire
    /// scale — NOT millilitres. See `WATER_DISPENSED_WIRE_SCALE`.
    #[serde(default, deserialize_with = "de_vec_f32")]
    water_dispensed: Vec<f32>,
}

#[derive(Deserialize, Default)]
struct V2Temperature {
    #[serde(default, deserialize_with = "de_vec_f32")]
    basket: Vec<f32>,
    #[serde(default, deserialize_with = "de_vec_f32")]
    mix: Vec<f32>,
    #[serde(default, deserialize_with = "de_vec_f32")]
    goal: Vec<f32>,
}

#[derive(Deserialize, Default)]
struct V2Meta {
    #[serde(default)]
    bean: Option<V2Bean>,
    #[serde(default)]
    shot: Option<V2Shot>,
    #[serde(default)]
    grinder: Option<V2Grinder>,
    /// `in` is a reserved word in Rust — rename for serde so the field
    /// can still be named `in` on the wire (= dose grams).
    #[serde(default, rename = "in", deserialize_with = "de_opt_f32")]
    dose_in: Option<f32>,
    #[serde(default, deserialize_with = "de_opt_f32")]
    out: Option<f32>,
    /// The recorded flow-window duration, seconds. Preferred over the
    /// last sample's elapsed when present — a recording that carries
    /// post-flow samples (or none) would otherwise skew the duration
    /// and therefore the `clock`→`completed_at` walk-forward.
    #[serde(default, deserialize_with = "de_opt_f32")]
    time: Option<f32>,
}

#[derive(Deserialize)]
struct V2Bean {
    #[serde(default)]
    brand: Option<String>,
    #[serde(default, rename = "type")]
    kind: Option<String>,
}

#[derive(Deserialize)]
struct V2Shot {
    #[serde(default, deserialize_with = "de_opt_f32")]
    enjoyment: Option<f32>,
    #[serde(default)]
    notes: Option<String>,
    #[serde(default, deserialize_with = "de_opt_f32")]
    tds: Option<f32>,
    #[serde(default, deserialize_with = "de_opt_f32")]
    ey: Option<f32>,
}

#[derive(Deserialize)]
struct V2Grinder {
    #[serde(default)]
    setting: Option<String>,
}

fn v2_metadata(raw: &V2ShotJson) -> ShotMetadata {
    let bean_label = match &raw.meta.bean {
        Some(b) => combine_bean_label(b.brand.as_deref(), b.kind.as_deref()),
        None => None,
    };
    let dose = entered(raw.meta.dose_in);
    let yield_out = entered(raw.meta.out);
    let grinder_setting = raw
        .meta
        .grinder
        .as_ref()
        .and_then(|g| g.setting.as_ref())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let (rating, tds, extraction_yield, notes) = match &raw.meta.shot {
        Some(s) => (
            s.enjoyment.and_then(enjoyment_to_rating),
            entered(s.tds),
            entered(s.ey),
            s.notes.clone().filter(|s| !s.trim().is_empty()),
        ),
        None => (None, None, None, None),
    };
    ShotMetadata {
        yield_mode: None,
        target_ratio: None,
        dose_source: None,
        dose_weighed: None,
        dose,
        yield_out,
        beans: bean_label,
        grinder_setting,
        notes,
        next_plan: None,
        rating,
        tds,
        extraction_yield,
        water_g: None,
        barista: None,
        drinker: None,
    }
}

/// Re-decode the embedded profile when one is present
/// ([`import_v2_json_embedded`](crate::profile_import::import_v2_json_embedded):
/// a recipe of up to 32 steps stays readable even though the DE1 runs at most
/// 20). Returns `None` if the profile block is absent or malformed — a v2
/// shot without a profile is still a valid history entry, the shot's
/// telemetry stands on its own.
fn v2_profile(raw: &V2ShotJson) -> Option<Profile> {
    let value = raw.profile.as_ref()?;
    let json = value.to_string();
    crate::profile_import::import_v2_json_embedded(&json).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_change_markers_read_back_as_frames() {
        // Crema / decaid 1-based markers → frame indices.
        assert_eq!(frames_from_state_change(&[1.0, 1.0, 3.0], 3), [0, 0, 2]);
        // A 0 means an older 0-based export: no sign change, so frame 0.
        assert_eq!(frames_from_state_change(&[0.0, 0.0, 2.0], 3), [0, 0, 0]);
        assert_eq!(frames_from_state_change(&[1.5], 1), [0]);
        assert!(frames_from_state_change(&[], 0).is_empty());
    }

    /// de1app's ±10000000 series: 0 before the first frame, then one frame
    /// on at each sign change (decaid `state_change_frames_test.dart`).
    #[test]
    fn de1app_state_change_sign_flips_read_as_frames() {
        const UP: f32 = 10_000_000.0;
        let series = [0.0, UP, UP, UP, -UP, -UP, -UP, UP, UP];
        assert_eq!(
            frames_from_state_change(&series, 9),
            [0, 0, 0, 0, 1, 1, 1, 2, 2]
        );
        // The writer's sign at the start does not matter.
        assert_eq!(frames_from_state_change(&[-UP, UP, -UP], 3), [0, 1, 2]);
        // A series longer than the samples is cut to them.
        assert_eq!(frames_from_state_change(&[UP, -UP, UP], 2), [0, 1]);
        // A series that does not cover every sample is not used at all, so
        // the frame never falls back to 0 part-way through.
        assert!(frames_from_state_change(&[UP, -UP, UP], 6).is_empty());
    }

    /// A miniature legacy `.shot` fixture covering every metadata field
    /// the importer maps, plus two parallel telemetry samples so the
    /// build_samples path is exercised.
    const LEGACY_FIXTURE: &str = r#"clock 1699432544
espresso_elapsed {0.0 1.0}
espresso_pressure {0.0 9.0}
espresso_flow {0.0 2.5}
espresso_flow_weight {0.0 2.3}
espresso_weight {0.0 8.5}
espresso_temperature_basket {22.0 93.0}
espresso_temperature_mix {22.0 93.0}
espresso_temperature_goal {93.0 93.0}
espresso_pressure_goal {0.0 9.0}
espresso_flow_goal {0.0 0.0}
settings {
    bean_brand {Banibeans}
    bean_type {Colombia Huila}
    bean_notes {Chocolatey and nutty}
    roast_date {2023-10-20}
    roast_level {Medium}
    grinder_model {Eureka Mignon}
    grinder_setting {2.5}
    grinder_dose_weight {18.5}
    drink_weight {38.0}
    drink_tds {9.0}
    drink_ey {21.0}
    espresso_enjoyment {80}
    espresso_notes {Balanced, good sweetness}
    my_name {Barista}
    profile_title {Default}
}
"#;

    #[test]
    fn legacy_tcl_shot_imports_metadata() {
        let shot = import_legacy_tcl_shot(LEGACY_FIXTURE).expect("imports cleanly");
        // Clock is the shot START in Unix seconds; completed_at walks
        // forward by the recorded duration (1 s of elapsed samples).
        assert_eq!(shot.completed_at, 1_699_432_544 * 1000 + 1000);
        assert_eq!(shot.format_version, STORED_SHOT_FORMAT_VERSION);
        // Bean label combines brand + type.
        assert_eq!(
            shot.metadata.beans.as_deref(),
            Some("Banibeans · Colombia Huila")
        );
        // Weights round-trip.
        assert_eq!(shot.metadata.dose, Some(18.5));
        assert_eq!(shot.metadata.yield_out, Some(38.0));
        assert_eq!(shot.metadata.tds, Some(9.0));
        assert_eq!(shot.metadata.extraction_yield, Some(21.0));
        // de1app's `my_name` is the barista; the fixture has no drinker.
        assert_eq!(shot.metadata.barista.as_deref(), Some("Barista"));
        assert_eq!(shot.metadata.drinker, None);
        // Enjoyment 80 → rating 4 (80 / 25 = 3.2 round = 3, + 1 = 4).
        assert_eq!(shot.metadata.rating, Some(4));
        assert_eq!(
            shot.metadata.notes.as_deref(),
            Some("Balanced, good sweetness")
        );
        assert_eq!(shot.metadata.grinder_setting.as_deref(), Some("2.5"));
        // Profile picked up the title.
        let profile = shot.profile.expect("profile present");
        assert_eq!(profile.title, "Default");
        assert_eq!(profile.dose, 18.5);
        assert_eq!(profile.target_weight, 38.0);
    }

    #[test]
    fn legacy_tcl_shot_imports_samples_aligned_to_min_length() {
        let shot = import_legacy_tcl_shot(LEGACY_FIXTURE).expect("imports");
        assert_eq!(shot.record.samples.len(), 2);
        let s = &shot.record.samples[1];
        assert!((s.elapsed.as_secs_f32() - 1.0).abs() < 1e-6);
        assert!((s.sample.group_pressure - 9.0).abs() < 1e-6);
        assert!((s.sample.group_flow - 2.5).abs() < 1e-6);
        assert!((s.sample.head_temp - 93.0).abs() < 1e-6);
        // Duration matches the last elapsed.
        assert!((shot.record.duration.as_secs_f32() - 1.0).abs() < 1e-6);
    }

    #[test]
    fn enjoyment_to_rating_maps_legacy_slider_to_five_stars() {
        // 0 → 1, 25 → 2, 50 → 3, 75 → 4, 100 → 5.
        // A corrupt "inf"/"infinity" token must not panic the import
        // (Duration::from_secs_f32 traps on non-finite — review #31).
        assert_eq!(duration_from_seconds(f32::INFINITY), Duration::ZERO);
        assert_eq!(duration_from_seconds(f32::NAN), Duration::ZERO);
        assert_eq!(duration_from_seconds(-3.0), Duration::ZERO);
        // 0 = the de1app slider default = never rated (review #31).
        assert_eq!(enjoyment_to_rating(0.0), None);
        assert_eq!(enjoyment_to_rating(25.0), Some(2));
        assert_eq!(enjoyment_to_rating(50.0), Some(3));
        assert_eq!(enjoyment_to_rating(75.0), Some(4));
        assert_eq!(enjoyment_to_rating(100.0), Some(5));
        // Out-of-range values clamp.
        assert_eq!(enjoyment_to_rating(-10.0), None);
        assert_eq!(enjoyment_to_rating(500.0), Some(5));
    }

    /// Cohort review 2026-10-25, 01 P1-1: a huge FINITE time used to panic
    /// in `Duration::from_secs_f32` (it only guarded non-finite values), and
    /// on web the trap wedged the whole core. Each of the reviewer's three
    /// triggers now imports, with the time clamped to one day.
    #[test]
    fn huge_finite_times_import_instead_of_panicking() {
        let one_day = Duration::from_secs(86_400);
        assert_eq!(duration_from_seconds(1e30), one_day);

        // v2 JSON `meta.time`.
        let meta_time = import_v2_json_shot(r#"{"clock":1700000000,"meta":{"time":1e30}}"#);
        assert!(meta_time.is_ok(), "meta.time 1e30 imports: {meta_time:?}");

        // v2 JSON `elapsed[i]`, with the other seven series non-empty.
        let elapsed =
            V2_JSON_FIXTURE.replace(r#""elapsed": [0.0, 1.0]"#, r#""elapsed": [0.0, 1e30]"#);
        assert_ne!(elapsed, V2_JSON_FIXTURE, "fixture edit applied");
        let shot = import_v2_json_shot(&elapsed).expect("elapsed 1e30 imports");
        assert_eq!(shot.record.samples[1].elapsed, one_day);

        // Legacy Tcl `espresso_elapsed`, with the other series present.
        let tcl =
            LEGACY_FIXTURE.replace("espresso_elapsed {0.0 1.0}", "espresso_elapsed {0.0 1e30}");
        assert_ne!(tcl, LEGACY_FIXTURE, "fixture edit applied");
        let shot = import_legacy_tcl_shot(&tcl).expect("Tcl elapsed 1e30 imports");
        assert_eq!(shot.record.samples[1].elapsed, one_day);
    }

    /// Final cohort review 2026-10-28, 01 P3-2: an out-of-range `meta.time`
    /// used to clamp to 24 h and move `completed_at` a day past `clock`. Any
    /// value that is not a plausible shot time now takes the same fallback
    /// as a missing one: the last sample's elapsed.
    #[test]
    fn an_implausible_meta_time_falls_back_to_the_samples() {
        let start_ms = 1_710_510_622_000;
        for bad in ["1e30", "86401", "-3", "0", "1e39"] {
            let doc = V2_JSON_FIXTURE.replace(
                r#""in": 18.0, "out": 36.0"#,
                &format!(r#""in": 18.0, "out": 36.0, "time": {bad}"#),
            );
            assert_ne!(doc, V2_JSON_FIXTURE, "fixture edit applied");
            let shot = import_v2_json_shot(&doc).unwrap_or_else(|e| panic!("{bad}: {e:?}"));
            // The fixture's samples span 1 s.
            assert_eq!(
                shot.record.duration,
                Duration::from_secs(1),
                "meta.time {bad}"
            );
            assert_eq!(shot.completed_at, start_ms + 1_000, "meta.time {bad}");
        }
        // A plausible value is still preferred over the samples.
        let doc = V2_JSON_FIXTURE.replace(
            r#""in": 18.0, "out": 36.0"#,
            r#""in": 18.0, "out": 36.0, "time": 28.5"#,
        );
        let shot = import_v2_json_shot(&doc).expect("imports");
        assert_eq!(shot.record.duration, Duration::from_millis(28_500));
        assert_eq!(shot.completed_at, start_ms + 28_500);
        // The reviewer's probe: no samples, so the duration is zero and
        // completed_at is the start, not a day later.
        let probe =
            import_v2_json_shot(r#"{"clock":1700000000,"meta":{"time":1e30}}"#).expect("imports");
        assert_eq!(probe.completed_at, 1_700_000_000_000);
    }

    #[test]
    fn missing_clock_is_an_error() {
        let err = import_legacy_tcl_shot("settings {bean_brand foo}").unwrap_err();
        assert!(matches!(err, ImportError::MissingField("clock")));
    }

    /// A miniature v2 shot JSON covering both telemetry + metadata blocks.
    const V2_JSON_FIXTURE: &str = r#"{
        "version": 2,
        "clock": 1710510622,
        "elapsed": [0.0, 1.0],
        "pressure": {"pressure": [0.0, 9.0], "goal": [0.0, 9.0]},
        "flow": {"flow": [0.0, 2.5], "goal": [0.0, 0.0]},
        "temperature": {"basket": [22.0, 93.0], "mix": [22.0, 93.0], "goal": [93.0, 93.0]},
        "totals": {"weight": [0.0, 8.5]},
        "profile": {
            "version": "2", "title": "Best Practice", "author": "Decent", "beverage_type": "espresso", "tank_temperature": 0,
            "notes": "test",
            "steps": [
                {"name": "preinfusion", "pump": "pressure", "transition": "fast",
                 "volume": 0, "seconds": 10, "temperature": 93.0, "sensor": "coffee", "pressure": 1.0}
            ],
            "target_weight": 36.0
        },
        "meta": {
            "bean": {"brand": "Banibeans", "type": "Ethiopia Yirgacheffe"},
            "shot": {"enjoyment": 75, "notes": "Good body", "tds": 8.5, "ey": 20.5},
            "grinder": {"setting": "15"},
            "in": 18.0, "out": 36.0
        }
    }"#;

    #[test]
    fn v2_json_shot_imports_metadata_and_profile() {
        let shot = import_v2_json_shot(V2_JSON_FIXTURE).expect("imports cleanly");
        // clock (start) + the 1 s sample window = completed_at.
        assert_eq!(shot.completed_at, 1_710_510_622 * 1000 + 1000);
        assert_eq!(shot.metadata.dose, Some(18.0));
        assert_eq!(shot.metadata.yield_out, Some(36.0));
        assert_eq!(shot.metadata.tds, Some(8.5));
        assert_eq!(shot.metadata.extraction_yield, Some(20.5));
        // Enjoyment 75 → rating 4.
        assert_eq!(shot.metadata.rating, Some(4));
        assert_eq!(shot.metadata.notes.as_deref(), Some("Good body"));
        assert_eq!(shot.metadata.grinder_setting.as_deref(), Some("15"));
        assert_eq!(
            shot.metadata.beans.as_deref(),
            Some("Banibeans · Ethiopia Yirgacheffe")
        );

        let profile = shot.profile.expect("profile present");
        assert_eq!(profile.title, "Best Practice");
        assert_eq!(profile.author, "Decent");
        assert_eq!(profile.steps.len(), 1);
    }

    #[test]
    fn v2_json_shot_imports_samples() {
        let shot = import_v2_json_shot(V2_JSON_FIXTURE).expect("imports");
        assert_eq!(shot.record.samples.len(), 2);
        let s = &shot.record.samples[1];
        assert!((s.sample.group_pressure - 9.0).abs() < 1e-6);
        assert!((s.sample.head_temp - 93.0).abs() < 1e-6);
    }

    #[test]
    fn v2_json_shot_imports_de1app_stringified_numbers() {
        // de1app's history_v2 export runs through `huddle jsondump`, which never
        // types numbers — so `clock` AND every telemetry-array element come out
        // quoted. This mirrors the user's `19691231T190000.json` (clock "0" =
        // Unix epoch). Pre-fix it aborted: `invalid type: string "0", expected
        // u64 at line 3 column 14`.
        let json = r#"{
            "version": "2",
            "clock": "0",
            "elapsed": ["0.0", "1.0", "2.0"],
            "pressure": {"pressure": ["0.0", "6.0", "9.0"], "goal": ["9.0", "9.0", "9.0"]},
            "flow": {"flow": ["0.0", "1.5", "2.0"], "goal": ["2.0", "2.0", "2.0"], "by_weight": ["0.0", "0.5", "1.5"]},
            "temperature": {"basket": ["90.0", "92.0", "93.0"], "mix": ["90.0", "92.0", "93.0"], "goal": ["93.0", "93.0", "93.0"]},
            "totals": {"weight": ["0.0", "5.0", "18.0"], "water_dispensed": ["0.0", "10.0", "30.0"]},
            "profile": {"version": "2", "title": "Best Practice", "author": "Decent", "beverage_type": "espresso", "steps": [{"name": "pour", "pump": "pressure", "transition": "fast", "sensor": "coffee", "volume": "0", "seconds": "30", "temperature": "93", "pressure": "9"}], "target_weight": "36"},
            "meta": {"shot": {"tds": "8.5", "ey": "20.5", "enjoyment": "75", "notes": "Good body"}, "grinder": {"setting": "15"}, "in": "18.0", "out": "36.0", "bean": {"brand": "Banibeans", "type": "Ethiopia Yirgacheffe"}}
        }"#;
        let shot = import_v2_json_shot(json).expect("a fully-stringified de1app v2 shot imports");
        // clock "0" → epoch start (the 1969 filename), plus the 2 s
        // sample window. No more "expected u64" abort.
        assert_eq!(shot.completed_at, 2000);
        // Telemetry arrays coerced from their string elements.
        assert_eq!(shot.record.samples.len(), 3);
        let s = &shot.record.samples[2];
        assert!((s.sample.group_pressure - 9.0).abs() < 1e-6);
        assert!((s.sample.head_temp - 93.0).abs() < 1e-6);
        // Stringified metadata scalars coerced.
        assert_eq!(shot.metadata.dose, Some(18.0));
        assert_eq!(shot.metadata.yield_out, Some(36.0));
        assert_eq!(shot.metadata.tds, Some(8.5));
        assert_eq!(shot.metadata.extraction_yield, Some(20.5));
        assert_eq!(shot.metadata.grinder_setting.as_deref(), Some("15"));
        // The embedded profile (also all-strings, via `Scalar`) still imports.
        assert_eq!(
            shot.profile.expect("profile present").title,
            "Best Practice"
        );
    }

    /// de1app's own `de1plus/simulations/simulated_1.shot` (de1app
    /// 3f50a8bf, GPL-3.0), as de1app 1.39.0 wrote it: a 145-sample Londonium
    /// shot with the embedded profile, a four-frame `espresso_state_change`
    /// and `0` for the TDS, EY and enjoyment nobody entered.
    const DE1APP_SIMULATED_SHOT: &str = include_str!("../tests/fixtures/de1app/simulated_1.shot");

    #[test]
    fn de1app_shot_imports_its_embedded_profile_frames_and_unset_zeros() {
        let shot = import_legacy_tcl_shot(DE1APP_SIMULATED_SHOT).expect("imports");
        assert_eq!(shot.record.samples.len(), 145);

        let profile = shot.profile.as_ref().expect("profile present");
        assert_eq!(profile.title, "Londonium");
        assert_eq!(profile.author, "Decent");
        let steps: Vec<&str> = profile.steps.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(
            steps,
            [
                "Fill",
                "Infuse",
                "Pressure Up",
                "Pressure Decline",
                "Pressure Hold",
                "Flow Limit"
            ]
        );
        assert_eq!(profile.target_weight, 36.0);

        // Runs of 17, 58, 39 and 31 samples between the sign flips.
        let frames: Vec<u8> = shot
            .record
            .samples
            .iter()
            .map(|s| s.sample.frame_number)
            .collect();
        let mut runs: Vec<(u8, usize)> = Vec::new();
        for f in frames {
            match runs.last_mut() {
                Some((last, n)) if *last == f => *n += 1,
                _ => runs.push((f, 1)),
            }
        }
        assert_eq!(runs, [(0, 17), (1, 58), (2, 39), (3, 31)]);

        // The settings block after `machine {…}` still reads.
        assert_eq!(shot.metadata.yield_out, Some(35.7));
        assert_eq!(shot.metadata.tds, None);
        assert_eq!(shot.metadata.extraction_yield, None);
        assert_eq!(shot.metadata.rating, None);
        assert_eq!(shot.metadata.dose, None);
    }

    /// A minimal profile block, written ahead of `settings` (decaid 223a3512's
    /// case), with braces and an escaped quote inside JSON strings that are
    /// not balanced as Tcl.
    fn legacy_with_profile(profile_json: &str) -> String {
        LEGACY_FIXTURE.replace(
            "settings {",
            &format!("profile {profile_json}\nsettings {{"),
        )
    }

    const EMBEDDED_PROFILE: &str = r#"{
  "title": "Rao Allongé",
  "author": "Decent",
  "notes": "close } early, open {{ twice, quote \" and \/ slash",
  "beverage_type": "espresso",
  "steps": [{
      "name": "hold at 4.5 ml\/s", "temperature": "92.00", "sensor": "coffee",
      "pump": "flow", "transition": "fast", "pressure": "0", "flow": "4.50",
      "seconds": "8.00", "volume": "0", "weight": "0",
      "exit": {"type": "pressure", "condition": "over", "value": "4.00"}
    }, {
      "name": "extract", "temperature": "92.00", "sensor": "coffee",
      "pump": "flow", "transition": "smooth", "pressure": "0", "flow": "2.20",
      "seconds": "40.00", "volume": "0", "weight": "0"
    }],
  "tank_temperature": "0",
  "target_weight": "61",
  "version": "2"
}"#;

    #[test]
    fn legacy_shot_prefers_the_embedded_profile_with_steps() {
        let doc = legacy_with_profile(EMBEDDED_PROFILE);
        let shot = import_legacy_tcl_shot(&doc).expect("imports");
        let profile = shot.profile.expect("profile present");
        assert_eq!(profile.title, "Rao Allongé");
        assert_eq!(profile.steps.len(), 2);
        assert_eq!(profile.steps[0].name, "hold at 4.5 ml/s");
        assert_eq!(profile.target_weight, 61.0);
        // The settings that follow the block are still read.
        assert_eq!(shot.metadata.dose, Some(18.5));
        assert_eq!(shot.metadata.barista.as_deref(), Some("Barista"));
        assert_eq!(shot.record.samples.len(), 2);
    }

    #[test]
    fn legacy_shot_falls_back_to_the_title_without_a_usable_profile() {
        // No steps, then not JSON: both give today's stepless profile.
        let no_steps = r#"{"title": "Empty", "version": "2", "steps": []}"#;
        for block in [no_steps, "{not json}"] {
            let shot = import_legacy_tcl_shot(&legacy_with_profile(block))
                .unwrap_or_else(|e| panic!("{block}: {e:?}"));
            let profile = shot.profile.expect("profile present");
            assert_eq!(profile.title, "Default", "{block}");
            assert!(profile.steps.is_empty(), "{block}");
            assert_eq!(profile.dose, 18.5, "{block}");
        }
        // `profile_title` inside settings is not a profile block.
        let (tcl, json) = split_profile_block(LEGACY_FIXTURE);
        assert_eq!(tcl, LEGACY_FIXTURE);
        assert!(json.is_none());
    }

    #[test]
    fn v2_json_shot_reads_de1app_state_change_as_frames() {
        let doc = V2_JSON_FIXTURE.replace(
            r#""totals": {"#,
            r#""state_change": ["0.0", "10000000.0"], "totals": {"#,
        );
        assert_ne!(doc, V2_JSON_FIXTURE, "fixture edit applied");
        let shot = import_v2_json_shot(&doc).expect("imports");
        let frames: Vec<u8> = shot
            .record
            .samples
            .iter()
            .map(|s| s.sample.frame_number)
            .collect();
        assert_eq!(frames, [0, 0]);

        let doc = V2_JSON_FIXTURE.replace(
            r#""totals": {"#,
            r#""state_change": [10000000.0, -10000000.0], "totals": {"#,
        );
        let shot = import_v2_json_shot(&doc).expect("imports");
        assert_eq!(shot.record.samples[1].sample.frame_number, 1);
    }

    #[test]
    fn a_missing_goal_series_does_not_empty_the_shot() {
        // v2: no `flow.goal` (another app's export).
        let doc = V2_JSON_FIXTURE.replace(r#", "goal": [0.0, 0.0]}"#, "}");
        assert_ne!(doc, V2_JSON_FIXTURE, "fixture edit applied");
        let shot = import_v2_json_shot(&doc).expect("imports");
        assert_eq!(shot.record.samples.len(), 2);
        let s = &shot.record.samples[1].sample;
        assert!((s.group_pressure - 9.0).abs() < 1e-6);
        assert_eq!(s.set_group_flow, 0.0);

        // Legacy: no `espresso_pressure_goal`, an empty `espresso_flow_goal`.
        let tcl = LEGACY_FIXTURE
            .replace("espresso_pressure_goal {0.0 9.0}\n", "")
            .replace("espresso_flow_goal {0.0 0.0}", "espresso_flow_goal {}");
        assert_ne!(tcl, LEGACY_FIXTURE, "fixture edit applied");
        let shot = import_legacy_tcl_shot(&tcl).expect("imports");
        assert_eq!(shot.record.samples.len(), 2);
        let s = &shot.record.samples[1].sample;
        assert!((s.group_flow - 2.5).abs() < 1e-6);
        assert_eq!(s.set_group_pressure, 0.0);

        // A short series present still bounds the count.
        let short = LEGACY_FIXTURE.replace("espresso_flow {0.0 2.5}", "espresso_flow {0.0}");
        assert_eq!(
            import_legacy_tcl_shot(&short).unwrap().record.samples.len(),
            1
        );
    }

    #[test]
    fn de1app_zero_dose_yield_tds_and_ey_import_as_unset() {
        let tcl = LEGACY_FIXTURE
            .replace("grinder_dose_weight {18.5}", "grinder_dose_weight 0")
            .replace("drink_weight {38.0}", "drink_weight 0")
            .replace("drink_tds {9.0}", "drink_tds 0")
            .replace("drink_ey {21.0}", "drink_ey 0.0");
        let shot = import_legacy_tcl_shot(&tcl).expect("imports");
        assert_eq!(shot.metadata.dose, None);
        assert_eq!(shot.metadata.yield_out, None);
        assert_eq!(shot.metadata.tds, None);
        assert_eq!(shot.metadata.extraction_yield, None);

        let doc = V2_JSON_FIXTURE
            .replace(r#""tds": 8.5, "ey": 20.5"#, r#""tds": "0", "ey": 0"#)
            .replace(r#""in": 18.0, "out": 36.0"#, r#""in": "0", "out": 0.0"#);
        assert_ne!(doc, V2_JSON_FIXTURE, "fixture edit applied");
        let shot = import_v2_json_shot(&doc).expect("imports");
        assert_eq!(shot.metadata.dose, None);
        assert_eq!(shot.metadata.yield_out, None);
        assert_eq!(shot.metadata.tds, None);
        assert_eq!(shot.metadata.extraction_yield, None);
    }
}
