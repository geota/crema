//! Emit a [`StoredShot`] as a community-v2 `.shot.json` document — the
//! same shape [`import_v2_json_shot`](crate::import_v2_json_shot) parses.
//!
//! Symmetric with the parser side of `history_import`. Pushing this
//! down into the domain means every shell (web today, Android next)
//! produces the identical v2 wire shape from one source of truth, and
//! the round-trip `export → import` is exercised by the core's own
//! tests rather than re-discovered per shell.
//!
//! The v2 schema covers parallel telemetry arrays + structured meta;
//! Crema's [`StoredShot`] carries less than the schema permits (no raw
//! scale-flow channel, no per-sample phase boundaries, no roast-date
//! on the bean). Fields Crema doesn't model emit the v2-schema-friendly
//! "absent" value: an empty array, `null`, or zero, matching what the
//! existing shell exporter produced before this push.
//!
//! Verified against `reaprime/test/fixtures/de1app/history_v2/*.json`
//! and the inverse [`crate::import_v2_json_shot`] — the round-trip
//! test in this module is the canonical contract.

use std::time::Duration;

use serde::Serialize;

use crate::history::StoredShot;
use crate::profile::{BeverageType, Profile};
use crate::shot::TimedSample;

/// Export a [`StoredShot`] as a pretty-printed community-v2
/// `.shot.json` string.
///
/// The inverse of [`crate::import_v2_json_shot`]: every field the
/// importer reads has a slot here, so an export ⇒ import round-trip
/// preserves the data Crema's storage shape models. Fields the
/// schema names but Crema does not model (raw scale-flow channel,
/// per-sample phase boundaries, the embedded profile's step list)
/// emit empty arrays so v2 consumers that index by sample index get
/// a same-length series.
///
/// # Errors
///
/// [`serde_json::Error`] if the document fails to serialize. In practice
/// unreachable (a `StoredShot`'s telemetry floats are finite by construction),
/// but RS5: surfaced as an error rather than silently yielding an empty string
/// (a `unwrap_or_default()` would have written an empty export file on failure).
pub fn export_v2_json_shot(shot: &StoredShot) -> Result<String, serde_json::Error> {
    let doc = build_v2_document(shot, true);
    serde_json::to_string_pretty(&doc)
}

/// Like [`export_v2_json_shot`] but with the post-flow tail KEPT
/// (`truncate_at_flow_end = false`).
///
/// Used by RE-uploads of shots already bound to a Visualizer row:
/// Visualizer de-dupes uploads by a SHA over the telemetry columns
/// (`Parsers::Base#sha` — `SHA256(data.sort.to_json)`), so a series
/// byte-identical to the original upload UPDATES the same shot row in
/// place — re-extracting the start time and journal fields — instead of
/// minting a duplicate. Rows first uploaded before the flow-window cut
/// carried the full series, so a re-upload must too. (A recording made
/// after the shell-side buffer gate has no tail, so both variants emit
/// the same bytes and the choice is moot.)
///
/// # Errors
///
/// [`serde_json::Error`] as [`export_v2_json_shot`].
pub fn export_v2_json_shot_full(shot: &StoredShot) -> Result<String, serde_json::Error> {
    let doc = build_v2_document(shot, false);
    serde_json::to_string_pretty(&doc)
}

// ---------------------------------------------------------------------------
// Document assembly
// ---------------------------------------------------------------------------

