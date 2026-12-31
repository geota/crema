//! Flow calibration, measure only (#673): how far the DE1's flow multiplier
//! is from what the scale weighs, per profile, on every weighed shot.
//!
//! The DE1 estimates its group flow from the pump, scaled by the
//! flow-calibration multiplier (`CalibrationFlowMultiplier`, MMR `0x80383C`).
//! A scale under the cup measures what actually leaves the puck. Over a
//! steady stretch of a shot, where the puck holds no more water than it
//! already holds, the two flows agree up to the cup's density, so the
//! multiplier that would have made them agree is
//!
//! ```text
//! ideal = C_shot × mean(weight_flow) / (CUP_DENSITY × mean(machine_flow))
//! ```
//!
//! where `C_shot` is the multiplier the shot ran with (the last verified
//! read-back before the shot started). The shape follows Decenza's flow
//! calibration; its numbers reproduce with a density of 0.963.
//!
//! Everything here is sans-IO. [`evaluate_shot`] turns one shot into a
//! [`LedgerRow`] (an `ideal` or a [`FlowCalRejection`]), and
//! [`FlowCalibrationState`] keeps the last [`LEDGER_ROWS_PER_MACHINE`] rows
//! per DE1 serial. A batch ([`BATCH_SIZE`] accepted rows with the same
//! multiplier, profile fingerprint, firmware build and rule version) is
//! derived from the rows, never stored; its median and post-EMA value are
//! what a later issue (#674) may write. **Nothing here is ever written to
//! the DE1**, synced to Visualizer or Decent, or put in a profile export.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::ops::Range;

use serde::{Deserialize, Serialize};
use typeshare::typeshare;

use crate::flow_cal_control::MachineControl;

use crate::profile::{BeverageType, Profile, Pump};
use crate::saw_learning::SawModelLoad;
use crate::shot::TimedSample;

/// The cup's density, g/ml: the one density constant. The flow-estimated
/// cup weight ([`crate::flow_weight`]) counts water through it too (1 ml =
/// 1 g). Decenza's flow calibration uses 0.963; the estimator takes the
/// density as a parameter so its numbers can be reproduced.
pub const CUP_DENSITY: f32 = 1.0;

/// The version of the rules below, stamped on every row. A change empties
/// every batch (rows of different versions never share one).
pub const RULE_VERSION: u32 = 1;

/// Rows kept per machine, newest last.
pub const LEDGER_ROWS_PER_MACHINE: usize = 200;

/// Accepted rows that make a batch.
pub const BATCH_SIZE: usize = 5;

/// A scale estimate older than this, seconds, is stale: its sample has no
/// weight flow.
pub const MAX_SCALE_AGE_S: f32 = 1.0;

/// The steady window's largest smoothed |dp/dt|, bar/s.
const MAX_DP_DT_BAR_S: f32 = 0.5;
/// The steady window's lowest pressure, bar.
const MIN_PRESSURE_BAR: f32 = 1.5;
/// The steady window's lowest weight flow, g/s (exclusive).
const MIN_WEIGHT_FLOW_G_S: f32 = 0.5;
/// The steady window's lowest machine flow, ml/s (exclusive).
const MIN_MACHINE_FLOW_ML_S: f32 = 0.1;
/// The machine ÷ weight flow ratio a steady sample stays inside.
const FLOW_RATIO_MIN: f32 = 0.4;
/// See [`FLOW_RATIO_MIN`].
const FLOW_RATIO_MAX: f32 = 2.5;
/// The window starts this far into the pour or later, seconds.
const WINDOW_EARLIEST_S: f32 = 10.0;
/// The window's shortest span, seconds.
const WINDOW_MIN_S: f32 = 1.5;
/// The window's fewest samples.
const WINDOW_MIN_SAMPLES: usize = 7;
/// A flow frame whose flow falls short of its target by more than this
/// share is off target.
const FLOW_UNDERSHOOT: f32 = 0.10;
/// `ideal / C_shot` stays inside this guard.
const GUARD_MIN: f32 = 0.741;
/// See [`GUARD_MIN`].
const GUARD_MAX: f32 = 1.333;
/// A settled weight this far under the weight at the stop is the cup moving
/// (or the stream's force), not drips, grams.
pub const STREAM_FORCE_G: f32 = 3.0;
/// The weight of a new median in an update after the first.
const EMA_WEIGHT: f32 = 0.5;
/// A post-EMA value within this share of `C` is no change.
const DEADBAND: f32 = 0.03;
/// The lowest multiplier a batch suggests.
const CLAMP_MIN: f32 = 0.5;
/// The highest multiplier a batch suggests before [`WIDE_CLAMP_BUILD`], or
/// on an unknown build.
const CLAMP_MAX_NARROW: f32 = 1.8;
/// The highest multiplier a batch suggests from [`WIDE_CLAMP_BUILD`].
const CLAMP_MAX_WIDE: f32 = 2.7;
/// The first firmware build that takes the wide range.
const WIDE_CLAMP_BUILD: u32 = 1337;

/// Why a shot gives no `ideal`: one reason per row.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FlowCalRejection {
    /// No scale weighed the shot.
    NoScale,
    /// The scale was disturbed, re-zeroed or lost during the shot.
    ScaleDisturbed,
    /// The scale went stale (stopped reporting) during the shot.
    ScaleStale,
    /// The settled weight fell more than [`STREAM_FORCE_G`] under the weight
    /// at the stop: the cup moved, or the stream pressed on the scale.
    CupMoved,
    /// No stretch of the pour met the steady-window rules.
    NoSteadyWindow,
    /// A flow frame the window touches undershot its target.
    OffTarget,
    /// The window touches both flow and pressure frames (or a frame the
    /// profile doesn't have).
    MixedFrames,
    /// `ideal / C_shot` fell outside the guard.
    RatioOutsideGuard,
    /// The multiplier the shot ran with isn't known.
    MultiplierUnknown,
    /// The core didn't see the whole shot as it ran: an estimated stop, an
    /// unseen start, a mirror, a replay, or a profile it didn't hold.
    NotFullyRecorded,
}

/// One telemetry sample as the estimator reads it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FlowCalSample {
    /// Time since flow began, seconds.
    pub elapsed_s: f32,
    /// Group pressure, bar.
    pub pressure: f32,
    /// The DE1's group flow, ml/s.
    pub machine_flow: f32,
    /// The scale's flow, g/s; `None` with no fresh scale estimate.
    pub weight_flow: Option<f32>,
    /// The age of the scale estimate behind `weight_flow`, seconds, when
    /// known. A recorded shot doesn't carry it: the core already drops the
    /// weight flow of a sample whose estimate is over [`MAX_SCALE_AGE_S`]
    /// old.
    pub scale_age_s: Option<f32>,
    /// The profile frame running.
    pub frame: u8,
}

impl FlowCalSample {
    /// A recorded sample.
    #[must_use]
    pub fn from_timed(sample: &TimedSample) -> FlowCalSample {
        FlowCalSample {
            elapsed_s: sample.elapsed.as_secs_f32(),
            pressure: sample.sample.group_pressure,
            machine_flow: sample.sample.group_flow,
            weight_flow: sample.scale_flow_weight,
            scale_age_s: None,
            frame: sample.sample.frame_number,
        }
    }
}

/// The steady window a row was measured over.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SteadyWindow {
    /// Its first sample, seconds since flow began.
    pub start: f32,
    /// Its last sample, seconds since flow began.
    pub end: f32,
    /// Mean pressure, bar.
    pub mean_p: f32,
    /// Mean machine flow, ml/s.
    pub mean_mf: f32,
    /// Mean weight flow, g/s.
    pub mean_wf: f32,
}

/// What a profile frame regulates, and its target.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrameSpec {
    /// Pressure or flow priority.
    pub pump: Pump,
    /// Bar or ml/s, per `pump`.
    pub target: f32,
}

/// The frame specs of `profile`, indexed by frame number.
#[must_use]
pub fn frame_specs(profile: &Profile) -> Vec<FrameSpec> {
    profile
        .steps
        .iter()
        .map(|s| FrameSpec {
            pump: s.pump,
            target: s.target,
        })
        .collect()
}