#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
fn build_v2_document(shot: &StoredShot, truncate_at_flow_end: bool) -> V2DocumentOut {
    // `clock` is the SHOT START in Unix seconds — the TCL-lineage meaning
    // (Visualizer's `ShotSummary.clock` is "shot start timestamp"). Crema
    // stores `completed_at` (end-of-shot, Unix ms), so walk back by the
    // recorded flow duration. Issue #44: this used to emit `completed_at`
    // raw, which Visualizer read as a start time.
    let duration_ms = shot.record.duration.as_millis() as u64;
    let clock = shot.completed_at.saturating_sub(duration_ms) / 1000;

    // Truncate the exported series at the recorded flow window: the shells
    // historically buffered telemetry through the DE1's `Espresso/Ending`
    // tail (pump wind-down after the stop), so older stored shots carry
    // samples past `record.duration`. Visualizer renders every sample it is
    // given — cutting here keeps the uploaded curve ending at the stop
    // (issue #44 follow-up). Quarter-second slack keeps the boundary sample.
    let cutoff = shot.record.duration + Duration::from_millis(250);
    let samples: Vec<&TimedSample> = if !truncate_at_flow_end || shot.record.duration.is_zero() {
        shot.record.samples.iter().collect()
    } else {
        shot.record
            .samples
            .iter()
            .filter(|t| t.elapsed <= cutoff)
            .collect()
    };

    // The settled drink weight the user reads — Visualizer displays this from
    // `app.data.settings.drink_weight`. Prefer the shot's recorded settled
    // yield: the metrics tracker's post-drip "cup at rest" weight
    // (`ShotMetricsAccumulator.final_weight`, surfaced as `metadata.yield_out`).
    // crema's drip-compensated stop-at-weight halts the pump EARLY, so the last
    // recorded *sample* is the mid-drip stop-moment weight (~34.5 g), NOT the
    // settled weight (~36 g) — reporting it made Visualizer show the pre-drip
    // number (geota/crema#64). Fall back to the last positive scale reading
    // across the FULL recording only when no settled yield was captured (older
    // web shots that predate persisting it; imports without a drink weight).
    let drink_weight = shot.metadata.yield_out.filter(|w| *w > 0.0).or_else(|| {
        shot.record
            .samples
            .iter()
            .rev()
            .find_map(|t| t.scale_weight.filter(|w| *w > 0.0))
    });

    let mut elapsed = Vec::with_capacity(samples.len());
    let mut pressure = Vec::with_capacity(samples.len());
    let mut pressure_goal = Vec::with_capacity(samples.len());
    let mut flow = Vec::with_capacity(samples.len());
    let mut flow_goal = Vec::with_capacity(samples.len());
    let mut basket = Vec::with_capacity(samples.len());
    let mut mix = Vec::with_capacity(samples.len());
    let mut temp_goal = Vec::with_capacity(samples.len());
    // The overlay channels — each emitted as a same-length series of
    // floats. A scale sample with no value (`None`) holds the last good
    // one (`HeldScale`, X25), and before any, renders as `0.0`, keeping
    // the column lengths aligned with `elapsed` (v2 readers index by
    // position). When the *whole* shot has no values
    // for a channel (e.g. a shot pulled with no scale paired) the
    // series is all-zero — same shape the pre-PR placeholder emitted,
    // so existing v2 consumers stay happy and Visualizer's parser
    // accepts the silent channel rather than rejecting the upload.
    let mut weight_series = Vec::with_capacity(samples.len());
    let mut flow_by_weight = Vec::with_capacity(samples.len());
    let mut water_dispensed = Vec::with_capacity(samples.len());
    let mut state_change = Vec::with_capacity(samples.len());
    let mut held = HeldScale::default();

    for t in samples {
        elapsed.push(t.elapsed.as_secs_f32());
        pressure.push(t.sample.group_pressure);
        pressure_goal.push(t.sample.set_group_pressure);
        flow.push(t.sample.group_flow);
        flow_goal.push(t.sample.set_group_flow);
        basket.push(t.sample.head_temp);
        mix.push(t.sample.mix_temp);
        // The legacy `temperature.goal` is a single channel; the
        // DE1's separate set_head / set_mix collapse to one on export
        // — same convention `import_v2_json_shot` reads.
        temp_goal.push(t.sample.set_head_temp);
        let (weight, weight_flow) = held.next(t);
        weight_series.push(weight);
        flow_by_weight.push(weight_flow);
        // NOT raw ml — the wire channel is 0.1x. See
        // `WATER_DISPENSED_WIRE_SCALE` (geota/crema#48).
        water_dispensed.push(crate::shot::water_dispensed_to_wire(
            t.dispensed_volume.unwrap_or(0.0),
        ));
        // The profile frame this sample was taken in — what Visualizer
        // draws its step bars from (geota/crema#49) — as a 1-BASED marker:
        // Visualizer's stage parser treats 0 as absent, so a 0-based index
        // dropped the transition out of frame 0 (decaid 8427fb07, #545).
        // `import_v2_json_shot` subtracts the 1 back.
        state_change.push(u32::from(t.sample.frame_number) + 1);
    }

    // Chart-tail fidelity (geota/crema#64): the recorded samples freeze at the
    // pump-stop, so the uploaded weight curve ends at the pre-drip stop-moment
    // value while `drink_weight` reports the settled weight — the chart's last
    // point disagrees with the headline number. Append one synthetic terminal
    // point at the settled weight so they agree. Guarded so it can never change
    // the re-upload SHA (Visualizer de-dupes by a hash over the telemetry
    // columns, #44): only for a drip-plausible rise, and only when the shot has
    // no real post-flow tail — which a freshly-recorded shot never has, so the
    // truncated and full-series exports build from the same samples and append
    // the same point, staying byte-identical.
    const SETTLE_TAIL_MIN_RISE_G: f32 = 0.1;
    const SETTLE_TAIL_MAX_RISE_G: f32 = 5.0;
    const SETTLE_TAIL_SECS: f32 = 0.5;
    if let Some(settled) = drink_weight
        && let Some(&last_w) = weight_series.last()
        && let Some(&last_t) = elapsed.last()
    {
        let rise = settled - last_w;
        let no_raw_tail = shot
            .record
            .samples
            .last()
            .is_none_or(|t| t.elapsed <= cutoff);
        if rise > SETTLE_TAIL_MIN_RISE_G && rise <= SETTLE_TAIL_MAX_RISE_G && no_raw_tail {
            elapsed.push(last_t + SETTLE_TAIL_SECS);
            // Pump off — pressure / flow are zero at the settle point.
            pressure.push(0.0);
            pressure_goal.push(0.0);
            flow.push(0.0);
            flow_goal.push(0.0);
            // Temperatures hold their last value (the group doesn't cool
            // instantly); dispensing and the profile frame likewise carry over.
            basket.push(*basket.last().unwrap_or(&0.0));
            mix.push(*mix.last().unwrap_or(&0.0));
            temp_goal.push(*temp_goal.last().unwrap_or(&0.0));
            weight_series.push(settled);
            flow_by_weight.push(0.0);
            water_dispensed.push(*water_dispensed.last().unwrap_or(&0.0));
            state_change.push(*state_change.last().unwrap_or(&0));
        }
    }

    // `by_weight_raw` is the unsmoothed sibling of `by_weight`. Crema
    // doesn't model a separate raw channel (the flow estimator's
    // output is the only series), so the raw column mirrors the
    // smoothed one — same trick the legacy de1app uses when the raw
    // stream isn't recorded. Resistance / conductance are deliberately
    // NOT emitted: the Visualizer spec accepts no `espresso_resistance`
    // field (verified against `visualizer-openapi.json` v1.8.2 —
    // resistance / conductance are derived server-side from
    // pressure + flow), so emitting them would just bloat the payload.
    let by_weight_raw = flow_by_weight.clone();

    let enjoyment = shot.metadata.rating.and_then(rating_to_enjoyment);

    // Bean: prefer the frozen `ShotBean` snapshot (full roaster / name /
    // roast info); fall back to splitting the flat `"brand · type"`
    // `metadata.beans` label for legacy rows that predate the snapshot.
    let bean = shot
        .bean
        .as_ref()
        .map(|b| V2BeanOut {
            brand: b.roaster_name.clone().unwrap_or_default(),
            kind: b.name.clone(),
            notes: String::new(),
            roast_level: b.roast_level.map(|l| l.to_string()).unwrap_or_default(),
            roast_date: b.roasted_on.clone().unwrap_or_default(),
        })
        .or_else(|| bean_out(shot.metadata.beans.as_deref()));

    // Grinder: the equipment-level model, falling back to the bean
    // snapshot's grinder; the per-shot dial, falling back to the bean's
    // recorded dial.
    let grinder_model = shot
        .grinder_model
        .clone()
        .or_else(|| shot.bean.as_ref().and_then(|b| b.grinder.clone()));
    let dial = shot
        .metadata
        .grinder_setting
        .clone()
        .or_else(|| shot.bean.as_ref().and_then(|b| b.grinder_setting.clone()));
    // The speed rides on the grind text, "480 700rpm" (owner decision 6);
    // the import splits it back (`shot_grinder::take_rpm_from_grind`).
    let grinder_setting =
        crate::shot_grinder::visualizer_grind_text(dial.as_deref(), shot.grind_rpm);

    let profile = profile_out(
        shot.profile.as_ref(),
        shot.profile_name.as_deref(),
        shot.metadata.yield_out.unwrap_or(0.0),
    );

    let meta = V2MetaOut {
        bean,
        shot: V2ShotMetaOut {
            enjoyment,
            notes: shot.metadata.notes.clone().unwrap_or_default(),
            tds: shot.metadata.tds,
            ey: shot.metadata.extraction_yield,
        },
        // Emit the grinder block when either half is known, null otherwise.
        grinder: if grinder_model.is_some() || grinder_setting.is_some() {
            Some(V2GrinderOut {
                model: grinder_model.clone().unwrap_or_default(),
                setting: grinder_setting.clone().unwrap_or_default(),
            })
        } else {
            None
        },
        dose_in: shot.metadata.dose,
        out: shot.metadata.yield_out,
        time: shot.record.duration.as_secs_f32(),
    };

    // Visualizer's Decent-JSON parser takes the shot start from
    // `json["timestamp"]` (unix seconds) and reads the journal fields —
    // bean brand/type, roast info, grinder, notes, TDS/EY, enjoyment,
    // weights — from `app.data.settings.*` (the de1app settings-dict
    // shape). Emitting both here means the initial POST already carries
    // the full metadata instead of relying on a follow-up PATCH
    // (issue #44: shots landed dated 1970 with no bean info).
    let app_settings = V2AppSettingsOut {
        bean_brand: meta
            .bean
            .as_ref()
            .map(|b| b.brand.clone())
            .filter(|s| !s.is_empty()),
        bean_type: meta
            .bean
            .as_ref()
            .map(|b| b.kind.clone())
            .filter(|s| !s.is_empty()),
        roast_date: meta
            .bean
            .as_ref()
            .map(|b| b.roast_date.clone())
            .filter(|s| !s.is_empty()),
        roast_level: meta
            .bean
            .as_ref()
            .map(|b| b.roast_level.clone())
            .filter(|s| !s.is_empty()),
        grinder_model,
        grinder_setting,
        espresso_notes: shot.metadata.notes.clone().filter(|s| !s.trim().is_empty()),
        drink_tds: shot.metadata.tds,
        drink_ey: shot.metadata.extraction_yield,
        espresso_enjoyment: enjoyment,
        bean_weight: shot.metadata.dose,
        drink_weight,
        // Crema-extension keys (`crema_`-prefixed so they can never
        // collide with de1app settings names): the Brew Log method +
        // water-in, so a crema → v2 → crema round-trip keeps a logged
        // V60 a V60. Espresso exports omit both keys and stay
        // byte-identical to the pre-Brew-Log shape.
        crema_brew_method: shot.brew_method.clone(),
        crema_water_g: shot.metadata.water_g,
        // de1app's person keys; Visualizer reads `my_name` as the barista.
        my_name: non_blank_owned(shot.metadata.barista.as_deref()),
        drinker_name: non_blank_owned(shot.metadata.drinker.as_deref()),
    };

    V2DocumentOut {
        version: 2,
        // The same start instant under the key each reader family uses:
        // `clock` (TCL lineage) and `timestamp` (Visualizer Decent-JSON).
        timestamp: clock,
        clock,
        // `date` is human-readable in v2; the importer doesn't parse
        // it, so we emit an ISO-like string the shell can recreate
        // from clock anyway.
        date: format_clock_label(clock),
        elapsed,
        pressure: V2PressureOut {
            pressure,
            goal: pressure_goal,
        },
        flow: V2FlowOut {
            flow,
            by_weight: flow_by_weight,
            by_weight_raw,
            goal: flow_goal,
        },
        temperature: V2TemperatureOut {
            basket,
            mix,
            goal: temp_goal,
        },
        totals: V2TotalsOut {
            weight: weight_series,
            water_dispensed,
        },
        // The per-sample profile frame index. Visualizer's step bars are
        // driven by this channel, and Crema used to emit an empty array —
        // so a Crema shot rendered with no step bars at all. The comment
        // that used to sit here claimed the data wasn't on TimedSample; it
        // is, and always was: `sample.frame_number`, decoded live from byte
        // 17 of every DE1 ShotSample (geota/crema#49).
        //
        // Frame index rather than de1app's marker: de1app emits a +/-1e7
        // square wave that flips sign at each state change (gui.tcl:3542),
        // which makes transitions visible but says nothing about WHICH
        // frame. reaprime moved from machine substate to the frame index in
        // `0daab77f` after finding the bars depend on it, and the index is
        // strictly more informative. Both are sample-aligned, so either
        // renders; this one also survives a reader that treats the series
        // as data rather than as a marker.
        state_change,
        profile,
        meta,
        app: V2AppOut {
            app_name: "crema",
            app_version: env!("CARGO_PKG_VERSION"),
            data: V2AppDataOut {
                settings: app_settings,
            },
        },
        metadata: crema_extras(shot).map(|crema| V2MetadataOut { crema }),
    }
}