/// A profile's flow-calibration fingerprint: its frame count, and each
/// frame's pump mode, setpoint and limiter. Rows of different fingerprints
/// never share a batch. A 16-hex-digit FNV-1a hash of the canonical text.
#[must_use]
pub fn flow_cal_fingerprint(profile: &Profile) -> String {
    let mut key = format!("n={}", profile.steps.len());
    for step in &profile.steps {
        let pump = match step.pump {
            Pump::Pressure => 'P',
            Pump::Flow => 'F',
        };
        let _ = write!(key, ";{pump}{:.2}", step.target);
        if let Some(l) = step.limiter {
            let _ = write!(key, "L{:.2}/{:.2}", l.value, l.range);
        }
    }
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in key.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

/// Arithmetic mean; `None` when empty.
fn mean(values: impl Iterator<Item = f32>) -> Option<f32> {
    let (sum, n) = values.fold((0.0_f64, 0_u32), |(s, n), v| (s + f64::from(v), n + 1));
    #[allow(clippy::cast_possible_truncation)]
    (n > 0).then(|| (sum / f64::from(n)) as f32)
}

/// Sort-then-middle median, averaging the middle two on an even count.
fn median(values: &[f32]) -> Option<f32> {
    if values.is_empty() {
        return None;
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(f32::total_cmp);
    let n = sorted.len();
    Some(if n.is_multiple_of(2) {
        f32::midpoint(sorted[n / 2 - 1], sorted[n / 2])
    } else {
        sorted[n / 2]
    })
}

/// Each sample's dp/dt, bar/s: the backward difference, smoothed by a
/// 3-sample centred average (fewer at the ends).
fn smoothed_dp_dt(samples: &[FlowCalSample]) -> Vec<f32> {
    let raw: Vec<f32> = (0..samples.len())
        .map(|i| {
            if i == 0 {
                return 0.0;
            }
            let dt = samples[i].elapsed_s - samples[i - 1].elapsed_s;
            if dt > 0.0 {
                (samples[i].pressure - samples[i - 1].pressure) / dt
            } else {
                0.0
            }
        })
        .collect();
    (0..raw.len())
        .map(|i| {
            let lo = i.saturating_sub(1);
            let hi = (i + 1).min(raw.len() - 1);
            mean(raw[lo..=hi].iter().copied()).unwrap_or(0.0)
        })
        .collect()
}

/// Whether sample `s` (with smoothed dp/dt `dp_dt`) may sit in a steady
/// window that ends before `stop_at_s`.
fn steady_sample(s: &FlowCalSample, dp_dt: f32, stop_at_s: Option<f32>) -> bool {
    let Some(wf) = s.weight_flow else {
        return false;
    };
    let ratio = s.machine_flow / wf;
    s.elapsed_s >= WINDOW_EARLIEST_S
        && stop_at_s.is_none_or(|stop| s.elapsed_s < stop)
        && dp_dt.abs() <= MAX_DP_DT_BAR_S
        && s.pressure >= MIN_PRESSURE_BAR
        && wf > MIN_WEIGHT_FLOW_G_S
        && s.machine_flow > MIN_MACHINE_FLOW_ML_S
        && ratio.is_finite()
        && (FLOW_RATIO_MIN..=FLOW_RATIO_MAX).contains(&ratio)
        && s.scale_age_s.is_none_or(|age| age <= MAX_SCALE_AGE_S)
}

/// The steady window's sample range: the longest run of steady samples
/// (by span, then by count, then the earliest) that lasts at least 1.5 s and
/// holds at least 7 samples. Samples from 10 s into the pour, before
/// `stop_at_s` (the stop command, seconds since flow began). A recorded shot
/// already ends before the Ending substate.
#[must_use]
pub fn find_steady_window(
    samples: &[FlowCalSample],
    stop_at_s: Option<f32>,
) -> Option<Range<usize>> {
    let dp_dt = smoothed_dp_dt(samples);
    let mut best: Option<(f32, usize, Range<usize>)> = None;
    let mut i = 0;
    while i < samples.len() {
        if !steady_sample(&samples[i], dp_dt[i], stop_at_s) {
            i += 1;
            continue;
        }
        let start = i;
        while i < samples.len() && steady_sample(&samples[i], dp_dt[i], stop_at_s) {
            i += 1;
        }
        let count = i - start;
        let span = samples[i - 1].elapsed_s - samples[start].elapsed_s;
        if count < WINDOW_MIN_SAMPLES || span < WINDOW_MIN_S {
            continue;
        }
        let longer = best
            .as_ref()
            .is_none_or(|(s, c, _)| span > *s || (span == *s && count > *c));
        if longer {
            best = Some((span, count, start..i));
        }
    }
    best.map(|(_, _, range)| range)
}

/// The means over `window`.
fn window_stats(samples: &[FlowCalSample], window: Range<usize>) -> SteadyWindow {
    let w = &samples[window];
    SteadyWindow {
        start: w.first().map_or(0.0, |s| s.elapsed_s),
        end: w.last().map_or(0.0, |s| s.elapsed_s),
        mean_p: mean(w.iter().map(|s| s.pressure)).unwrap_or(0.0),
        mean_mf: mean(w.iter().map(|s| s.machine_flow)).unwrap_or(0.0),
        mean_wf: mean(w.iter().filter_map(|s| s.weight_flow)).unwrap_or(0.0),
    }
}

/// What the estimator found for one shot.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Estimate {
    /// The ideal multiplier, or why there is none.
    pub result: Result<f32, FlowCalRejection>,
    /// The steady window, when one was found.
    pub window: Option<SteadyWindow>,
}

/// The per-shot estimator: find the steady window, check the frames it
/// touches, and take `ideal = c_shot × mean(wf) / (density × mean(mf))`
/// within the ratio guard. `frames` are the profile's ([`frame_specs`]);
/// `density` is [`CUP_DENSITY`] outside tests.
#[must_use]
pub fn estimate(
    samples: &[FlowCalSample],
    frames: &[FrameSpec],
    c_shot: f32,
    density: f32,
    stop_at_s: Option<f32>,
) -> Estimate {
    let Some(range) = find_steady_window(samples, stop_at_s) else {
        return Estimate {
            result: Err(FlowCalRejection::NoSteadyWindow),
            window: None,
        };
    };
    let window = window_stats(samples, range.clone());
    let reject = |why| Estimate {
        result: Err(why),
        window: Some(window),
    };
    let in_window = &samples[range];
    let mut touched: Vec<u8> = in_window.iter().map(|s| s.frame).collect();
    touched.sort_unstable();
    touched.dedup();
    let specs: Option<Vec<(u8, FrameSpec)>> = touched
        .iter()
        .map(|&f| frames.get(usize::from(f)).map(|spec| (f, *spec)))
        .collect();
    let Some(specs) = specs else {
        return reject(FlowCalRejection::MixedFrames);
    };
    let all_flow = specs.iter().all(|(_, s)| s.pump == Pump::Flow);
    let all_pressure = specs.iter().all(|(_, s)| s.pump == Pump::Pressure);
    if !all_flow && !all_pressure {
        return reject(FlowCalRejection::MixedFrames);
    }
    if all_flow {
        for (frame, spec) in &specs {
            let frame_mf = mean(
                in_window
                    .iter()
                    .filter(|s| s.frame == *frame)
                    .map(|s| s.machine_flow),
            )
            .unwrap_or(0.0);
            if frame_mf < (1.0 - FLOW_UNDERSHOOT) * spec.target {
                return reject(FlowCalRejection::OffTarget);
            }
        }
    }
    let ideal = c_shot * window.mean_wf / (density * window.mean_mf);
    let ratio = ideal / c_shot;
    if !ratio.is_finite() || !(GUARD_MIN..=GUARD_MAX).contains(&ratio) {
        return reject(FlowCalRejection::RatioOutsideGuard);
    }
    Estimate {
        result: Ok(ideal),
        window: Some(window),
    }
}

/// Whether the settled weight is far enough under the weight at the stop to
/// say the cup moved ([`STREAM_FORCE_G`]).
#[must_use]
pub fn cup_moved(settled_g: f32, weight_at_stop_g: f32) -> bool {
    settled_g < weight_at_stop_g - STREAM_FORCE_G
}

/// A row's result: the ideal multiplier, or why there is none.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RowOutcome {
    /// The shot's ideal multiplier.
    Ideal(f32),
    /// Why the shot gives none.
    Rejection(FlowCalRejection),
}

/// One shot in the ledger.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LedgerRow {
    /// The stored shot's id.
    pub shot_id: String,
    /// The order rows were added in, per machine (set by
    /// [`FlowCalibrationState::append`]).
    #[serde(default)]
    pub seq: u64,
    /// The profile's library id, when known.
    pub profile_id: Option<String>,
    /// [`flow_cal_fingerprint`] of the profile that ran, when known.
    pub profile_fingerprint: Option<String>,
    /// The profile's beverage type.
    pub beverage_type: BeverageType,
    /// The DE1's firmware build, when known.
    pub fw_build: Option<u32>,
    /// The scale's label, when one was connected.
    pub scale_model: Option<String>,
    /// The multiplier the shot ran with (`C_shot`), when known.
    pub c_shot: Option<f32>,
    /// [`RULE_VERSION`] when the row was made.
    pub rule_version: u32,
    /// `ideal` or `rejection`.
    #[serde(flatten)]
    pub outcome: RowOutcome,
    /// The steady window, when one was found.
    pub window: Option<SteadyWindow>,
    /// The water that reached the puck, ml (`counts_toward_cup` samples
    /// only).
    pub v_cup_ml: f32,
    /// The settled cup weight, grams.
    pub settled_g: Option<f32>,
    /// The dose, grams.
    pub dose_g: Option<f32>,
    /// Whether a trusted scale weighed the whole shot.
    pub scale_trusted_whole_shot: bool,
}

impl LedgerRow {
    /// The ideal multiplier, for an accepted row.
    #[must_use]
    pub fn ideal(&self) -> Option<f32> {
        match self.outcome {
            RowOutcome::Ideal(v) => Some(v),
            RowOutcome::Rejection(_) => None,
        }
    }

    /// The rejection, for a rejected row.
    #[must_use]
    pub fn rejection(&self) -> Option<FlowCalRejection> {
        match self.outcome {
            RowOutcome::Ideal(_) => None,
            RowOutcome::Rejection(why) => Some(why),
        }
    }

    /// Turn the row into a rejection (a replay or a mirror found out when the
    /// shot is stored). The window stays as measured.
    pub fn reject(&mut self, why: FlowCalRejection) {
        self.outcome = RowOutcome::Rejection(why);
    }