/// The `metadata.crema.*` block — the documented escape valve for what the
/// v2 schema has no slot for: the equipment grinder, shot tags, the dialled
/// targets and the bean snapshot's roast date / level / notes. Every field
/// is omitted when absent, and the block itself when empty, so a shot with
/// none of them exports the plain v2 shape. Read back by the web
/// `extractCremaExtras`; used to be bolted on in TypeScript (F10).
fn crema_extras(shot: &StoredShot) -> Option<V2CremaExtrasOut> {
    let bean = shot.bean.as_ref();
    let extras = V2CremaExtrasOut {
        grinder_model: shot.grinder_model.clone().filter(|s| !s.is_empty()),
        tags: shot.tags.clone(),
        yield_target: shot.yield_target,
        brew_temp_target: shot.brew_temp_target,
        preinfuse_target: shot.preinfuse_target,
        stop_on_weight: shot.stop_on_weight,
        auto_tare: shot.auto_tare,
        bean_roasted_on: bean
            .and_then(|b| b.roasted_on.clone())
            .filter(|s| !s.is_empty()),
        bean_roast_level: bean.and_then(|b| b.roast_level),
        bean_notes: bean.and_then(|b| b.notes.clone()).filter(|s| !s.is_empty()),
    };
    (extras != V2CremaExtrasOut::default()).then_some(extras)
}

/// Map a stored 1..5 star rating back to the legacy 0..100 enjoyment
/// slider. The inverse of [`crate::history_import::enjoyment_to_rating`]:
/// `1 → 0`, `5 → 100`, linear in between.
#[allow(clippy::cast_lossless)]
fn rating_to_enjoyment(rating: u8) -> Option<f32> {
    if rating == 0 {
        return None;
    }
    let clamped = rating.clamp(1, 5);
    Some((clamped - 1) as f32 * 25.0)
}

/// Split Crema's combined `"brand · type"` bean label back into the v2
/// `{brand, type, ...}` shape. Mirrors `beanFromImported` in the shell
/// store, so a shell `bean` → flat `metadata.beans` → v2 `bean` chain
/// preserves brand + type across the round-trip.
fn bean_out(label: Option<&str>) -> Option<V2BeanOut> {
    let s = label?.trim();
    if s.is_empty() {
        return None;
    }
    let mut iter = s.splitn(2, '·');
    let brand = iter.next().map(str::trim).unwrap_or(s).to_string();
    let kind = iter.next().map(str::trim).unwrap_or("").to_string();
    Some(V2BeanOut {
        brand,
        kind,
        notes: String::new(),
        roast_level: String::new(),
        roast_date: String::new(),
    })
}

fn profile_out(
    profile: Option<&Profile>,
    profile_name: Option<&str>,
    fallback_target_weight: f32,
) -> V2ProfileSlotOut {
    match profile {
        Some(p) => V2ProfileSlotOut {
            version: p.version.clone(),
            title: p.title.clone(),
            notes: p.notes.clone(),
            author: p.author.clone(),
            beverage_type: match p.beverage_type {
                BeverageType::Espresso => "espresso",
                BeverageType::Calibrate => "calibrate",
                BeverageType::Cleaning => "cleaning",
                BeverageType::Manual => "manual",
                BeverageType::Pourover => "pourover",
            },
            // Embed the recipe so an uploaded shot round-trips through
            // Visualizer as a real, importable profile (#12) — not the
            // empty-steps stub this exporter used to emit.
            steps: crate::profile_import::steps_to_v2_values(&p.steps),
            target_volume: f32::from(p.max_total_volume_ml),
            target_weight: if p.target_weight > 0.0 {
                p.target_weight
            } else {
                fallback_target_weight
            },
            target_volume_count_start: p.preinfuse_step_count,
            tank_temperature: p.tank_temperature,
        },
        // No recipe snapshot (a legacy shot, or one recorded before the
        // profile was attached): fall back to the recorded profile name for
        // the title rather than the opaque "Unknown profile".
        None => V2ProfileSlotOut {
            version: "2".to_string(),
            title: profile_name
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("Unknown profile")
                .to_string(),
            notes: String::new(),
            author: String::new(),
            beverage_type: "espresso",
            steps: Vec::new(),
            target_volume: 0.0,
            target_weight: fallback_target_weight,
            target_volume_count_start: 0,
            tank_temperature: 0.0,
        },
    }
}

/// A best-effort human label for a Unix-seconds clock. The legacy
/// `date` field is not parsed back on import (the importer reads
/// `clock` for the timestamp), so this is informational only and uses
/// a stable UTC ISO-ish format the core can produce without a wall
/// clock or locale.
fn format_clock_label(clock_s: u64) -> String {
    // Avoid pulling in a date crate for one human-readable label.
    // Decompose into Y/M/D/h/m/s using a simple Gregorian algorithm
    // that handles the post-epoch range (1970..) Crema actually sees.
    let secs = clock_s % 60;
    let mins = (clock_s / 60) % 60;
    let hours = (clock_s / 3600) % 24;
    let days_since_epoch = clock_s / 86_400;
    let (year, month, day) = civil_from_days(days_since_epoch);
    format!("{year:04}-{month:02}-{day:02}T{hours:02}:{mins:02}:{secs:02}Z")
}

/// The scale channels of an export, sample by sample: a sample with no value
/// (a gap in the scale's readings, or an estimate gone stale) holds the last
/// good one, so a gap doesn't draw drops to 0 (X25, #697). Before the first
/// value, 0.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct HeldScale {
    weight: f32,
    weight_flow: f32,
}

impl HeldScale {
    /// `t`'s `(weight, weight flow)`, grams and g/s.
    pub(crate) fn next(&mut self, t: &TimedSample) -> (f32, f32) {
        if let Some(w) = t.scale_weight.filter(|w| w.is_finite()) {
            self.weight = w;
        }
        if let Some(f) = t.scale_flow_weight.filter(|f| f.is_finite()) {
            self.weight_flow = f;
        }
        (self.weight, self.weight_flow)
    }
}

/// Convert "days since 1970-01-01" to a (year, month, day) triple. Based
/// on Howard Hinnant's `civil_from_days`, restricted to the post-epoch
/// range Crema sees.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]
pub(crate) fn civil_from_days(days: u64) -> (u32, u32, u32) {
    let z = days as i64 + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    (year as u32, m as u32, d as u32)
}