    /// The batch key: rows share a batch only when all of it matches. `None`
    /// for a row that can't count (rejected, or no multiplier, profile or
    /// fingerprint).
    fn batch_key(&self) -> Option<BatchKey<'_>> {
        self.ideal()?;
        Some(BatchKey {
            profile_id: self.profile_id.as_deref()?,
            c_milli: milli(self.c_shot?),
            fingerprint: self.profile_fingerprint.as_deref()?,
            fw_build: self.fw_build,
            rule_version: self.rule_version,
        })
    }
}

/// A multiplier in thousandths, the DE1's own resolution, so equal
/// read-backs compare equal.
#[allow(clippy::cast_possible_truncation)]
fn milli(c: f32) -> i64 {
    (f64::from(c) * 1000.0).round() as i64
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct BatchKey<'a> {
    profile_id: &'a str,
    c_milli: i64,
    fingerprint: &'a str,
    fw_build: Option<u32>,
    rule_version: u32,
}

/// How a scale did over a shot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScaleVerdict {
    /// A trusted scale weighed the whole shot.
    Trusted,
    /// It didn't, and why.
    Rejected(FlowCalRejection),
}

/// Everything [`evaluate_shot`] reads about one shot.
#[derive(Debug, Clone)]
pub struct ShotFlowCalInput<'a> {
    /// The profile that ran (the effective one), when known.
    pub profile: Option<&'a Profile>,
    /// Its library id, when known.
    pub profile_id: Option<String>,
    /// Its beverage type.
    pub beverage_type: BeverageType,
    /// The DE1's firmware build.
    pub fw_build: Option<u32>,
    /// The scale's label.
    pub scale_model: Option<String>,
    /// The multiplier the shot ran with.
    pub c_shot: Option<f32>,
    /// The recorded samples.
    pub samples: &'a [TimedSample],
    /// When the stop command went out, seconds since flow began.
    pub stop_at_s: Option<f32>,
    /// How the scale did.
    pub scale: ScaleVerdict,
    /// The core saw the whole shot: no estimated stop, no unseen start, not
    /// a mirror.
    pub fully_recorded: bool,
    /// The water that reached the puck, ml.
    pub v_cup_ml: f32,
    /// The settled cup weight, grams.
    pub settled_g: Option<f32>,
    /// The cup weight when the pump stopped, grams.
    pub weight_at_stop_g: Option<f32>,
    /// The dose, grams.
    pub dose_g: Option<f32>,
}

/// One shot's ledger row (its `shot_id` empty, for the caller to fill), or
/// `None` for a cleaning or calibration run, which is no shot. Rejections in
/// order: not fully recorded, the scale, an unknown multiplier, the cup
/// moving, then the estimator's own.
#[must_use]
pub fn evaluate_shot(input: &ShotFlowCalInput<'_>) -> Option<LedgerRow> {
    if matches!(
        input.beverage_type,
        BeverageType::Cleaning | BeverageType::Calibrate
    ) {
        return None;
    }
    let mut window = None;
    let outcome = (|| {
        let Some(profile) = input.profile.filter(|_| input.fully_recorded) else {
            return RowOutcome::Rejection(FlowCalRejection::NotFullyRecorded);
        };
        if let ScaleVerdict::Rejected(why) = input.scale {
            return RowOutcome::Rejection(why);
        }
        let Some(c_shot) = input.c_shot.filter(|c| c.is_finite() && *c > 0.0) else {
            return RowOutcome::Rejection(FlowCalRejection::MultiplierUnknown);
        };
        if let (Some(settled), Some(at_stop)) = (input.settled_g, input.weight_at_stop_g)
            && cup_moved(settled, at_stop)
        {
            return RowOutcome::Rejection(FlowCalRejection::CupMoved);
        }
        let samples: Vec<FlowCalSample> = input
            .samples
            .iter()
            .map(FlowCalSample::from_timed)
            .collect();
        let est = estimate(
            &samples,
            &frame_specs(profile),
            c_shot,
            CUP_DENSITY,
            input.stop_at_s,
        );
        window = est.window;
        match est.result {
            Ok(ideal) => RowOutcome::Ideal(ideal),
            Err(why) => RowOutcome::Rejection(why),
        }
    })();
    Some(LedgerRow {
        shot_id: String::new(),
        seq: 0,
        profile_id: input.profile_id.clone(),
        profile_fingerprint: input.profile.map(flow_cal_fingerprint),
        beverage_type: input.beverage_type,
        fw_build: input.fw_build,
        scale_model: input.scale_model.clone(),
        c_shot: input.c_shot,
        rule_version: RULE_VERSION,
        outcome,
        window,
        v_cup_ml: input.v_cup_ml,
        settled_g: input.settled_g,
        dose_g: input.dose_g,
        scale_trusted_whole_shot: input.scale == ScaleVerdict::Trusted,
    })
}

/// The value a batch suggests from its `median`, the multiplier `c` its rows
/// ran with, and whether it is the profile's first update.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchUpdate {
    /// The batch's median ideal.
    pub median: f32,
    /// The multiplier its rows ran with.
    pub c: f32,
    /// The post-EMA, clamped value.
    pub value: f32,
    /// Whether `value` is more than 3 % away from `c`.
    pub change: bool,
}

/// The multiplier range a batch may suggest on firmware `fw_build`.
#[must_use]
pub fn clamp_range(fw_build: Option<u32>) -> (f32, f32) {
    match fw_build {
        Some(build) if build >= WIDE_CLAMP_BUILD => (CLAMP_MIN, CLAMP_MAX_WIDE),
        _ => (CLAMP_MIN, CLAMP_MAX_NARROW),
    }
}

/// A batch's update: the median on a profile's first update, else
/// `0.5 × median + 0.5 × c`; clamped to [`clamp_range`]; a change only when
/// more than 3 % from `c`, after the EMA.
#[must_use]
pub fn batch_update(median: f32, c: f32, first: bool, fw_build: Option<u32>) -> BatchUpdate {
    let raw = if first {
        median
    } else {
        EMA_WEIGHT * median + (1.0 - EMA_WEIGHT) * c
    };
    let (lo, hi) = clamp_range(fw_build);
    let value = raw.clamp(lo, hi);
    BatchUpdate {
        median,
        c,
        value,
        change: (value - c).abs() > DEADBAND * c,
    }
}

/// A profile's last completed batch on a machine.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileCheck {
    /// The `seq` of the batch's newest row: the next batch takes only newer
    /// rows.
    pub through_seq: u64,
    /// Batches completed for the profile.
    pub count: u32,
    /// The last batch's update.
    pub last: BatchUpdate,
}

/// What the ledger says about one shot (§9.6.6).
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShotNote {
    /// It counted toward its profile's calibration.
    pub counted: bool,
    /// Why not, when it didn't.
    pub reason: Option<FlowCalRejection>,
    /// Its place in its batch, 1 to [`BATCH_SIZE`], when it counted.
    pub position: Option<u32>,
    /// The check it completed, when it was the profile's last one.
    pub check: Option<BatchUpdate>,
}

/// The batch a profile is gathering now (derived from the rows).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingBatch {
    /// Accepted rows in it so far, below [`BATCH_SIZE`].
    pub rows: usize,
    /// Their median ideal.
    pub median: Option<f32>,
    /// The update it would make now.
    pub update: Option<BatchUpdate>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", from = "StoredMachineLedger")]
struct MachineLedger {
    /// Newest last, at most [`LEDGER_ROWS_PER_MACHINE`]. Read row by row: a
    /// row this build can't read (a newer rejection reason or beverage type,
    /// after a downgrade) is skipped, never the whole ledger.
    rows: Vec<LedgerRow>,
    /// The next row's `seq`.
    next_seq: u64,
    /// Each profile's last check. Read entry by entry, as the rows are: a
    /// check this build can't read is skipped, never the whole ledger (#697),
    /// and its profile's stored rows are held out of batches (#970).
    checks: BTreeMap<String, ProfileCheck>,
    /// Per profile, the first `seq` a batch may take after a relearn.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    floors: BTreeMap<String, u64>,
    /// The machine's write state (#674).
    #[serde(skip_serializing_if = "MachineControl::is_untouched")]
    control: MachineControl,
}

/// A machine's ledger as stored: the rows and checks are read entry by entry.
#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct StoredMachineLedger {
    #[serde(deserialize_with = "readable_rows")]
    rows: Vec<LedgerRow>,
    next_seq: u64,
    checks: BTreeMap<String, serde_json::Value>,
    floors: BTreeMap<String, u64>,
    control: MachineControl,
}

impl From<StoredMachineLedger> for MachineLedger {
    /// A check this build can't read (a newer build's, after a downgrade) is
    /// skipped. Without it, the profile's rows it covered would batch again
    /// and could write the flow multiplier a second time, so a floor at the
    /// next `seq` holds every stored row of that profile out of batches; the
    /// next batch takes only shots made from now on (#970).
    fn from(stored: StoredMachineLedger) -> Self {
        let mut ledger = Self {
            rows: stored.rows,
            next_seq: stored.next_seq,
            checks: BTreeMap::new(),
            floors: stored.floors,
            control: stored.control,
        };
        for (id, check) in stored.checks {
            if let Ok(check) = serde_json::from_value(check) {
                ledger.checks.insert(id, check);
            } else {
                // A floor is never past `next_seq`.
                ledger.floors.insert(id, ledger.next_seq);
            }
        }
        ledger
    }
}

/// The rows of a ledger that read, skipping any that don't.
fn readable_rows<'de, D>(deserializer: D) -> Result<Vec<LedgerRow>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let raw = Vec::<serde_json::Value>::deserialize(deserializer)?;
    Ok(raw
        .into_iter()
        .filter_map(|row| serde_json::from_value(row).ok())
        .collect())
}

impl MachineLedger {
    /// Merge `older`'s rows that this ledger doesn't have (by shot id) in
    /// before its own, as far as the row cap leaves room, newest kept. This
    /// ledger's checks, floors and write state stay; the merged rows are
    /// renumbered below its own, and a floor keeps every batch to this
    /// ledger's rows, so a merge never completes a batch and never writes
    /// (#697). They count everywhere else rows do: the retention fit, the
    /// blind bound, a shot's note.
    fn merge_older(&mut self, older: Self) {
        let mut merged: Vec<LedgerRow> = older
            .rows
            .into_iter()
            .filter(|r| !self.rows.iter().any(|o| o.shot_id == r.shot_id))
            .collect();
        let room = LEDGER_ROWS_PER_MACHINE.saturating_sub(self.rows.len());
        merged.drain(..merged.len().saturating_sub(room));
        if merged.is_empty() {
            return;
        }
        let k = merged.len() as u64;
        for row in &mut self.rows {
            row.seq += k;
        }
        self.next_seq += k;
        for check in self.checks.values_mut() {
            check.through_seq += k;
        }
        for floor in self.floors.values_mut() {
            *floor += k;
        }
        for profile in self.control.profiles.values_mut() {
            if let Some(seq) = profile.applied_seq.as_mut() {
                *seq += k;
            }
        }
        for (seq, row) in (0..).zip(merged.iter_mut()) {
            row.seq = seq;
            if let Some(key) = row.batch_key() {
                let floor = self.floors.entry(key.profile_id.to_owned()).or_insert(k);
                *floor = (*floor).max(k);
            }
        }
        merged.append(&mut self.rows);
        self.rows = merged;
    }

    /// The accepted rows of `profile_id` after its last check, newest first,
    /// cut at the first that doesn't share the newest one's batch key.
    fn batch_rows(&self, profile_id: &str) -> Vec<&LedgerRow> {
        let after = self.checks.get(profile_id).map(|c| c.through_seq);
        let floor = self.floors.get(profile_id).copied();
        let mut key = None;
        let mut rows = Vec::new();
        for row in self.rows.iter().rev() {
            if after.is_some_and(|seq| row.seq <= seq) || floor.is_some_and(|f| row.seq < f) {
                break;
            }
            let Some(k) = row.batch_key().filter(|k| k.profile_id == profile_id) else {
                continue;
            };
            if *key.get_or_insert(k) != k {
                break;
            }
            rows.push(row);
        }
        rows
    }

    /// The update `rows` (one batch, newest first) would make.
    fn update_for(&self, profile_id: &str, rows: &[&LedgerRow]) -> Option<BatchUpdate> {
        let newest = rows.first()?;
        let ideals: Vec<f32> = rows.iter().filter_map(|r| r.ideal()).collect();
        let first = !self.checks.contains_key(profile_id);
        Some(batch_update(
            median(&ideals)?,
            newest.c_shot?,
            first,
            newest.fw_build,
        ))
    }
}

/// The flow-calibration ledger, keyed by DE1 serial. Persist it as an opaque
/// JSON blob ([`load_json`](Self::load_json) /
/// `serde_json::to_string`). Never written to the DE1, synced, or exported
/// with a profile.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FlowCalibrationState {
    machines: BTreeMap<String, MachineLedger>,
}

impl FlowCalibrationState {
    /// Parse a persisted blob, as
    /// [`SawLearningModel::load_json`](crate::saw_learning::SawLearningModel::load_json)
    /// does: nothing stored is `Absent`, and a blob that doesn't parse starts
    /// fresh and comes back as `Corrupt` for the shell to keep aside.
    #[must_use]
    pub fn load_json(json: Option<&str>) -> (Self, SawModelLoad) {
        let Some(raw) = json.filter(|j| !j.trim().is_empty()) else {
            return (Self::default(), SawModelLoad::Absent);
        };
        match serde_json::from_str::<Self>(raw) {
            Ok(state) => (state, SawModelLoad::Loaded),
            Err(e) => (
                Self::default(),
                SawModelLoad::Corrupt {
                    raw: raw.to_owned(),
                    error: e.to_string(),
                },
            ),
        }
    }

    /// Merge a restored backup's ledger into this one (a restore's merge,
    /// #697): a machine only the backup has comes over whole; for one both
    /// have, the backup's rows this ledger lacks join it as older rows that
    /// never complete a batch ([`MachineLedger::merge_older`]). This
    /// ledger's checks and write state stay.
    pub fn merge(&mut self, backup: Self) {
        for (serial, theirs) in backup.machines {
            match self.machines.entry(serial) {
                std::collections::btree_map::Entry::Vacant(e) => {
                    e.insert(theirs);
                }
                std::collections::btree_map::Entry::Occupied(mut e) => {
                    e.get_mut().merge_older(theirs);
                }
            }
        }
    }

    /// The blob to persist.
    #[must_use]
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| "{}".to_owned())
    }

    /// Add `row` to machine `serial`'s ledger: dropped when a row with its
    /// shot id is there already, else numbered, appended and trimmed to the
    /// last [`LEDGER_ROWS_PER_MACHINE`]. When it completes a batch, that is
    /// the profile's check: its update comes back, and the next batch starts
    /// after it.
    pub fn append(&mut self, serial: u32, mut row: LedgerRow) -> Option<BatchUpdate> {
        let ledger = self.machines.entry(serial.to_string()).or_default();
        if ledger.rows.iter().any(|r| r.shot_id == row.shot_id) {
            return None;
        }
        row.seq = ledger.next_seq;
        ledger.next_seq += 1;
        let profile_id = row.batch_key().map(|k| k.profile_id.to_owned());
        ledger.rows.push(row);
        let excess = ledger.rows.len().saturating_sub(LEDGER_ROWS_PER_MACHINE);
        ledger.rows.drain(..excess);
        let profile_id = profile_id?;
        let rows = ledger.batch_rows(&profile_id);
        if rows.len() < BATCH_SIZE {
            return None;
        }
        let update = ledger.update_for(&profile_id, &rows)?;
        let through_seq = rows[0].seq;
        let count = ledger.checks.get(&profile_id).map_or(0, |c| c.count) + 1;
        ledger.checks.insert(
            profile_id,
            ProfileCheck {
                through_seq,
                count,
                last: update,
            },
        );
        Some(update)
    }

    /// Machine `serial`'s rows, oldest first.
    #[must_use]
    pub fn rows(&self, serial: u32) -> &[LedgerRow] {
        self.machines
            .get(&serial.to_string())
            .map_or(&[], |l| l.rows.as_slice())
    }

    /// The batch `profile_id` is gathering on machine `serial`.
    #[must_use]
    pub fn pending_batch(&self, serial: u32, profile_id: &str) -> PendingBatch {
        let Some(ledger) = self.machines.get(&serial.to_string()) else {
            return PendingBatch {
                rows: 0,
                median: None,
                update: None,
            };
        };
        let rows = ledger.batch_rows(profile_id);
        let ideals: Vec<f32> = rows.iter().filter_map(|r| r.ideal()).collect();
        PendingBatch {
            rows: rows.len(),
            median: median(&ideals),
            update: ledger.update_for(profile_id, &rows),
        }
    }

    /// `profile_id`'s last check on machine `serial`.
    #[must_use]
    pub fn last_check(&self, serial: u32, profile_id: &str) -> Option<ProfileCheck> {
        self.machines
            .get(&serial.to_string())?
            .checks
            .get(profile_id)
            .copied()
    }

    /// Machine `serial`'s write state, if it has one.
    #[must_use]
    pub fn control(&self, serial: u32) -> Option<&MachineControl> {
        self.machines.get(&serial.to_string()).map(|l| &l.control)
    }

    /// Machine `serial`'s write state, made when missing.
    pub fn control_mut(&mut self, serial: u32) -> &mut MachineControl {
        &mut self.machines.entry(serial.to_string()).or_default().control
    }

    /// `profile_id`'s last check on machine `serial` when it suggests a
    /// change: its newest row's `seq` and its update.
    #[must_use]
    pub fn waiting_check(&self, serial: u32, profile_id: &str) -> Option<(u64, BatchUpdate)> {
        self.last_check(serial, profile_id)
            .filter(|c| c.last.change)
            .map(|c| (c.through_seq, c.last))
    }

    /// Start `profile_id`'s batches over on machine `serial` (a relearn):
    /// older rows no longer count, and the next batch is a first update.
    pub fn restart_batches(&mut self, serial: u32, profile_id: &str) {
        let ledger = self.machines.entry(serial.to_string()).or_default();
        ledger.checks.remove(profile_id);
        ledger.floors.insert(profile_id.to_owned(), ledger.next_seq);
    }

    /// The `seq` machine `serial`'s next row gets.
    #[must_use]
    pub fn next_seq(&self, serial: u32) -> u64 {
        self.machines
            .get(&serial.to_string())
            .map_or(0, |ledger| ledger.next_seq)
    }

    /// Whether `profile_id` has an accepted row on machine `serial` (a
    /// qualifying shot).
    #[must_use]
    pub fn has_accepted_rows(&self, serial: u32, profile_id: &str) -> bool {
        self.rows(serial)
            .iter()
            .any(|r| r.profile_id.as_deref() == Some(profile_id) && r.ideal().is_some())
    }

    /// `profile_id`'s newest row on machine `serial`.
    #[must_use]
    pub fn last_row(&self, serial: u32, profile_id: &str) -> Option<&LedgerRow> {
        self.rows(serial)
            .iter()
            .rev()
            .find(|r| r.profile_id.as_deref() == Some(profile_id))
    }

    /// What the ledger says about one shot, for its detail line (§9.6.6):
    /// whether it counted, why not, and its place in its profile's batch.
    /// Looked up on every machine (the detail may open with no DE1
    /// connected). `None` when no row has `shot_id` (trimmed, or never
    /// measured). The place is derived by walking the profile's kept rows
    /// as the batch rule does, so after the 200-row trim it can start a
    /// batch late.
    #[must_use]
    pub fn shot_note(&self, shot_id: &str) -> Option<ShotNote> {
        let (ledger, row) = self
            .machines
            .values()
            .find_map(|l| l.rows.iter().find(|r| r.shot_id == shot_id).map(|r| (l, r)))?;
        let Some(key) = row.batch_key() else {
            return Some(ShotNote {
                counted: false,
                reason: row.rejection(),
                position: None,
                check: None,
            });
        };
        let profile_id = key.profile_id;
        // A relearn starts the batches over from its floor; a shot before it
        // is placed in the batches before.
        let floor = ledger
            .floors
            .get(profile_id)
            .copied()
            .filter(|f| row.seq >= *f);
        let mut current: Option<BatchKey<'_>> = None;
        let mut count = 0_u32;
        for r in &ledger.rows {
            if floor.is_some_and(|f| r.seq < f) {
                continue;
            }
            let Some(k) = r.batch_key().filter(|k| k.profile_id == profile_id) else {
                continue;
            };
            if current != Some(k) {
                current = Some(k);
                count = 0;
            }
            count += 1;
            if r.seq == row.seq {
                break;
            }
            if count == u32::try_from(BATCH_SIZE).unwrap_or(u32::MAX) {
                current = None;
                count = 0;
            }
        }
        let check = ledger
            .checks
            .get(profile_id)
            .filter(|c| c.through_seq == row.seq)
            .map(|c| c.last);
        Some(ShotNote {
            counted: true,
            reason: None,
            position: Some(count),
            check,
        })
    }

    /// Why `profile_id` can't learn on machine `serial`: after
    /// [`BATCH_SIZE`] rejected rows in a row (Decenza's cumulative marker,
    /// `maincontroller.cpp:3565-3567`), the most frequent reason among
    /// them, the newest on a tie.
    #[must_use]
    pub fn cant_learn(&self, serial: u32, profile_id: &str) -> Option<FlowCalRejection> {
        let run: Vec<FlowCalRejection> = self
            .rows(serial)
            .iter()
            .rev()
            .filter(|r| r.profile_id.as_deref() == Some(profile_id))
            .map_while(LedgerRow::rejection)
            .collect();
        if run.len() < BATCH_SIZE {
            return None;
        }
        let count = |why: FlowCalRejection| run.iter().filter(|r| **r == why).count();
        // `run` is newest first: `max_by_key` keeps the last maximum, so
        // walk it oldest first to keep the newest on a tie.
        run.iter().rev().copied().max_by_key(|why| count(*why))
    }
}