// ---------------------------------------------------------------------------
// Wire shape (serialize-only)
// ---------------------------------------------------------------------------

/// The top-level v2 `.shot.json` document. Field order mirrors the
/// reaprime / legacy de1app shape so consumers that diff on key order
/// (uncommon, but cheap to keep stable) see no churn.
#[derive(Serialize)]
struct V2DocumentOut {
    version: u32,
    /// Shot start, Unix seconds — the key Visualizer's Decent-JSON
    /// parser reads (`Time.at(json["timestamp"])`).
    timestamp: u64,
    /// Shot start, Unix seconds — the TCL-lineage key.
    clock: u64,
    date: String,
    elapsed: Vec<f32>,
    pressure: V2PressureOut,
    flow: V2FlowOut,
    temperature: V2TemperatureOut,
    totals: V2TotalsOut,
    state_change: Vec<u32>,
    profile: V2ProfileSlotOut,
    meta: V2MetaOut,
    app: V2AppOut,
    /// The Crema escape valve, absent when it would be empty.
    #[serde(skip_serializing_if = "Option::is_none")]
    metadata: Option<V2MetadataOut>,
}

#[derive(Serialize)]
struct V2MetadataOut {
    crema: V2CremaExtrasOut,
}

#[derive(Serialize, Default, PartialEq)]
struct V2CremaExtrasOut {
    #[serde(skip_serializing_if = "Option::is_none")]
    grinder_model: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    tags: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    yield_target: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    brew_temp_target: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    preinfuse_target: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    stop_on_weight: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    auto_tare: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    bean_roasted_on: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    bean_roast_level: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    bean_notes: Option<String>,
}

#[derive(Serialize)]
struct V2PressureOut {
    pressure: Vec<f32>,
    goal: Vec<f32>,
}

#[derive(Serialize)]
struct V2FlowOut {
    flow: Vec<f32>,
    by_weight: Vec<f32>,
    by_weight_raw: Vec<f32>,
    goal: Vec<f32>,
}

#[derive(Serialize)]
struct V2TemperatureOut {
    basket: Vec<f32>,
    mix: Vec<f32>,
    goal: Vec<f32>,
}

#[derive(Serialize)]
struct V2TotalsOut {
    weight: Vec<f32>,
    water_dispensed: Vec<f32>,
}

#[derive(Serialize)]
struct V2ProfileSlotOut {
    version: String,
    title: String,
    notes: String,
    author: String,
    beverage_type: &'static str,
    steps: Vec<serde_json::Value>,
    target_volume: f32,
    target_weight: f32,
    target_volume_count_start: u8,
    tank_temperature: f32,
}

#[derive(Serialize)]
struct V2MetaOut {
    bean: Option<V2BeanOut>,
    shot: V2ShotMetaOut,
    grinder: Option<V2GrinderOut>,
    #[serde(rename = "in")]
    dose_in: Option<f32>,
    out: Option<f32>,
    time: f32,
}

#[derive(Serialize)]
struct V2BeanOut {
    brand: String,
    #[serde(rename = "type")]
    kind: String,
    notes: String,
    roast_level: String,
    roast_date: String,
}

#[derive(Serialize)]
struct V2ShotMetaOut {
    enjoyment: Option<f32>,
    notes: String,
    tds: Option<f32>,
    ey: Option<f32>,
}

#[derive(Serialize)]
struct V2GrinderOut {
    model: String,
    setting: String,
}

#[derive(Serialize)]
struct V2AppOut {
    app_name: &'static str,
    app_version: &'static str,
    data: V2AppDataOut,
}

#[derive(Serialize)]
struct V2AppDataOut {
    settings: V2AppSettingsOut,
}

/// The de1app settings-dict keys Visualizer's parsers capture
/// (`Parsers::Base::EXTRA_DATA_CAPTURE`) — the journal metadata rides
/// the upload document itself under `app.data.settings`, so the shot
/// arrives complete without a follow-up PATCH.
#[derive(Serialize)]
struct V2AppSettingsOut {
    #[serde(skip_serializing_if = "Option::is_none")]
    bean_brand: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    bean_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    roast_date: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    roast_level: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    grinder_model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    grinder_setting: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    espresso_notes: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    drink_tds: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    drink_ey: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    espresso_enjoyment: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    bean_weight: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    drink_weight: Option<f32>,
    /// Crema extension: the Brew Log method (`"pourover"`, …). Absent
    /// on espresso exports.
    #[serde(skip_serializing_if = "Option::is_none")]
    crema_brew_method: Option<String>,
    /// Crema extension: water in, grams, for filter/immersion brews.
    #[serde(skip_serializing_if = "Option::is_none")]
    crema_water_g: Option<f32>,
    /// Who made the shot — de1app's `my_name`, Visualizer's `barista`.
    #[serde(skip_serializing_if = "Option::is_none")]
    my_name: Option<String>,
    /// Who drank it — de1app's `drinker_name`.
    #[serde(skip_serializing_if = "Option::is_none")]
    drinker_name: Option<String>,
}