#[cfg(test)]
#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::profile::{Limiter, ProfileStep};

    /// Decenza's cup density.
    const DECENZA_RHO: f32 = 0.963;

    fn spec(pump: Pump, target: f32) -> FrameSpec {
        FrameSpec { pump, target }
    }

    /// A steady pour at 10 Hz from 0 to `secs`: 9 bar, `mf` ml/s from the
    /// machine and `wf` g/s on the scale, all in `frame`.
    fn steady(secs: f32, mf: f32, wf: f32, frame: u8) -> Vec<FlowCalSample> {
        (0..=(secs * 10.0) as u32)
            .map(|i| FlowCalSample {
                elapsed_s: i as f32 / 10.0,
                pressure: 9.0,
                machine_flow: mf,
                weight_flow: Some(wf),
                scale_age_s: Some(0.1),
                frame,
            })
            .collect()
    }

    fn ideal(est: Estimate) -> f32 {
        est.result.expect("an ideal")
    }

    #[test]
    fn fixed_point_returns_c() {
        // Weight flow equal to machine flow × ρ: the multiplier is right.
        for rho in [CUP_DENSITY, DECENZA_RHO] {
            for c in [0.8, 1.0, 1.25] {
                let samples = steady(20.0, 2.0, 2.0 * rho, 0);
                let est = estimate(&samples, &[spec(Pump::Pressure, 9.0)], c, rho, None);
                assert!((ideal(est) - c).abs() < 1e-5, "ρ {rho}, C {c}");
            }
        }
    }

    #[test]
    fn decenza_numbers_reproduce_with_its_density() {
        // 1.9 g/s on the scale against 2.0 ml/s reported at C = 1.0:
        // 1.0 × 1.9 / (0.963 × 2.0) = 0.98650…
        let samples = steady(20.0, 2.0, 1.9, 0);
        let est = estimate(
            &samples,
            &[spec(Pump::Pressure, 9.0)],
            1.0,
            DECENZA_RHO,
            None,
        );
        assert!((ideal(est) - 0.986_5).abs() < 1e-3);
    }

    #[test]
    fn pressure_profile_ideal_is_invariant() {
        // The DE1 reports flow scaled by its multiplier: the same real flow
        // reads C × base. On a pressure frame the real flow doesn't change
        // with C, so the ideal doesn't either.
        let base = 2.0;
        let wf = 1.9;
        let ideals: Vec<f32> = [0.8_f32, 1.0, 1.2]
            .iter()
            .map(|&c| {
                let samples = steady(20.0, c * base, wf, 0);
                ideal(estimate(
                    &samples,
                    &[spec(Pump::Pressure, 9.0)],
                    c,
                    1.0,
                    None,
                ))
            })
            .collect();
        for v in &ideals {
            assert!((v - ideals[0]).abs() < 1e-5, "{ideals:?}");
        }
    }

    #[test]
    fn undershoot_skips_overshoot_passes() {
        let frames = [spec(Pump::Flow, 2.0)];
        // 1.79 ml/s against 2.0: more than 10 % under.
        let under = steady(20.0, 1.79, 1.79, 0);
        assert_eq!(
            estimate(&under, &frames, 1.0, 1.0, None).result,
            Err(FlowCalRejection::OffTarget)
        );
        // 1.81 is inside 10 %.
        let near = steady(20.0, 1.81, 1.81, 0);
        assert!(estimate(&near, &frames, 1.0, 1.0, None).result.is_ok());
        // Over the target passes, however far.
        let over = steady(20.0, 3.0, 3.0, 0);
        assert!(estimate(&over, &frames, 1.0, 1.0, None).result.is_ok());
    }

    #[test]
    fn mixed_frames_skip() {
        let mut samples = steady(20.0, 2.0, 2.0, 0);
        for s in samples.iter_mut().filter(|s| s.elapsed_s >= 15.0) {
            s.frame = 1;
        }
        let mixed = [spec(Pump::Pressure, 9.0), spec(Pump::Flow, 2.0)];
        assert_eq!(
            estimate(&samples, &mixed, 1.0, 1.0, None).result,
            Err(FlowCalRejection::MixedFrames)
        );
        // Two flow frames, both on target, are fine.
        let flows = [spec(Pump::Flow, 2.0), spec(Pump::Flow, 2.0)];
        assert!(estimate(&samples, &flows, 1.0, 1.0, None).result.is_ok());
        // A frame the profile doesn't have can't be classified.
        let short = [spec(Pump::Pressure, 9.0)];
        assert_eq!(
            estimate(&samples, &short, 1.0, 1.0, None).result,
            Err(FlowCalRejection::MixedFrames)
        );
    }

    #[test]
    fn ratio_guard_edges() {
        let frames = [spec(Pump::Pressure, 9.0)];
        let at = |ratio: f32| estimate(&steady(20.0, 2.0, 2.0 * ratio, 0), &frames, 1.0, 1.0, None);
        assert!(at(0.742).result.is_ok());
        assert!(at(1.332).result.is_ok());
        assert_eq!(at(0.739).result, Err(FlowCalRejection::RatioOutsideGuard));
        assert_eq!(at(1.335).result, Err(FlowCalRejection::RatioOutsideGuard));
        // The window is still recorded on a guarded row.
        assert!(at(1.335).window.is_some());
    }

    #[test]
    fn longest_window_after_10_s() {
        // Steady from 0 to 30 s, broken by a pressure ramp at 18–19 s: the
        // window is the longer 19–30 s run, and never before 10 s.
        let mut samples = steady(30.0, 2.0, 2.0, 0);
        for s in samples
            .iter_mut()
            .filter(|s| (18.0..19.0).contains(&s.elapsed_s))
        {
            s.pressure = 9.0 + (s.elapsed_s - 18.0) * 20.0;
        }
        let range = find_steady_window(&samples, None).expect("a window");
        let start = samples[range.start].elapsed_s;
        let end = samples[range.end - 1].elapsed_s;
        assert!(start >= 19.0, "starts at {start}");
        assert!((end - 30.0).abs() < 1e-3, "ends at {end}");
        // A whole steady shot starts its window at 10 s.
        let whole = steady(20.0, 2.0, 2.0, 0);
        let range = find_steady_window(&whole, None).expect("a window");
        assert!((whole[range.start].elapsed_s - 10.0).abs() < 1e-3);
    }

    #[test]
    fn window_needs_1_5_s_and_7_samples() {
        // 10.0–11.4 s: 15 samples but 1.4 s.
        let short_span = steady(11.4, 2.0, 2.0, 0);
        assert_eq!(find_steady_window(&short_span, None), None);
        // 10.0–11.5 s at 10 Hz: 16 samples, 1.5 s.
        let enough = steady(11.5, 2.0, 2.0, 0);
        assert!(find_steady_window(&enough, None).is_some());
        // 1.5 s at 4 Hz is 7 samples; at a sample every 0.3 s it's 6.
        let sparse = |dt: f32| -> Vec<FlowCalSample> {
            (0..)
                .map(|i| 10.0 + i as f32 * dt)
                .take_while(|t| *t <= 11.5 + 1e-4)
                .map(|t| FlowCalSample {
                    elapsed_s: t,
                    ..steady(0.0, 2.0, 2.0, 0)[0]
                })
                .collect()
        };
        assert_eq!(sparse(0.25).len(), 7);
        assert!(find_steady_window(&sparse(0.25), None).is_some());
        assert_eq!(sparse(0.3).len(), 6);
        assert_eq!(find_steady_window(&sparse(0.3), None), None);
    }

    #[test]
    fn window_ends_before_ending() {
        // The stop command at 15 s: nothing from 15 s counts.
        let samples = steady(30.0, 2.0, 2.0, 0);
        let range = find_steady_window(&samples, Some(15.0)).expect("a window");
        assert!(samples[range.end - 1].elapsed_s < 15.0);
        // A stop before 11.5 s leaves no window.
        assert_eq!(find_steady_window(&samples, Some(11.4)), None);
    }

    #[test]
    fn stale_scale_sample_breaks_the_window() {
        let mut samples = steady(14.0, 2.0, 2.0, 0);
        // A stale estimate at 12 s splits 10–14 s into two runs under 1.5 s +
        // ... 10.0–11.9 (1.9 s) and 12.1–14.0 (1.9 s).
        let at = samples
            .iter()
            .position(|s| (s.elapsed_s - 12.0).abs() < 1e-3)
            .unwrap();
        samples[at].scale_age_s = Some(1.2);
        let range = find_steady_window(&samples, None).expect("a window");
        assert!(range.end <= at || range.start > at, "{range:?} spans {at}");
        // Stale through 10.5–13.5 leaves nothing long enough.
        for s in samples
            .iter_mut()
            .filter(|s| (10.5..13.5).contains(&s.elapsed_s))
        {
            s.scale_age_s = Some(1.01);
        }
        assert_eq!(find_steady_window(&samples, None), None);
        // A sample with no weight flow (what a recorded shot has for a stale
        // estimate) breaks it the same way.
        let mut recorded = steady(14.0, 2.0, 2.0, 0);
        for s in recorded
            .iter_mut()
            .filter(|s| (10.5..13.5).contains(&s.elapsed_s))
        {
            s.weight_flow = None;
            s.scale_age_s = None;
        }
        assert_eq!(find_steady_window(&recorded, None), None);
    }

    #[test]
    fn steady_rules_reject_low_pressure_low_flow_and_bad_ratio() {
        let frames = [spec(Pump::Pressure, 9.0)];
        let mut low_p = steady(20.0, 2.0, 2.0, 0);
        low_p.iter_mut().for_each(|s| s.pressure = 1.4);
        assert_eq!(
            estimate(&low_p, &frames, 1.0, 1.0, None).result,
            Err(FlowCalRejection::NoSteadyWindow)
        );
        let low_wf = steady(20.0, 0.4, 0.5, 0);
        assert_eq!(find_steady_window(&low_wf, None), None);
        // machine ÷ weight = 3: outside [0.4, 2.5].
        let ratio = steady(20.0, 3.0, 1.0, 0);
        assert_eq!(find_steady_window(&ratio, None), None);
    }

    fn step(pump: Pump, target: f32, limiter: Option<Limiter>) -> ProfileStep {
        let mut s = crate::builtin_profiles()[0].steps[0].clone();
        s.pump = pump;
        s.target = target;
        s.limiter = limiter;
        s
    }

    fn profile(steps: Vec<ProfileStep>) -> Profile {
        let mut p = crate::builtin_profiles()[0].clone();
        p.steps = steps;
        p
    }

    #[test]
    fn fingerprint_follows_frames_pump_setpoint_and_limiter_only() {
        let base = profile(vec![
            step(Pump::Flow, 4.0, None),
            step(Pump::Pressure, 9.0, None),
        ]);
        let fp = flow_cal_fingerprint(&base);
        assert_eq!(fp.len(), 16);
        let mut renamed = base.clone();
        renamed.title = "other".into();
        renamed.steps[1].temperature_c += 2.0;
        assert_eq!(
            flow_cal_fingerprint(&renamed),
            fp,
            "temperature and title don't count"
        );
        let mut target = base.clone();
        target.steps[1].target = 8.0;
        assert_ne!(flow_cal_fingerprint(&target), fp);
        let mut pump = base.clone();
        pump.steps[0].pump = Pump::Pressure;
        assert_ne!(flow_cal_fingerprint(&pump), fp);
        let mut limited = base.clone();
        limited.steps[1].limiter = Some(Limiter {
            value: 2.0,
            range: 0.6,
        });
        assert_ne!(flow_cal_fingerprint(&limited), fp);
        let mut longer = base.clone();
        longer.steps.push(step(Pump::Pressure, 6.0, None));
        assert_ne!(flow_cal_fingerprint(&longer), fp);
    }

    fn row(shot: &str, profile: &str, c: Option<f32>, ideal: Option<f32>) -> LedgerRow {
        LedgerRow {
            shot_id: shot.into(),
            seq: 0,
            profile_id: Some(profile.into()),
            profile_fingerprint: Some("fp".into()),
            beverage_type: BeverageType::Espresso,
            fw_build: Some(1352),
            scale_model: Some("Bookoo".into()),
            c_shot: c,
            rule_version: RULE_VERSION,
            outcome: ideal.map_or(
                RowOutcome::Rejection(FlowCalRejection::MultiplierUnknown),
                RowOutcome::Ideal,
            ),
            window: None,
            v_cup_ml: 40.0,
            settled_g: Some(36.0),
            dose_g: Some(18.0),
            scale_trusted_whole_shot: true,
        }
    }

    #[test]
    fn first_batch_is_the_median_then_ema() {
        let mut state = FlowCalibrationState::default();
        let ideals = [1.10, 1.20, 1.08, 1.30, 1.12];
        for (i, v) in ideals.iter().enumerate() {
            let got = state.append(7, row(&format!("a{i}"), "p", Some(1.0), Some(*v)));
            assert_eq!(got.is_some(), i == 4, "row {i}");
            if i < 4 {
                assert_eq!(state.pending_batch(7, "p").rows, i + 1);
            }
        }
        let check = state.last_check(7, "p").expect("a check");
        assert_eq!(check.count, 1);
        assert!((check.last.median - 1.12).abs() < 1e-6);
        assert!((check.last.value - 1.12).abs() < 1e-6, "first: the median");
        assert!(check.last.change);
        assert_eq!(
            state.pending_batch(7, "p").rows,
            0,
            "the next batch starts after it"
        );
        for i in 0..5 {
            state.append(7, row(&format!("b{i}"), "p", Some(1.0), Some(1.20)));
        }
        let check = state.last_check(7, "p").unwrap();
        assert_eq!(check.count, 2);
        assert!(
            (check.last.value - 1.10).abs() < 1e-6,
            "0.5 × 1.2 + 0.5 × 1.0"
        );
    }

    #[test]
    fn deadband_on_the_post_ema_value() {
        // A median 5 % up is a change on the first update but only 2.5 %
        // after the EMA.
        assert!(batch_update(1.05, 1.0, true, Some(1352)).change);
        let later = batch_update(1.05, 1.0, false, Some(1352));
        assert!((later.value - 1.025).abs() < 1e-6);
        assert!(!later.change);
        assert!(batch_update(1.07, 1.0, false, None).change, "3.5 %");
        assert!(!batch_update(0.971, 1.0, true, None).change, "2.9 %");
    }

    #[test]
    fn clamp_at_1336_1337_and_unknown() {
        assert!((batch_update(2.5, 1.0, true, Some(1336)).value - 1.8).abs() < 1e-6);
        assert!((batch_update(2.5, 1.0, true, None).value - 1.8).abs() < 1e-6);
        assert!((batch_update(2.5, 1.0, true, Some(1337)).value - 2.5).abs() < 1e-6);
        assert!((batch_update(3.0, 1.0, true, Some(1337)).value - 2.7).abs() < 1e-6);
        assert!((batch_update(0.3, 1.0, true, Some(1337)).value - 0.5).abs() < 1e-6);
    }

    /// X102: the 16 built-ins that lost their doubled first step keep their
    /// id but are another program, so an unfinished batch starts over.
    #[test]
    fn a_batch_doesnt_continue_into_the_changed_builtins() {
        let old: Vec<Profile> = serde_json::from_str(include_str!(
            "../tests/fixtures/doubled-first-step-profiles.json"
        ))
        .unwrap();
        for old in old {
            let new = crate::builtin_profiles()
                .iter()
                .find(|p| p.id == old.id)
                .unwrap();
            let on = |shot: &str, p: &Profile| LedgerRow {
                profile_fingerprint: Some(flow_cal_fingerprint(p)),
                ..row(shot, &p.id, Some(1.0), Some(1.1))
            };
            let mut state = FlowCalibrationState::default();
            for i in 0..4 {
                state.append(1, on(&format!("a{i}"), &old));
            }
            assert_eq!(state.pending_batch(1, &old.id).rows, 4);
            state.append(1, on("b", new));
            assert_eq!(state.pending_batch(1, &old.id).rows, 1, "{}", old.title);
        }
    }

    #[test]
    fn a_key_change_empties_the_batch_and_rejections_do_not_count() {
        let mut state = FlowCalibrationState::default();
        for i in 0..4 {
            state.append(1, row(&format!("a{i}"), "p", Some(1.0), Some(1.1)));
        }
        state.append(1, row("x", "p", Some(1.0), None));
        assert_eq!(
            state.pending_batch(1, "p").rows,
            4,
            "a rejection neither counts nor resets"
        );
        let mut new_fw = row("f", "p", Some(1.0), Some(1.1));
        new_fw.fw_build = Some(1400);
        assert!(state.append(1, new_fw).is_none());
        assert_eq!(
            state.pending_batch(1, "p").rows,
            1,
            "a firmware change empties it"
        );
        let mut other_rule = row("r", "p", Some(1.0), Some(1.1));
        other_rule.fw_build = Some(1400);
        other_rule.rule_version = RULE_VERSION + 1;
        state.append(1, other_rule);
        assert_eq!(state.pending_batch(1, "p").rows, 1);
        // Another profile gathers its own.
        state.append(1, row("q", "q", Some(1.0), Some(1.1)));
        assert_eq!(state.pending_batch(1, "q").rows, 1);
        assert_eq!(state.pending_batch(2, "p").rows, 0, "another machine");
    }

    #[test]
    fn dedupe_by_shot_id_and_keep_the_last_200() {
        let mut state = FlowCalibrationState::default();
        state.append(1, row("same", "p", Some(1.0), Some(1.1)));
        state.append(1, row("same", "p", Some(1.0), Some(1.3)));
        assert_eq!(state.rows(1).len(), 1);
        assert_eq!(state.rows(1)[0].ideal(), Some(1.1));
        for i in 0..250 {
            state.append(1, row(&format!("r{i}"), "x", None, None));
        }
        assert_eq!(state.rows(1).len(), LEDGER_ROWS_PER_MACHINE);
        assert_eq!(state.rows(1).last().unwrap().shot_id, "r249");
        assert_eq!(state.rows(1)[0].shot_id, "r50");
    }

    /// A tiny deterministic generator for the property tests.
    struct Lcg(u64);
    impl Lcg {
        fn next(&mut self, n: u64) -> u64 {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            (self.0 >> 33) % n
        }
    }

    #[test]
    fn property_a_batch_never_mixes_keys_and_unknown_c_never_counts() {
        let mut rng = Lcg(0x5eed);
        for _ in 0..200 {
            let mut state = FlowCalibrationState::default();
            let mut appended: Vec<LedgerRow> = Vec::new();
            for i in 0..60 {
                let mut r = row(
                    &format!("s{i}"),
                    "p",
                    [None, Some(1.0), Some(1.05)][rng.next(3) as usize],
                    [None, Some(1.1), Some(0.9)][rng.next(3) as usize],
                );
                r.profile_fingerprint = Some(["a", "b"][rng.next(2) as usize].into());
                r.fw_build = [Some(1352), None][rng.next(2) as usize];
                r.rule_version = 1 + rng.next(2) as u32;
                // An unknown multiplier beside an ideal is a row
                // `evaluate_shot` never builds, generated anyway: it must
                // still never count.
                let pending_before = state.pending_batch(1, "p");
                let update = state.append(1, r.clone());
                let stored = state.rows(1).last().unwrap().clone();
                appended.push(stored.clone());
                if r.c_shot.is_none() || r.ideal().is_none() {
                    assert!(update.is_none());
                    assert_eq!(state.pending_batch(1, "p"), pending_before);
                }
                if update.is_some() {
                    let batch: Vec<&LedgerRow> = appended
                        .iter()
                        .rev()
                        .filter(|x| x.batch_key().is_some())
                        .take(BATCH_SIZE)
                        .collect();
                    let key = batch[0].batch_key();
                    assert!(batch.iter().all(|x| x.batch_key() == key), "{batch:?}");
                    assert!(batch.iter().all(|x| x.c_shot.is_some()));
                }
            }
        }
    }

    #[test]
    fn the_state_round_trips_and_a_corrupt_blob_starts_fresh() {
        let mut state = FlowCalibrationState::default();
        for i in 0..6 {
            state.append(42, row(&format!("s{i}"), "p", Some(1.0), Some(1.1)));
        }
        state.append(42, row("rej", "p", None, None));
        let blob = state.to_json();
        let (back, load) = FlowCalibrationState::load_json(Some(&blob));
        assert_eq!(load, SawModelLoad::Loaded);
        assert_eq!(back, state);
        assert!(blob.contains(r#""ideal":1.1"#), "{blob}");
        assert!(
            blob.contains(r#""rejection":"multiplierUnknown""#),
            "{blob}"
        );
        assert_eq!(
            FlowCalibrationState::load_json(None).1,
            SawModelLoad::Absent
        );
        assert_eq!(
            FlowCalibrationState::load_json(Some("  ")).1,
            SawModelLoad::Absent
        );
        let (fresh, load) = FlowCalibrationState::load_json(Some(r#"{"machines":{"#));
        assert_eq!(fresh, FlowCalibrationState::default());
        assert!(matches!(load, SawModelLoad::Corrupt { .. }));
    }

    #[test]
    fn a_row_this_build_cannot_read_is_skipped_not_the_ledger() {
        let mut state = FlowCalibrationState::default();
        for i in 0..3 {
            state.append(9, row(&format!("s{i}"), "p", Some(1.0), Some(1.1)));
        }
        let mut blob: serde_json::Value = serde_json::from_str(&state.to_json()).unwrap();
        let rows = blob["machines"]["9"]["rows"].as_array_mut().unwrap();
        rows[1]["rejection"] = serde_json::json!("aReasonFromANewerBuild");
        rows[1].as_object_mut().unwrap().remove("ideal");
        rows[2]["beverageType"] = serde_json::json!("cortado");
        let (back, load) = FlowCalibrationState::load_json(Some(&blob.to_string()));
        assert_eq!(load, SawModelLoad::Loaded);
        let ids: Vec<&str> = back.rows(9).iter().map(|r| r.shot_id.as_str()).collect();
        assert_eq!(ids, ["s0"]);
        // A ledger whose shape is wrong is still corrupt.
        let (_, load) = FlowCalibrationState::load_json(Some(r#"{"machines":[]}"#));
        assert!(matches!(load, SawModelLoad::Corrupt { .. }));
    }

    /// #697: a check this build can't read is skipped, the ledger and the
    /// other profiles' checks kept.
    #[test]
    fn a_check_this_build_cannot_read_is_skipped_not_the_ledger() {
        let mut state = FlowCalibrationState::default();
        for p in ["p", "q"] {
            for i in 0..BATCH_SIZE {
                state.append(9, row(&format!("{p}{i}"), p, Some(1.0), Some(1.1)));
            }
            assert!(state.last_check(9, p).is_some(), "{p} checked");
        }
        let mut blob: serde_json::Value = serde_json::from_str(&state.to_json()).unwrap();
        blob["machines"]["9"]["checks"]["q"]["last"] = serde_json::json!("fromANewerBuild");
        let (back, load) = FlowCalibrationState::load_json(Some(&blob.to_string()));
        assert_eq!(load, SawModelLoad::Loaded);
        assert_eq!(back.rows(9).len(), 2 * BATCH_SIZE);
        assert_eq!(back.last_check(9, "p"), state.last_check(9, "p"));
        assert_eq!(back.last_check(9, "q"), None);
    }

    /// #970: without q's check, q's stored rows would form a batch again and
    /// could write the multiplier a second time. They are held out: q's next
    /// batch takes only new shots. p, whose check read, is untouched.
    #[test]
    fn rows_an_unread_check_covered_never_batch_again() {
        let mut state = FlowCalibrationState::default();
        for p in ["p", "q"] {
            for i in 0..BATCH_SIZE {
                state.append(9, row(&format!("{p}{i}"), p, Some(1.0), Some(1.3)));
            }
        }
        // One row of q's next batch, after the check.
        state.append(9, row("q-next", "q", Some(1.0), Some(1.3)));
        let mut blob: serde_json::Value = serde_json::from_str(&state.to_json()).unwrap();
        blob["machines"]["9"]["checks"]["q"]["last"] = serde_json::json!("fromANewerBuild");
        let (mut back, _) = FlowCalibrationState::load_json(Some(&blob.to_string()));
        assert_eq!(back.pending_batch(9, "q").rows, 0, "q's stored rows held");
        assert_eq!(back.pending_batch(9, "p"), state.pending_batch(9, "p"));
        for i in 0..BATCH_SIZE - 1 {
            let r = row(&format!("q-new{i}"), "q", Some(1.0), Some(1.3));
            assert_eq!(back.append(9, r), None, "no batch from {} new rows", i + 1);
        }
        let r = row("q-last", "q", Some(1.0), Some(1.3));
        assert!(back.append(9, r).is_some(), "a batch of new shots only");
        // The hold is a floor: it survives a save and a load.
        let (again, _) = FlowCalibrationState::load_json(Some(&back.to_json()));
        assert_eq!(again, back);
    }

    /// #697: a restore's merge brings a backup's rows into a ledger that
    /// has rows. A machine only the backup has comes whole; for one both
    /// have, the backup's missing rows go in as older ones, never complete a
    /// batch, and this ledger's check stands.
    #[test]
    fn a_merge_adds_the_backups_rows_as_older_ones() {
        let one = |c: Option<f32>, ideal| move |id: &str| row(id, "p", c, ideal);
        let ok = one(Some(1.0), Some(1.1));
        let mut theirs = FlowCalibrationState::default();
        for i in 0..4 {
            theirs.append(9, ok(&format!("b{i}")));
        }
        theirs.append(9, ok("a1"));
        theirs.append(7, ok("x"));
        let mut ours = FlowCalibrationState::default();
        for i in 0..BATCH_SIZE {
            ours.append(9, row(&format!("q{i}"), "q", Some(1.0), Some(1.2)));
        }
        let q_check = ours.last_check(9, "q").expect("q checked");
        // Auto applied q's batch: the write controller compares this seq
        // with each new batch's, so it must move with the rows (#967 review).
        ours.control_mut(9)
            .profiles
            .entry("q".into())
            .or_default()
            .applied_seq = Some(q_check.through_seq);
        for i in 0..3 {
            ours.append(9, ok(&format!("a{i}")));
        }
        ours.merge(theirs.clone());
        assert_eq!(
            ours.rows(7),
            theirs.rows(7),
            "a machine only the backup has"
        );
        let ids: Vec<&str> = ours.rows(9).iter().map(|r| r.shot_id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "b0", "b1", "b2", "b3", "q0", "q1", "q2", "q3", "q4", "a0", "a1", "a2"
            ]
        );
        let seqs: Vec<u64> = ours.rows(9).iter().map(|r| r.seq).collect();
        assert!(seqs.windows(2).all(|w| w[0] < w[1]), "{seqs:?}");
        let check = ours.last_check(9, "q").unwrap();
        assert_eq!(
            check.through_seq,
            q_check.through_seq + 4,
            "shifted with its rows"
        );
        assert_eq!(ours.pending_batch(9, "q").rows, 0, "q's check still stands");
        assert_eq!(
            ours.control(9).unwrap().profiles["q"].applied_seq,
            Some(check.through_seq),
            "the applied batch shifted with its rows"
        );
        // Four of p's rows were merged in: the batch takes only this
        // ledger's, so the next p shot (its fourth) completes nothing.
        assert_eq!(ours.pending_batch(9, "p").rows, 3);
        assert_eq!(ours.append(9, ok("a3")), None);
        assert!(ours.append(9, ok("a4")).is_some(), "five of its own");
        // Merging the same backup again changes nothing.
        let before = ours.clone();
        ours.merge(theirs);
        assert_eq!(ours, before);
    }

    /// #697: a merge fills the row cap with the backup's newest rows, and
    /// keeps every row of this ledger's.
    #[test]
    fn a_merge_keeps_to_the_row_cap() {
        let mut theirs = FlowCalibrationState::default();
        for i in 0..5 {
            theirs.append(9, row(&format!("b{i}"), "p", Some(1.0), Some(1.1)));
        }
        let mut ours = FlowCalibrationState::default();
        for i in 0..LEDGER_ROWS_PER_MACHINE - 2 {
            ours.append(9, row(&format!("a{i}"), "p", Some(1.0), None));
        }
        ours.merge(theirs);
        let rows = ours.rows(9);
        assert_eq!(rows.len(), LEDGER_ROWS_PER_MACHINE);
        assert_eq!(rows[0].shot_id, "b3");
        assert_eq!(rows[1].shot_id, "b4");
        assert_eq!(rows[2].shot_id, "a0");
    }

    fn timed(t_ms: u64, p: f32, mf: f32, wf: Option<f32>, frame: u8) -> TimedSample {
        let mut s = TimedSample {
            elapsed: Duration::from_millis(t_ms),
            sample: de1_protocol::ShotSample {
                sample_time: 0,
                group_pressure: p,
                group_flow: mf,
                head_temp: 93.0,
                mix_temp: 93.0,
                set_mix_temp: 93.0,
                set_head_temp: 93.0,
                set_group_pressure: p,
                set_group_flow: 0.0,
                frame_number: frame,
                steam_temp: 140.0,
            },
            scale_weight: None,
            scale_flow_weight: wf,
            dispensed_volume: None,
            resistance: None,
            resistance_weight: None,
        };
        s.scale_weight = wf.map(|_| 0.0);
        s
    }

    fn input<'a>(profile: &'a Profile, samples: &'a [TimedSample]) -> ShotFlowCalInput<'a> {
        ShotFlowCalInput {
            profile: Some(profile),
            profile_id: Some("p".into()),
            beverage_type: BeverageType::Espresso,
            fw_build: Some(1352),
            scale_model: Some("Bookoo".into()),
            c_shot: Some(1.0),
            samples,
            stop_at_s: None,
            scale: ScaleVerdict::Trusted,
            fully_recorded: true,
            v_cup_ml: 50.0,
            settled_g: Some(36.0),
            weight_at_stop_g: Some(35.0),
            dose_g: Some(18.0),
        }
    }

    #[test]
    fn evaluate_shot_orders_its_rejections() {
        let profile = profile(vec![step(Pump::Pressure, 9.0, None)]);
        let samples: Vec<TimedSample> = (0..=250)
            .map(|i| timed(i * 100, 9.0, 2.0, Some(1.9), 0))
            .collect();
        let ok = evaluate_shot(&input(&profile, &samples)).unwrap();
        assert!((ok.ideal().unwrap() - 0.95).abs() < 1e-4);
        assert!(ok.window.is_some());
        assert!(ok.scale_trusted_whole_shot);
        assert_eq!(ok.profile_fingerprint, Some(flow_cal_fingerprint(&profile)));

        let mut i = input(&profile, &samples);
        i.c_shot = None;
        i.scale = ScaleVerdict::Rejected(FlowCalRejection::ScaleStale);
        i.fully_recorded = false;
        let r = evaluate_shot(&i).unwrap();
        assert_eq!(r.rejection(), Some(FlowCalRejection::NotFullyRecorded));
        assert!(!r.scale_trusted_whole_shot);
        i.fully_recorded = true;
        assert_eq!(
            evaluate_shot(&i).unwrap().rejection(),
            Some(FlowCalRejection::ScaleStale)
        );
        i.scale = ScaleVerdict::Trusted;
        assert_eq!(
            evaluate_shot(&i).unwrap().rejection(),
            Some(FlowCalRejection::MultiplierUnknown)
        );
        i.c_shot = Some(1.0);
        i.settled_g = Some(31.9);
        assert_eq!(
            evaluate_shot(&i).unwrap().rejection(),
            Some(FlowCalRejection::CupMoved)
        );
        i.settled_g = Some(32.0);
        assert!(
            evaluate_shot(&i).unwrap().ideal().is_some(),
            "3 g under is drips"
        );
        i.profile = None;
        assert_eq!(
            evaluate_shot(&i).unwrap().rejection(),
            Some(FlowCalRejection::NotFullyRecorded)
        );
        for bev in [BeverageType::Cleaning, BeverageType::Calibrate] {
            let mut i = input(&profile, &samples);
            i.beverage_type = bev;
            assert_eq!(evaluate_shot(&i), None, "{bev:?} is no shot");
        }
    }

    #[test]
    fn a_shot_note_places_each_row_in_its_batch() {
        let mut state = FlowCalibrationState::default();
        let rowf = |shot: &str, ideal: Option<f32>| {
            let mut r = row(shot, "p", Some(1.0), Some(ideal.unwrap_or(1.1)));
            if ideal.is_none() {
                r.reject(FlowCalRejection::OffTarget);
            }
            r
        };
        for i in 0..3 {
            state.append(1, rowf(&format!("a{i}"), Some(1.1)));
        }
        state.append(1, rowf("x", None));
        let n = state.shot_note("a2").unwrap();
        assert_eq!((n.counted, n.position, n.check), (true, Some(3), None));
        let x = state.shot_note("x").unwrap();
        assert_eq!(
            (x.counted, x.reason),
            (false, Some(FlowCalRejection::OffTarget))
        );
        state.append(1, rowf("a3", Some(1.1)));
        state.append(1, rowf("a4", Some(1.1)));
        let done = state.shot_note("a4").unwrap();
        assert_eq!(done.position, Some(5));
        assert!(done.check.is_some(), "it completed the check");
        state.append(1, rowf("b0", Some(1.1)));
        assert_eq!(
            state.shot_note("b0").unwrap().position,
            Some(1),
            "a new batch"
        );
        assert_eq!(state.shot_note("a4").unwrap().position, Some(5));
        // A relearn starts over; a shot before it keeps its place.
        state.restart_batches(1, "p");
        state.append(1, rowf("c0", Some(1.1)));
        assert_eq!(state.shot_note("c0").unwrap().position, Some(1));
        assert_eq!(state.shot_note("a2").unwrap().position, Some(3));
        assert!(state.shot_note("nope").is_none());
    }
}