/// A trimmed copy of `s`, or `None` when it is absent or blank.
fn non_blank_owned(s: Option<&str>) -> Option<String> {
    s.map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::history::{ShotMetadata, StoredShot};
    use crate::history_import::import_v2_json_shot;
    use crate::shot::{ShotRecord, TimedSample};
    use de1_protocol::ShotSample;

    /// Build a representative two-sample `StoredShot` covering every
    /// field the export touches — metadata, profile slot, samples.
    fn fixture() -> StoredShot {
        let samples = vec![
            TimedSample {
                elapsed: Duration::from_secs_f32(0.0),
                sample: ShotSample {
                    sample_time: 0,
                    group_pressure: 0.0,
                    group_flow: 0.0,
                    head_temp: 22.0,
                    mix_temp: 22.0,
                    set_head_temp: 93.0,
                    set_mix_temp: 93.0,
                    set_group_pressure: 0.0,
                    set_group_flow: 0.0,
                    frame_number: 0,
                    steam_temp: 0.0,
                },
                // Pre-flow — no scale signal, no resistance yet.
                scale_weight: Some(0.0),
                scale_flow_weight: Some(0.0),
                dispensed_volume: Some(0.0),
                resistance: None,
                resistance_weight: None,
            },
            TimedSample {
                elapsed: Duration::from_secs_f32(1.0),
                sample: ShotSample {
                    sample_time: 100,
                    group_pressure: 9.0,
                    group_flow: 2.5,
                    head_temp: 93.0,
                    mix_temp: 93.0,
                    set_head_temp: 93.0,
                    set_mix_temp: 93.0,
                    set_group_pressure: 9.0,
                    set_group_flow: 0.0,
                    frame_number: 2,
                    steam_temp: 0.0,
                },
                // Mid-pour: 9 bar / 2.5 ml/s = 1.44, 9 bar / 2.3 g/s² = 1.70.
                scale_weight: Some(8.5),
                scale_flow_weight: Some(2.3),
                dispensed_volume: Some(15.0),
                resistance: Some(9.0 / (2.5 * 2.5)),
                resistance_weight: Some(9.0 / (2.3 * 2.3)),
            },
        ];
        let record = ShotRecord {
            duration: Duration::from_secs(27),
            samples,
        };
        let mut shot = StoredShot::new(1_710_510_622_000, record);
        shot.metadata = ShotMetadata {
            yield_mode: None,
            target_ratio: None,
            dose_source: None,
            dose_weighed: None,
            dose: Some(18.0),
            yield_out: Some(36.0),
            beans: Some("Banibeans · Ethiopia Yirgacheffe".to_string()),
            grinder_setting: Some("15".to_string()),
            notes: Some("Good body".to_string()),
            next_plan: None,
            rating: Some(4),
            tds: Some(8.5),
            extraction_yield: Some(20.5),
            water_g: None,
            barista: None,
            drinker: None,
        };
        shot
    }

    /// X25 (#697): a scale gap (no weight, or a stale estimate) holds the
    /// last good weight and weight flow in the export, never a drop to 0;
    /// before the first value it's 0.
    #[test]
    fn a_scale_gap_holds_the_last_good_weight() {
        let mut shot = fixture();
        shot.metadata.yield_out = None;
        let base = shot.record.samples[1].clone();
        let mut gap = base.clone();
        gap.elapsed = Duration::from_secs(2);
        gap.scale_weight = None;
        gap.scale_flow_weight = None;
        let mut back = base.clone();
        back.elapsed = Duration::from_secs(3);
        back.scale_weight = Some(12.0);
        back.scale_flow_weight = Some(2.0);
        shot.record.samples[0].scale_weight = None;
        shot.record.samples[0].scale_flow_weight = None;
        shot.record.samples.extend([gap, back]);
        let v: serde_json::Value =
            serde_json::from_str(&export_v2_json_shot(&shot).unwrap()).unwrap();
        let col = |a: &serde_json::Value| -> Vec<f64> {
            a.as_array()
                .unwrap()
                .iter()
                .map(|x| (x.as_f64().unwrap() * 10.0).round() / 10.0)
                .collect()
        };
        assert_eq!(col(&v["totals"]["weight"]), [0.0, 8.5, 8.5, 12.0]);
        assert_eq!(col(&v["flow"]["by_weight"]), [0.0, 2.3, 2.3, 2.0]);
    }

    /// F10.8: the core's export carries the `metadata.crema` escape valve the
    /// web shell used to bolt on in TypeScript (`cremaExtras`) — the same
    /// keys, each omitted when absent.
    #[test]
    fn v2_export_carries_the_crema_extras() {
        let mut shot = fixture();
        shot.grinder_model = Some("Niche Zero".into());
        shot.tags = vec!["dial-in".into()];
        shot.yield_target = Some(36.0);
        shot.brew_temp_target = Some(93.5);
        shot.preinfuse_target = Some(8.0);
        shot.stop_on_weight = Some(true);
        shot.auto_tare = Some(false);
        shot.bean = Some(crate::bean::ShotBean {
            name: "Gesha".into(),
            roasted_on: Some("2026-10-01".into()),
            roast_level: Some(3),
            notes: Some("jasmine".into()),
            ..crate::bean::ShotBean::default()
        });
        let doc: serde_json::Value =
            serde_json::from_str(&export_v2_json_shot(&shot).unwrap()).unwrap();
        assert_eq!(
            doc["metadata"]["crema"],
            serde_json::json!({
                "grinder_model": "Niche Zero",
                "tags": ["dial-in"],
                "yield_target": 36.0,
                "brew_temp_target": 93.5,
                "preinfuse_target": 8.0,
                "stop_on_weight": true,
                "auto_tare": false,
                "bean_roasted_on": "2026-10-01",
                "bean_roast_level": 3,
                "bean_notes": "jasmine"
            })
        );
        // Nothing to add → no block at all (the plain v2 shape).
        let mut plain = fixture();
        plain.bean = None;
        plain.grinder_model = None;
        plain.tags.clear();
        plain.yield_target = None;
        plain.brew_temp_target = None;
        plain.preinfuse_target = None;
        plain.stop_on_weight = None;
        plain.auto_tare = None;
        let doc: serde_json::Value =
            serde_json::from_str(&export_v2_json_shot(&plain).unwrap()).unwrap();
        assert!(doc.get("metadata").is_none(), "{doc}");
    }

    /// Through the real export, so a fake can't share the local formula and
    /// pass: what Crema sends is what `clock` and `duration` come back as.
    #[test]
    fn upload_key_binds_real_export() {
        let mut shot = fixture();
        shot.record.samples.last_mut().unwrap().elapsed = shot.record.duration;
        let local = crate::LocalShotRef {
            id: "l".to_owned(),
            completed_at: i64::try_from(shot.completed_at).unwrap(),
            duration: i64::try_from(shot.record.duration.as_millis()).unwrap(),
            profile_name: None,
            final_weight: None,
            visualizer_id: None,
            deleted_at: None,
        };
        let exported: serde_json::Value =
            serde_json::from_str(&export_v2_json_shot(&shot).unwrap()).unwrap();
        let elapsed = exported["elapsed"]
            .as_array()
            .unwrap()
            .last()
            .unwrap()
            .clone();
        // Visualizer's parser takes the last elapsed as the duration, and hands
        // the `timestamp` back as `clock`.
        let detail = serde_json::json!({ "duration": elapsed });
        let clock = exported["timestamp"].as_i64().unwrap();
        let remote = crate::wire_shot_from_detail("r-1", clock, 0, &detail);
        assert!(matches!(
            crate::reconcile_shots(std::slice::from_ref(&local), std::slice::from_ref(&remote))[0],
            crate::ReconcileAction::Bind { .. }
        ));

        // A row uploaded before #44 sent `completedAt`.
        let old = crate::wire_shot_from_detail("r-2", local.completed_at / 1000, 0, &detail);
        assert!(matches!(
            crate::reconcile_shots(&[local], &[old])[0],
            crate::ReconcileAction::Bind { .. }
        ));
    }

    #[test]
    fn the_upload_exports_never_carry_the_library_profile_id() {
        // PLAN follow-up 9: `profileId` is a local library id; the shells'
        // wire shot carries it, the Visualizer documents must not.
        let mut shot = fixture();
        shot.profile_id = Some("profile:local-only-7f3a".into());
        for doc in [
            export_v2_json_shot(&shot).unwrap(),
            export_v2_json_shot_full(&shot).unwrap(),
        ] {
            assert!(!doc.contains("local-only-7f3a"), "{doc}");
            assert!(!doc.contains("profileId") && !doc.contains("profile_id"));
        }
    }

    #[test]
    fn no_upload_carries_the_shot_to_match() {
        let plain = fixture();
        let mut marked = plain.clone();
        marked.pinned = true;
        marked.match_mark = true;
        for export in [export_v2_json_shot, export_v2_json_shot_full] {
            assert_eq!(export(&marked).unwrap(), export(&plain).unwrap());
        }
        let decent = |shot: &StoredShot| {
            crate::decent_shot_record::decent_shot_record(
                shot,
                &crate::ShotMachine::default(),
                "1.0",
            )
        };
        assert_eq!(decent(&marked), decent(&plain));
    }

    #[test]
    fn exports_a_v2_document_with_the_expected_top_level_shape() {
        let shot = fixture();
        let json = export_v2_json_shot(&shot).unwrap();
        let v: serde_json::Value = serde_json::from_str(&json).expect("export emits valid JSON");

        // Top-level keys the v2 schema names.
        for key in [
            "version",
            "timestamp",
            "clock",
            "date",
            "elapsed",
            "pressure",
            "flow",
            "temperature",
            "totals",
            "state_change",
            "profile",
            "meta",
            "app",
        ] {
            assert!(v.get(key).is_some(), "missing top-level key `{key}`");
        }
        assert_eq!(v["version"], 2);
        // Clock / timestamp are the shot START in Unix seconds:
        // completed_at (ms) minus the 27 s flow duration, ÷ 1000.
        assert_eq!(v["clock"], 1_710_510_595_u64);
        assert_eq!(v["timestamp"], 1_710_510_595_u64);
        // Sample-aligned series are all same length.
        let n = v["elapsed"].as_array().unwrap().len();
        assert_eq!(n, 2);
        assert_eq!(v["pressure"]["pressure"].as_array().unwrap().len(), n);
        assert_eq!(v["pressure"]["goal"].as_array().unwrap().len(), n);
        assert_eq!(v["flow"]["flow"].as_array().unwrap().len(), n);
        assert_eq!(v["flow"]["by_weight"].as_array().unwrap().len(), n);
        assert_eq!(v["flow"]["by_weight_raw"].as_array().unwrap().len(), n);
        assert_eq!(v["flow"]["goal"].as_array().unwrap().len(), n);
        assert_eq!(v["temperature"]["basket"].as_array().unwrap().len(), n);
        assert_eq!(v["temperature"]["mix"].as_array().unwrap().len(), n);
        assert_eq!(v["temperature"]["goal"].as_array().unwrap().len(), n);
        assert_eq!(v["totals"]["weight"].as_array().unwrap().len(), n);
        assert_eq!(v["totals"]["water_dispensed"].as_array().unwrap().len(), n);
        // state_change carries the per-sample profile frame index, aligned
        // with every other series, so Visualizer can draw step bars (#49).
        assert_eq!(v["state_change"].as_array().unwrap().len(), n);
        // …and it carries the fixture's real frames (0 then 2), not a
        // constant. A present-but-unchanging series is the failure reaprime
        // hit exporting machine substates: the column was there, the step
        // transitions were invisible. The markers are 1-based (frame + 1):
        // Visualizer reads 0 as "absent" and would drop the 0 → 2 step
        // (decaid 8427fb07).
        assert_eq!(v["state_change"][0], 1);
        assert_eq!(v["state_change"][1], 3);
        assert!(
            v["state_change"]
                .as_array()
                .unwrap()
                .iter()
                .all(|m| m.as_u64().unwrap() >= 1),
            "no 0 marker ever rides the wire"
        );
        // Meta basics survive verbatim.
        assert_eq!(v["meta"]["bean"]["brand"], "Banibeans");
        assert_eq!(v["meta"]["bean"]["type"], "Ethiopia Yirgacheffe");
        assert_eq!(v["meta"]["shot"]["notes"], "Good body");
        // rating 4 → enjoyment 75 (inverse of (75/25) round + 1 = 4).
        assert_eq!(v["meta"]["shot"]["enjoyment"], 75.0);
        assert_eq!(v["meta"]["shot"]["tds"], 8.5);
        assert_eq!(v["meta"]["shot"]["ey"], 20.5);
        assert_eq!(v["meta"]["in"], 18.0);
        assert_eq!(v["meta"]["out"], 36.0);
        // App stamp.
        assert_eq!(v["app"]["app_name"], "crema");
        // The journal fields Visualizer's parser captures from
        // `app.data.settings` (issue #44 — the initial POST must carry
        // the bean / grinder / notes metadata itself).
        let settings = &v["app"]["data"]["settings"];
        assert_eq!(settings["bean_brand"], "Banibeans");
        assert_eq!(settings["bean_type"], "Ethiopia Yirgacheffe");
        assert_eq!(settings["grinder_setting"], "15");
        assert_eq!(settings["espresso_notes"], "Good body");
        assert_eq!(settings["drink_tds"], 8.5);
        assert_eq!(settings["drink_ey"], 20.5);
        assert_eq!(settings["espresso_enjoyment"], 75.0);
        assert_eq!(settings["bean_weight"], 18.0);
        // The settled drink weight = the recorded settled yield
        // (`metadata.yield_out`, the accumulator's post-drip "cup at rest"
        // weight), NOT the mid-pour sample tail (8.5 g) — crema stops the pump
        // early so the last sample is the pre-drip weight (geota/crema#64).
        assert_eq!(settings["drink_weight"], 36.0);
        // Espresso exports carry no Brew Log extension keys — the shape
        // stays byte-identical to the pre-Brew-Log exporter.
        assert!(settings.get("crema_brew_method").is_none());
        assert!(settings.get("crema_water_g").is_none());
        // No barista / drinker recorded → no person keys.
        assert!(settings.get("my_name").is_none());
        assert!(settings.get("drinker_name").is_none());
    }

    #[test]
    fn barista_and_drinker_round_trip_through_v2() {
        let mut shot = fixture();
        shot.metadata.barista = Some("Ana".to_owned());
        shot.metadata.drinker = Some("Ben".to_owned());
        let json = export_v2_json_shot(&shot).unwrap();
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        let settings = &v["app"]["data"]["settings"];
        assert_eq!(settings["my_name"], "Ana");
        assert_eq!(settings["drinker_name"], "Ben");
        let imported = import_v2_json_shot(&json).expect("re-imports");
        assert_eq!(imported.metadata.barista.as_deref(), Some("Ana"));
        assert_eq!(imported.metadata.drinker.as_deref(), Some("Ben"));
    }

    #[test]
    fn brew_log_extension_keys_round_trip_through_v2() {
        let mut shot = fixture();
        shot.brew_method = Some("pourover".to_owned());
        shot.metadata.water_g = Some(250.0);
        let json = export_v2_json_shot(&shot).unwrap();
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(
            v["app"]["data"]["settings"]["crema_brew_method"],
            "pourover"
        );
        assert_eq!(v["app"]["data"]["settings"]["crema_water_g"], 250.0);

        let imported = import_v2_json_shot(&json).expect("re-imports");
        assert_eq!(imported.brew_method.as_deref(), Some("pourover"));
        assert_eq!(imported.metadata.water_g, Some(250.0));
    }

    #[test]
    fn export_prefers_the_bean_snapshot_and_truncates_the_post_flow_tail() {
        let mut shot = fixture();
        // A frozen ShotBean snapshot outranks the flat metadata label.
        shot.bean = Some(crate::bean::ShotBean {
            bean_id: Some("bean:1".into()),
            name: "Gesha Village".into(),
            roaster_name: Some("Sey".into()),
            roasted_on: Some("2026-07-01".into()),
            roast_level: Some(3),
            tags: Vec::new(),
            grinder_setting: Some("2.4".into()),
            grinder: Some("Niche Zero".into()),
            notes: None,
        });
        // A trailing sample past the 27 s flow window — the machine's
        // Espresso/Ending tail — must not be exported.
        let mut tail = shot.record.samples[1].clone();
        tail.elapsed = Duration::from_secs(31);
        tail.scale_weight = Some(36.2);
        shot.record.samples.push(tail);
        // With no recorded settled yield, `drink_weight` falls back to the last
        // positive scale reading across the FULL (untruncated) tail (#64
        // fallback path — older web shots + imports without a drink weight).
        shot.metadata.yield_out = None;

        let json = export_v2_json_shot(&shot).unwrap();
        let v: serde_json::Value = serde_json::from_str(&json).expect("valid JSON");

        assert_eq!(v["meta"]["bean"]["brand"], "Sey");
        assert_eq!(v["meta"]["bean"]["type"], "Gesha Village");
        assert_eq!(v["meta"]["bean"]["roast_date"], "2026-07-01");
        assert_eq!(v["meta"]["bean"]["roast_level"], "3");
        let settings = &v["app"]["data"]["settings"];
        assert_eq!(settings["bean_brand"], "Sey");
        assert_eq!(settings["bean_type"], "Gesha Village");
        assert_eq!(settings["roast_date"], "2026-07-01");
        assert_eq!(settings["grinder_model"], "Niche Zero");
        // metadata.grinder_setting ("15") outranks the bean's dial.
        assert_eq!(settings["grinder_setting"], "15");
        // The tail sample is cut from the series…
        assert_eq!(v["elapsed"].as_array().unwrap().len(), 2);
        // …but still supplies the fallback drink weight (last positive reading
        // across the full tail) when no settled yield_out was recorded.
        assert_eq!(settings["drink_weight"], 36.2);
    }

    #[test]
    fn the_full_export_variant_keeps_the_post_flow_tail() {
        // The re-upload path: Visualizer de-dupes by a SHA over the
        // telemetry columns, so a bound shot's re-upload reproduces the
        // original (untruncated) series to update the same remote row.
        let mut shot = fixture();
        let mut tail = shot.record.samples[1].clone();
        tail.elapsed = Duration::from_secs(31);
        shot.record.samples.push(tail);

        let json = export_v2_json_shot_full(&shot).unwrap();
        let v: serde_json::Value = serde_json::from_str(&json).expect("valid JSON");
        assert_eq!(v["elapsed"].as_array().unwrap().len(), 3);
        // Same-length columns still hold with the tail kept.
        assert_eq!(v["pressure"]["pressure"].as_array().unwrap().len(), 3);
    }

    #[test]
    fn a_settled_yield_appends_a_matching_chart_tail() {
        // #64 Part C: the samples freeze at the early pump-stop (~34 g) while
        // the settled yield is a drip-plausible bit higher (35.8 g). Export
        // appends one terminal point at the settled weight so the chart's last
        // point matches the headline `drink_weight`.
        let mut shot = fixture();
        shot.record.samples[1].scale_weight = Some(34.0);
        shot.metadata.yield_out = Some(35.8);

        let json = export_v2_json_shot(&shot).unwrap();
        let v: serde_json::Value = serde_json::from_str(&json).expect("valid JSON");
        let w = v["totals"]["weight"].as_array().unwrap();
        assert_eq!(w.len(), 3, "a synthetic settle-tail point is appended");
        // Every column stays position-aligned (v2 readers index by position).
        assert_eq!(v["elapsed"].as_array().unwrap().len(), 3);
        assert_eq!(v["pressure"]["pressure"].as_array().unwrap().len(), 3);
        assert_eq!(v["flow"]["by_weight_raw"].as_array().unwrap().len(), 3);
        assert_eq!(v["state_change"].as_array().unwrap().len(), 3);
        let last = w.last().unwrap().as_f64().unwrap();
        assert!(
            (last - 35.8).abs() < 1e-3,
            "the tail point carries the settled weight, got {last}",
        );
        assert_eq!(v["app"]["data"]["settings"]["drink_weight"], 35.8);
    }

    #[test]
    fn the_settle_tail_keeps_the_re_upload_series_identical() {
        // The synthetic settle tail must be byte-identical between the normal
        // and full-series exports for a freshly-recorded shot (no raw tail), so
        // a bound-shot re-upload matches Visualizer's telemetry-column SHA and
        // updates the same row instead of minting a duplicate (#44 dedup, #64).
        let mut shot = fixture();
        shot.record.samples[1].scale_weight = Some(34.0);
        shot.metadata.yield_out = Some(35.8);

        let normal: serde_json::Value =
            serde_json::from_str(&export_v2_json_shot(&shot).unwrap()).unwrap();
        let full: serde_json::Value =
            serde_json::from_str(&export_v2_json_shot_full(&shot).unwrap()).unwrap();
        assert_eq!(normal["totals"]["weight"], full["totals"]["weight"]);
        assert_eq!(normal["elapsed"], full["elapsed"]);
        assert_eq!(
            normal["flow"]["by_weight_raw"],
            full["flow"]["by_weight_raw"]
        );
    }

    #[test]
    fn an_implausible_yield_gap_appends_no_tail() {
        // A settled yield far above the last sample is not a drip (a huge gap
        // would draw a vertical spike). The fixture's 8.5 g last sample vs the
        // 36 g yield_out is 27.5 g apart → no synthetic tail; series stays len 2.
        let shot = fixture(); // yield_out = 36.0, last sample scale_weight = 8.5
        let v: serde_json::Value =
            serde_json::from_str(&export_v2_json_shot(&shot).unwrap()).unwrap();
        assert_eq!(v["elapsed"].as_array().unwrap().len(), 2);
        assert_eq!(v["totals"]["weight"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn rating_to_enjoyment_inverts_enjoyment_to_rating() {
        // 1 → 0, 2 → 25, 3 → 50, 4 → 75, 5 → 100. Matches the inverse
        // of `history_import::enjoyment_to_rating`.
        assert_eq!(rating_to_enjoyment(1), Some(0.0));
        assert_eq!(rating_to_enjoyment(2), Some(25.0));
        assert_eq!(rating_to_enjoyment(3), Some(50.0));
        assert_eq!(rating_to_enjoyment(4), Some(75.0));
        assert_eq!(rating_to_enjoyment(5), Some(100.0));
        // 0 means "unrated" — emit nothing.
        assert_eq!(rating_to_enjoyment(0), None);
    }

    #[test]
    fn bean_out_splits_the_combined_label_back_into_brand_and_type() {
        let b = bean_out(Some("Acme · Decaf")).expect("a bean object");
        assert_eq!(b.brand, "Acme");
        assert_eq!(b.kind, "Decaf");
        // No separator → all in brand, type empty.
        let b = bean_out(Some("OneNameBean")).expect("a bean object");
        assert_eq!(b.brand, "OneNameBean");
        assert_eq!(b.kind, "");
        // Empty or absent → no bean object.
        assert!(bean_out(None).is_none());
        assert!(bean_out(Some("   ")).is_none());
    }

    /// The grinding speed rides on the grind text ("480 700rpm", owner
    /// decision 6), in both places the v2 document has it, and comes back
    /// apart on import.
    #[test]
    fn the_grind_speed_round_trips_on_the_grind_text() {
        let mut shot = fixture();
        shot.metadata.grinder_setting = Some("480".into());
        shot.grind_rpm = Some(700);
        let exported = export_v2_json_shot(&shot).unwrap();
        let v: serde_json::Value = serde_json::from_str(&exported).unwrap();
        assert_eq!(v["meta"]["grinder"]["setting"], "480 700rpm");
        assert_eq!(
            v["app"]["data"]["settings"]["grinder_setting"],
            "480 700rpm"
        );
        // The import is additive (review #554 M1): the text stays whole, the
        // speed is read off it too, and the re-export doesn't append it twice.
        let parsed = import_v2_json_shot(&exported).expect("re-imports");
        assert_eq!(
            parsed.metadata.grinder_setting.as_deref(),
            Some("480 700rpm")
        );
        assert_eq!(parsed.grind_rpm, Some(700));
        let again: serde_json::Value =
            serde_json::from_str(&export_v2_json_shot(&parsed).unwrap()).unwrap();
        assert_eq!(again["meta"]["grinder"]["setting"], "480 700rpm");
        // Without a speed nothing changes.
        shot.grind_rpm = None;
        let parsed = import_v2_json_shot(&export_v2_json_shot(&shot).unwrap()).expect("re-imports");
        assert_eq!(
            (parsed.metadata.grinder_setting.as_deref(), parsed.grind_rpm),
            (Some("480"), None)
        );
    }

    /// Review #554 M1: a grind another app wrote with a speed in it comes
    /// back out byte for byte through import → export, whatever its shape.
    #[test]
    fn a_foreign_grind_text_round_trips_byte_identical() {
        for text in ["15 1200rpm", "1200rpm", "700 RPM", "18 clicks"] {
            let mut shot = fixture();
            shot.metadata.grinder_setting = Some(text.into());
            shot.grind_rpm = None;
            let file = export_v2_json_shot(&shot).unwrap();
            let imported = import_v2_json_shot(&file).expect("imports");
            assert_eq!(
                imported.metadata.grinder_setting.as_deref(),
                Some(text),
                "{text}"
            );
            let out: serde_json::Value =
                serde_json::from_str(&export_v2_json_shot(&imported).unwrap()).unwrap();
            assert_eq!(out["meta"]["grinder"]["setting"], text, "{text}");
            assert_eq!(
                out["app"]["data"]["settings"]["grinder_setting"], text,
                "{text}"
            );
            assert_eq!(
                export_v2_json_shot(&imported).unwrap(),
                export_v2_json_shot(&{
                    let mut s = imported.clone();
                    s.grind_rpm = None;
                    s
                })
                .unwrap(),
                "{text}: the speed adds nothing to the file"
            );
        }
    }

    /// The canonical round-trip: `export → import → equivalence`.
    /// This is the audit's "free test" — the v2 schema is the contract,
    /// and re-importing the export reproduces every field [`StoredShot`]
    /// models.
    #[test]
    fn v2_shot_round_trips_through_export_import() {
        let shot = fixture();
        let exported = export_v2_json_shot(&shot).unwrap();
        let parsed = import_v2_json_shot(&exported).expect("re-imports cleanly");

        // Timestamp (Unix ms) survives the seconds round-trip.
        assert_eq!(parsed.completed_at, shot.completed_at);
        // Metadata fields the v2 schema carries all round-trip.
        assert_eq!(parsed.metadata.dose, shot.metadata.dose);
        assert_eq!(parsed.metadata.yield_out, shot.metadata.yield_out);
        assert_eq!(parsed.metadata.tds, shot.metadata.tds);
        assert_eq!(
            parsed.metadata.extraction_yield,
            shot.metadata.extraction_yield
        );
        assert_eq!(parsed.metadata.rating, shot.metadata.rating);
        assert_eq!(parsed.metadata.notes, shot.metadata.notes);
        assert_eq!(
            parsed.metadata.grinder_setting,
            shot.metadata.grinder_setting
        );
        assert_eq!(parsed.metadata.beans, shot.metadata.beans);

        // Sample series survives: length + key channels match.
        assert_eq!(parsed.record.samples.len(), shot.record.samples.len());
        for (i, (a, b)) in parsed
            .record
            .samples
            .iter()
            .zip(shot.record.samples.iter())
            .enumerate()
        {
            assert!(
                (a.sample.group_pressure - b.sample.group_pressure).abs() < 1e-4,
                "pressure[{i}] drifted"
            );
            assert!(
                (a.sample.group_flow - b.sample.group_flow).abs() < 1e-4,
                "flow[{i}] drifted"
            );
            assert!(
                (a.sample.head_temp - b.sample.head_temp).abs() < 1e-4,
                "head_temp[{i}] drifted"
            );
            assert!(
                (a.sample.mix_temp - b.sample.mix_temp).abs() < 1e-4,
                "mix_temp[{i}] drifted"
            );
            assert!(
                (a.sample.set_group_pressure - b.sample.set_group_pressure).abs() < 1e-4,
                "set_group_pressure[{i}] drifted"
            );
            assert!(
                (a.sample.set_group_flow - b.sample.set_group_flow).abs() < 1e-4,
                "set_group_flow[{i}] drifted"
            );
            // The v2 temperature.goal channel feeds both set_head_temp
            // and set_mix_temp on re-import (the v2 schema collapses
            // the split). Compare against the export's source channel.
            assert!(
                (a.sample.set_head_temp - b.sample.set_head_temp).abs() < 1e-4,
                "set_head_temp[{i}] drifted"
            );
            // Overlay channels — the export emits a same-length series
            // of floats (`None` → `0.0`), so the round-trip side sees
            // `Some(0.0)` rather than `None` for the absent values.
            // Compare on the numeric value either way.
            let av = a.scale_weight.unwrap_or(0.0);
            let bv = b.scale_weight.unwrap_or(0.0);
            assert!((av - bv).abs() < 1e-4, "scale_weight[{i}] drifted");
            let av = a.scale_flow_weight.unwrap_or(0.0);
            let bv = b.scale_flow_weight.unwrap_or(0.0);
            assert!((av - bv).abs() < 1e-4, "scale_flow_weight[{i}] drifted");
            let av = a.dispensed_volume.unwrap_or(0.0);
            let bv = b.dispensed_volume.unwrap_or(0.0);
            assert!((av - bv).abs() < 1e-4, "dispensed_volume[{i}] drifted");
            // The profile frame survives via the 1-based `state_change`.
            assert_eq!(
                a.sample.frame_number, b.sample.frame_number,
                "frame_number[{i}] drifted"
            );
            // Resistance signals re-derive at import time from
            // pressure / flow + scale_flow_weight, so they should match
            // the original within the sub-floor guard. When both inputs
            // are sub-floor (the t=0 sample) both sides should be
            // `None`; mid-pour both should be `Some`.
            assert_eq!(
                a.resistance.is_some(),
                b.resistance.is_some(),
                "resistance presence[{i}] drifted"
            );
            assert_eq!(
                a.resistance_weight.is_some(),
                b.resistance_weight.is_some(),
                "resistance_weight presence[{i}] drifted"
            );
        }

        // Profile title survives even with an empty step list.
        // (Crema's StoredShot has no profile in the fixture above —
        // the export emits `"Unknown profile"`, the importer accepts
        // a profile block with no steps.)
        assert!(
            parsed.profile.is_none() || parsed.profile.as_ref().unwrap().title == "Unknown profile"
        );
    }

    /// A shot that carries its profile must export the *recipe* steps, not the
    /// empty stub the exporter used to emit — otherwise a profile downloaded
    /// back from Visualizer re-imports as `NoSteps` (#12).
    #[test]
    fn export_embeds_the_profile_recipe() {
        let profile = crate::profile_import::import_v2_json(
            r#"{ "title": "Test recipe", "notes": "", "steps": [
                { "name": "infuse", "pump": "flow", "flow": "4", "seconds": "10",
                  "temperature": "92",
                  "exit": { "type": "pressure", "value": "4", "condition": "over" } },
                { "name": "pour", "pump": "pressure", "pressure": "9",
                  "seconds": "25", "temperature": "93" }
            ] }"#,
        )
        .expect("profile imports");
        let shot = fixture().with_profile(profile);
        let doc: serde_json::Value =
            serde_json::from_str(&export_v2_json_shot(&shot).expect("exports")).unwrap();
        let steps = doc["profile"]["steps"]
            .as_array()
            .expect("profile has a steps array");
        assert_eq!(steps.len(), 2, "the recipe must be embedded, not dropped");
        assert_eq!(doc["profile"]["title"], "Test recipe");
    }

    /// A shot with no metadata fields populated still emits a valid v2
    /// doc — the `meta` block carries nulls and the round-trip preserves
    /// "absent" rather than synthesising defaults.
    #[test]
    fn export_handles_an_empty_metadata_shot() {
        let mut shot = fixture();
        shot.metadata = ShotMetadata::default();
        let exported = export_v2_json_shot(&shot).unwrap();
        let v: serde_json::Value = serde_json::from_str(&exported).unwrap();
        // Bean object: missing.
        assert!(v["meta"]["bean"].is_null());
        // Enjoyment: missing (no rating).
        assert!(v["meta"]["shot"]["enjoyment"].is_null());
        // dose / yield: missing.
        assert!(v["meta"]["in"].is_null());
        assert!(v["meta"]["out"].is_null());

        let parsed = import_v2_json_shot(&exported).expect("re-imports cleanly");
        assert!(parsed.metadata.dose.is_none());
        assert!(parsed.metadata.yield_out.is_none());
        assert!(parsed.metadata.beans.is_none());
        assert!(parsed.metadata.rating.is_none());
    }

    #[test]
    fn format_clock_label_is_iso_like_for_a_known_epoch() {
        // 2024-03-15 13:50:22 UTC = Unix 1_710_510_622.
        assert_eq!(format_clock_label(1_710_510_622), "2024-03-15T13:50:22Z");
        // Epoch itself.
        assert_eq!(format_clock_label(0), "1970-01-01T00:00:00Z");
    }

    #[test]
    fn profile_slot_survives_when_a_profile_is_present() {
        let mut shot = fixture();
        let profile = Profile {
            yield_mode: crate::yield_target::YieldMode::Grams,
            target_ratio: 0.0,
            id: String::new(),
            title: "Best Practice".to_string(),
            notes: "test".to_string(),
            steps: Vec::new(),
            preinfuse_step_count: 0,
            minimum_pressure: 0.0,
            maximum_flow: 0.0,
            max_total_volume_ml: 0,
            target_weight: 36.0,
            dose: 18.0,
            author: "Decent".to_string(),
            beverage_type: BeverageType::Espresso,
            tank_temperature: 0.0,
            version: "2".to_string(),
        };
        shot = shot.with_profile(profile);
        let exported = export_v2_json_shot(&shot).unwrap();
        let v: serde_json::Value = serde_json::from_str(&exported).unwrap();
        assert_eq!(v["profile"]["title"], "Best Practice");
        assert_eq!(v["profile"]["author"], "Decent");
        assert_eq!(v["profile"]["beverage_type"], "espresso");
    }
}
