//! Steam time from milk weight: the model (steam-from-milk-weight spec
//! "Model"; build-order row SM1, #847).
//!
//! - A [`CalibrationPoint`] is one steaming the user judged right: `milk_g`
//!   grams steamed in `seconds` at `flow_ml_s`, to a guessed finish of
//!   `finish_c` (default [`DEFAULT_FINISH_C`]).
//! - Each point gives `k = seconds / (milk_g × (finish_c − 5))`
//!   (`milk/02-design.md` decision 1: linear in the milk's mass and in its
//!   rise from fridge-cold). At the default finish this is plain seconds per
//!   gram, as DSx2 and the Auto Steam Calculator use.
//! - Points at one flow average to one `k`; a [`CalibrationSource::Learned`]
//!   point counts [`LEARNED_WEIGHT`] against a guided or typed one.
//! - With enough points at a flow, over a wide enough range of milk, a line
//!   with a fixed part is fitted to them instead (A11, #858):
//!   `seconds = a + k × milk_g × (finish_c − 5)`. `a` is the time that
//!   doesn't grow with the milk, such as the steam getting going. Crema's
//!   own: DSx2, Decenza and the Auto Steam Calculator have no fixed part.
//!   The fit reads the calibration points, so a recorded stop counts once
//!   it's a point: one the user saved, or one learned with that turned on
//!   (A10).
//! - The line holds over the milk it was fitted on. Past either end the time
//!   there grows or shrinks with the milk, as without a fixed part.
//! - Between calibrated flows `k`, with each flow's fixed part in it, is
//!   interpolated linearly. Outside them there is no estimate (the Auto
//!   Steam Calculator's no-extrapolation rule).
//! - The estimate is clamped to the steam time bounds (A13: up to
//!   [`STEAM_TIME_MAX_S`]).
//!
//! The calibration is per DE1, keyed by serial like the warm-up model, in a
//! [`SteamCalibrationDoc`] that also keeps every steam stop
//! ([`SteamStopRecord`], A11), which points are made from.

use std::collections::BTreeMap;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use typeshare::typeshare;

/// The milk's starting temperature the model assumes, °C: fridge-cold.
pub const FRIDGE_C: f32 = 5.0;
/// The finish a point or an estimate takes when none is given, °C
/// (`milk/02-design.md` decision 2: "hand-hot").
pub const DEFAULT_FINISH_C: f32 = 60.0;
/// The finishes the calibration sheets offer for "About how hot was it?", °C.
pub const STEAM_FINISHES_C: [f32; 3] = [55.0, DEFAULT_FINISH_C, 65.0];
/// Less milk than this, grams, gets no estimate (`TooLittle`): leave the
/// timer alone.
pub const MILK_MIN_G: f32 = 50.0;
/// A calibration holds points at up to this many flows.
pub const MAX_FLOWS: usize = 4;
/// A learned point's weight against a guided or typed one.
pub const LEARNED_WEIGHT: f32 = 0.25;
/// A flow's fixed part is fitted once it has this many guided or typed
/// points, or [`OFFSET_MIN_LEARNED`] learned ones.
pub const OFFSET_MIN_OWN: usize = 4;
/// As many learned points as weigh the same as [`OFFSET_MIN_OWN`] others.
pub const OFFSET_MIN_LEARNED: usize = 16;
/// The fixed part is fitted only when the most milk among those points is
/// this many times the least. Over a narrower range the user's second or two
/// of judgement moves the fixed part more than the milk does, and plain
/// seconds per gram is the closer model.
pub const OFFSET_MIN_SPREAD: f32 = 2.0;
/// The longest fixed part believed, seconds. A fit past it is bad points.
pub const OFFSET_MAX_S: f32 = 10.0;
/// The shortest steam time Crema sets, seconds.
pub const STEAM_TIME_MIN_S: f32 = 1.0;
/// The longest steam time Crema sets, seconds (A13: raised from 60 s).
pub const STEAM_TIME_MAX_S: f32 = 120.0;
/// Points kept per machine, newest last.
pub const MAX_POINTS: usize = 64;
/// Stop records kept per machine, newest last (A11).
pub const MAX_STOPS: usize = 500;
/// The persisted document's version.
pub const DOC_VERSION: u32 = 1;

/// How a calibration point was made.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CalibrationSource {
    /// The guided calibration: weighed, steamed, stopped when right.
    Guided,
    /// Typed in by hand.
    Typed,
    /// From a stop the user made before the timer (A10, off by default).
    Learned,
}

/// One steaming the user judged right.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CalibrationPoint {
    /// The steam flow it ran at, ml/s.
    pub flow_ml_s: f32,
    /// The milk steamed, grams.
    pub milk_g: f32,
    /// How long steam flowed, seconds.
    pub seconds: f32,
    /// The guessed finish, °C.
    pub finish_c: f32,
    /// When it was made, Unix ms (0 when unknown). It names the point for
    /// removal.
    #[typeshare(serialized_as = "I64")]
    pub at_ms: i64,
    pub source: CalibrationSource,
}

impl CalibrationPoint {
    /// This point's seconds per gram per degree of rise, or `None` when its
    /// numbers can't make one.
    #[must_use]
    pub fn k(&self) -> Option<f32> {
        let ok = self.flow_ml_s.is_finite()
            && self.flow_ml_s > 0.0
            && self.milk_g.is_finite()
            && self.milk_g >= 1.0
            && self.seconds.is_finite()
            && self.seconds > 0.0
            && self.finish_c.is_finite()
            && self.finish_c > FRIDGE_C + 1.0
            && self.finish_c <= 100.0;
        ok.then(|| self.seconds / self.heat())
    }

    /// What it heated: gram-degrees, the milk times its rise.
    fn heat(&self) -> f32 {
        self.milk_g * (self.finish_c - FRIDGE_C)
    }

    fn weight(&self) -> f32 {
        match self.source {
            CalibrationSource::Learned => LEARNED_WEIGHT,
            CalibrationSource::Guided | CalibrationSource::Typed => 1.0,
        }
    }
}

/// The flow a point or the machine's setting counts as, in tenths of ml/s:
/// the steam flow stepper moves in 0.1 ml/s.
#[allow(clippy::cast_possible_truncation)]
fn flow_key(flow_ml_s: f32) -> i32 {
    (flow_ml_s * 10.0).round() as i32
}

/// One flow's steam time from its points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FlowLine {
    pub flow_ml_s: f32,
    /// Seconds per gram per degree of rise.
    k: f32,
    /// The fixed part, once it can be fitted.
    fixed: Option<FixedPart>,
}

/// The part of a steam that doesn't grow with the milk.
#[derive(Debug, Clone, Copy, PartialEq)]
struct FixedPart {
    seconds: f32,
    /// The milk the line holds for, grams.
    from_g: f32,
    to_g: f32,
}

impl FlowLine {
    /// The line through one flow's `points`, each with its own `k`: the fit
    /// with a fixed part when they carry one ([`fit_fixed_part`]), else their
    /// weighted mean `k`.
    fn of(flow_ml_s: f32, points: &[(&CalibrationPoint, f32)]) -> Self {
        if let Some((fixed, k)) = fit_fixed_part(points) {
            return Self {
                flow_ml_s,
                k,
                fixed: Some(fixed),
            };
        }
        let (mut sum, mut weight) = (0.0, 0.0);
        for (p, k) in points {
            sum += k * p.weight();
            weight += p.weight();
        }
        Self {
            flow_ml_s,
            k: sum / weight,
            fixed: None,
        }
    }

    /// The seconds per gram per degree for `milk_g` heated by `rise` °C, the
    /// fixed part spread over the milk. Past the milk the line holds for it
    /// stays at that end's, so the time there goes with the milk alone.
    fn k_for(&self, milk_g: f32, rise: f32) -> f32 {
        self.fixed.map_or(self.k, |fixed| {
            self.k + fixed.seconds / (milk_g.clamp(fixed.from_g, fixed.to_g) * rise)
        })
    }
}

/// The least and the most of `milk_g` when there are `enough` of them and
/// they're far enough apart ([`OFFSET_MIN_SPREAD`]), leaving out the `skip`
/// lightest and heaviest.
fn covered(mut milk_g: Vec<f32>, enough: usize, skip: usize) -> Option<(f32, f32)> {
    if milk_g.len() < enough {
        return None;
    }
    milk_g.sort_by(f32::total_cmp);
    let (from, to) = (milk_g[skip], milk_g[milk_g.len() - 1 - skip]);
    (to >= from * OFFSET_MIN_SPREAD).then_some((from, to))
}

/// The weighted least-squares `(a, k)` of `seconds = a + k × gram-degrees`.
///
/// The user's own points must cover a wide enough range by themselves, or
/// the learned ones without their lightest and heaviest, so that no one
/// learned point makes the range. Only the points in that range are fitted.
///
/// `None`, so no fixed part, when neither does, or when the line can't be
/// steaming: a fixed part under 0 or past [`OFFSET_MAX_S`], or more milk
/// taking no longer.
fn fit_fixed_part(points: &[(&CalibrationPoint, f32)]) -> Option<(FixedPart, f32)> {
    let milk = |learned: bool| -> Vec<f32> {
        points
            .iter()
            .filter(|(p, _)| (p.source == CalibrationSource::Learned) == learned)
            .map(|(p, _)| p.milk_g)
            .collect()
    };
    let own = covered(milk(false), OFFSET_MIN_OWN, 0);
    let learned = covered(milk(true), OFFSET_MIN_LEARNED, 1);
    let (from_g, to_g) = match (own, learned) {
        (Some(a), Some(b)) => (a.0.min(b.0), a.1.max(b.1)),
        (one, other) => one.or(other)?,
    };
    let fitted = || {
        points
            .iter()
            .map(|(p, _)| p)
            .filter(|p| (from_g..=to_g).contains(&p.milk_g))
    };
    let weight: f64 = fitted().map(|p| f64::from(p.weight())).sum();
    let mean = |of: fn(&CalibrationPoint) -> f32| {
        fitted()
            .map(|p| f64::from(p.weight()) * f64::from(of(p)))
            .sum::<f64>()
            / weight
    };
    let (heat, seconds) = (mean(CalibrationPoint::heat), mean(|p| p.seconds));
    let (mut across, mut along) = (0.0, 0.0);
    for p in fitted() {
        let off = f64::from(p.heat()) - heat;
        across += f64::from(p.weight()) * off * off;
        along += f64::from(p.weight()) * off * (f64::from(p.seconds) - seconds);
    }
    let k = along / across;
    #[allow(clippy::cast_possible_truncation)]
    let (seconds, k) = ((seconds - k * heat) as f32, k as f32);
    let fixed = FixedPart {
        seconds,
        from_g,
        to_g,
    };
    (k > 0.0 && (0.0..=OFFSET_MAX_S).contains(&seconds)).then_some((fixed, k))
}

/// Why a point can't be added.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddPointError {
    /// Its numbers can't make an estimate.
    Invalid,
    /// It's at a fifth flow.
    TooManyFlows,
    /// [`MAX_POINTS`] already, none of them learned: the user's own points
    /// are never trimmed.
    Full,
}

/// One machine's calibration points.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SteamCalibration {
    /// Oldest first, at most [`MAX_POINTS`]. A saved point this build can't
    /// read is dropped, not the document (#1095).
    #[serde(deserialize_with = "lenient_vec")]
    pub points: Vec<CalibrationPoint>,
}

impl SteamCalibration {
    /// The points that make an estimate, each with its `k`, by flow: the
    /// flow to 0.1 ml/s, then its points oldest first.
    fn by_flow(&self) -> Vec<(f32, Vec<(&CalibrationPoint, f32)>)> {
        let mut by_flow: BTreeMap<i32, Vec<(&CalibrationPoint, f32)>> = BTreeMap::new();
        for p in &self.points {
            if let Some(k) = p.k() {
                by_flow
                    .entry(flow_key(p.flow_ml_s))
                    .or_default()
                    .push((p, k));
            }
        }
        #[allow(clippy::cast_precision_loss)]
        by_flow
            .into_iter()
            .map(|(key, points)| (key as f32 / 10.0, points))
            .collect()
    }

    /// One line per calibrated flow, by flow.
    #[must_use]
    pub fn flows(&self) -> Vec<FlowLine> {
        self.by_flow()
            .into_iter()
            .map(|(flow_ml_s, points)| FlowLine::of(flow_ml_s, &points))
            .collect()
    }

    /// Each calibrated flow with its points, by flow: the rows of Settings.
    #[must_use]
    pub fn points_by_flow(&self) -> Vec<(f32, Vec<CalibrationPoint>)> {
        self.by_flow()
            .into_iter()
            .map(|(flow_ml_s, points)| {
                let points = points.into_iter().map(|(p, _)| p.clone()).collect();
                (flow_ml_s, points)
            })
            .collect()
    }

    /// Whether a guided or typed point was made at `flow_ml_s`, to 0.1 ml/s.
    #[must_use]
    pub fn has_own_point_at(&self, flow_ml_s: f32) -> bool {
        self.points.iter().any(|p| {
            p.source != CalibrationSource::Learned && flow_key(p.flow_ml_s) == flow_key(flow_ml_s)
        })
    }

    /// Add `point`. Past [`MAX_POINTS`] the oldest learned point goes: the
    /// guided and typed points are the user's and are never trimmed, so no
    /// flow loses its calibration to newer points.
    ///
    /// # Errors
    /// [`AddPointError::Invalid`] when its numbers can't make an estimate,
    /// [`AddPointError::TooManyFlows`] when it's at a fifth flow,
    /// [`AddPointError::Full`] at [`MAX_POINTS`] with no learned point to
    /// trim.
    pub fn add(&mut self, point: CalibrationPoint) -> Result<(), AddPointError> {
        if point.k().is_none() {
            return Err(AddPointError::Invalid);
        }
        let key = flow_key(point.flow_ml_s);
        let flows = self.flows();
        if flows.len() >= MAX_FLOWS && !flows.iter().any(|l| flow_key(l.flow_ml_s) == key) {
            return Err(AddPointError::TooManyFlows);
        }
        if self.points.len() >= MAX_POINTS {
            let learned = self
                .points
                .iter()
                .position(|p| p.source == CalibrationSource::Learned)
                .ok_or(AddPointError::Full)?;
            self.points.remove(learned);
        }
        self.points.push(point);
        Ok(())
    }

    /// Remove the points made at `at_ms`. Returns whether any went.
    pub fn remove(&mut self, at_ms: i64) -> bool {
        let before = self.points.len();
        self.points.retain(|p| p.at_ms != at_ms);
        self.points.len() != before
    }
}

/// Why there's no steam time for the milk.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SteamCalcError {
    /// No calibration point on this machine.
    NotCalibrated,
    /// The flow is outside the calibrated ones: no extrapolation.
    OutOfRange,
    /// Less than [`MILK_MIN_G`] of milk.
    TooLittle,
}

/// What gave a steam time.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SteamTimeModel {
    /// Seconds per gram.
    PerGram,
    /// A fixed part and seconds per gram, fitted to the points at the flow,
    /// or at one of the two it lies between.
    FixedPart,
}

/// A steam time and what gave it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SteamTime {
    pub seconds: f32,
    pub model: SteamTimeModel,
}

/// The steam time for `milk_g` grams at `flow_ml_s` to a finish of
/// `finish_c`, from `set`, clamped to [`STEAM_TIME_MIN_S`]..=
/// [`STEAM_TIME_MAX_S`] (see the module docs).
///
/// # Errors
/// [`SteamCalcError::TooLittle`] under [`MILK_MIN_G`] (or a milk weight that
/// isn't a number), [`SteamCalcError::NotCalibrated`] with no usable point,
/// and [`SteamCalcError::OutOfRange`] at a flow outside the calibrated ones.
pub fn steam_time(
    milk_g: f32,
    flow_ml_s: f32,
    finish_c: f32,
    set: &SteamCalibration,
) -> Result<SteamTime, SteamCalcError> {
    steam_time_needed(milk_g, flow_ml_s, finish_c, set).map(|t| SteamTime {
        seconds: t.seconds.clamp(STEAM_TIME_MIN_S, STEAM_TIME_MAX_S),
        ..t
    })
}

/// [`steam_time`] before the clamp: what the milk needs, for "520 g milk
/// needs 125 s".
///
/// # Errors
/// As [`steam_time`].
pub fn steam_time_needed(
    milk_g: f32,
    flow_ml_s: f32,
    finish_c: f32,
    set: &SteamCalibration,
) -> Result<SteamTime, SteamCalcError> {
    if !milk_g.is_finite() || milk_g < MILK_MIN_G {
        return Err(SteamCalcError::TooLittle);
    }
    let flows = set.flows();
    if flows.is_empty() {
        return Err(SteamCalcError::NotCalibrated);
    }
    if !flow_ml_s.is_finite() {
        return Err(SteamCalcError::OutOfRange);
    }
    let finish_c = if finish_c.is_finite() && finish_c > FRIDGE_C + 1.0 && finish_c <= 100.0 {
        finish_c
    } else {
        DEFAULT_FINISH_C
    };
    let rise = finish_c - FRIDGE_C;
    let key = flow_key(flow_ml_s);
    let at = |l: &&FlowLine| flow_key(l.flow_ml_s);
    let (k, fixed) = if let Some(line) = flows.iter().find(|l| at(l) == key) {
        (line.k_for(milk_g, rise), line.fixed.is_some())
    } else {
        let below = flows.iter().rev().find(|l| at(l) < key);
        let above = flows.iter().find(|l| at(l) > key);
        let (Some(below), Some(above)) = (below, above) else {
            return Err(SteamCalcError::OutOfRange);
        };
        #[allow(clippy::cast_precision_loss)]
        let flow = key as f32 / 10.0;
        let (k0, k1) = (below.k_for(milk_g, rise), above.k_for(milk_g, rise));
        (
            k0 + (k1 - k0) * (flow - below.flow_ml_s) / (above.flow_ml_s - below.flow_ml_s),
            below.fixed.is_some() || above.fixed.is_some(),
        )
    };
    Ok(SteamTime {
        seconds: k * milk_g * rise,
        model: if fixed {
            SteamTimeModel::FixedPart
        } else {
            SteamTimeModel::PerGram
        },
    })
}

/// Who ended a steaming (A11).
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SteamStopBy {
    /// A Stop from Crema (the app, or a remote through it).
    App,
    /// Crema's milk-probe stop.
    Probe,
    /// Ended at the machine: its own timer or a stop at the group head. The
    /// DE1 reports no difference, so the record keeps how long steam flowed
    /// and the timeout instead.
    Machine,
}

/// One steam stop (A11): what a guided or learned point is made from, and so
/// the `a + b × grams` fit.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SteamStopRecord {
    /// When it ended, Unix ms (0 when unknown).
    #[typeshare(serialized_as = "I64")]
    pub at_ms: i64,
    /// How long steam flowed, seconds: only the flowing substates.
    pub steaming_s: f32,
    /// The milk weighed for it, grams, when known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub milk_g: Option<f32>,
    /// The steam flow set, ml/s, when known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub flow_ml_s: Option<f32>,
    /// The steam timeout the machine held, seconds, when known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timeout_s: Option<f32>,
    /// The timeout was Crema's, from the milk weight.
    pub from_milk: bool,
    pub by: SteamStopBy,
    /// What the milk probe measured and did, when one was selected
    /// (milk-probes spec §3.6). Filled in once the peak after the stop is
    /// known, [`PEAK_WINDOW`](crate::milk_stop::PEAK_WINDOW) after the stop.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub milk_probe: Option<crate::milk_stop::MilkProbeRecord>,
}

/// One machine's steam data.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MachineSteam {
    pub calibration: SteamCalibration,
    /// Oldest first, at most [`MAX_STOPS`]: the 501st drops the oldest, so
    /// a list of them says it keeps the newest 500. A saved stop this build
    /// can't read (a removed cause, say) is dropped, not the document
    /// (#1095).
    #[serde(deserialize_with = "lenient_vec")]
    pub stops: Vec<SteamStopRecord>,
}

/// A list whose entries this build can't read are dropped, one by one.
fn lenient_vec<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned,
{
    let raw = Vec::<serde_json::Value>::deserialize(deserializer)?;
    Ok(raw
        .into_iter()
        .filter_map(|v| serde_json::from_value(v).ok())
        .collect())
}

/// A map whose entries this build can't read are dropped, one by one.
fn lenient_map<'de, D, T>(deserializer: D) -> Result<BTreeMap<String, T>, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned,
{
    let raw = BTreeMap::<String, serde_json::Value>::deserialize(deserializer)?;
    Ok(raw
        .into_iter()
        .filter_map(|(k, v)| serde_json::from_value(v).ok().map(|t| (k, t)))
        .collect())
}

impl MachineSteam {
    /// Record `stop`, keeping the newest [`MAX_STOPS`].
    pub fn record_stop(&mut self, stop: SteamStopRecord) {
        self.stops.push(stop);
        if self.stops.len() > MAX_STOPS {
            let excess = self.stops.len() - MAX_STOPS;
            self.stops.drain(..excess);
        }
    }
}

/// Every machine's steam calibration and stops: device-local, keyed by the
/// DE1's serial as a decimal string, as the warm-up model is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SteamCalibrationDoc {
    /// [`DOC_VERSION`].
    pub v: u32,
    /// A machine this build can't read is dropped, not the others.
    #[serde(deserialize_with = "lenient_map")]
    pub machines: BTreeMap<String, MachineSteam>,
}

impl Default for SteamCalibrationDoc {
    fn default() -> Self {
        Self {
            v: DOC_VERSION,
            machines: BTreeMap::new(),
        }
    }
}

impl SteamCalibrationDoc {
    /// The document in `json`, or an empty one when it's absent, unparsable
    /// or another version.
    #[must_use]
    pub fn load_json(json: Option<&str>) -> Self {
        json.and_then(|raw| serde_json::from_str::<Self>(raw).ok())
            .filter(|d| d.v == DOC_VERSION)
            .unwrap_or_default()
    }

    /// The document as its blob.
    #[must_use]
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| "{}".to_owned())
    }

    /// Machine `serial`'s calibration, empty when it has none.
    #[must_use]
    pub fn calibration(&self, serial: u32) -> SteamCalibration {
        self.machines
            .get(&serial.to_string())
            .map(|m| m.calibration.clone())
            .unwrap_or_default()
    }

    /// Machine `serial`'s data, made when it has none.
    pub fn machine_mut(&mut self, serial: u32) -> &mut MachineSteam {
        self.machines.entry(serial.to_string()).or_default()
    }

    /// Record `stop` on machine `serial`, keeping the newest [`MAX_STOPS`].
    pub fn record_stop(&mut self, serial: u32, stop: SteamStopRecord) {
        self.machine_mut(serial).record_stop(stop);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(flow: f32, milk_g: f32, seconds: f32) -> CalibrationPoint {
        CalibrationPoint {
            flow_ml_s: flow,
            milk_g,
            seconds,
            finish_c: DEFAULT_FINISH_C,
            at_ms: 0,
            source: CalibrationSource::Guided,
        }
    }

    fn set(points: Vec<CalibrationPoint>) -> SteamCalibration {
        SteamCalibration { points }
    }

    fn steam_seconds(
        milk_g: f32,
        flow_ml_s: f32,
        finish_c: f32,
        set: &SteamCalibration,
    ) -> Result<f32, SteamCalcError> {
        steam_time(milk_g, flow_ml_s, finish_c, set).map(|t| t.seconds)
    }

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }

    #[test]
    fn one_point_is_linear_in_the_milk() {
        // DSx2's default: 200 g in 45 s.
        let s = set(vec![point(1.5, 200.0, 45.0)]);
        let t = steam_seconds(100.0, 1.5, DEFAULT_FINISH_C, &s).unwrap();
        assert!(close(t, 22.5), "{t}");
        let t = steam_seconds(300.0, 1.5, DEFAULT_FINISH_C, &s).unwrap();
        assert!(close(t, 67.5), "{t}");
    }

    #[test]
    fn a_cooler_finish_takes_less_time() {
        // Oat at 55 °C takes 50/55 of dairy at 60 °C (decision 1).
        let s = set(vec![point(1.5, 200.0, 44.0)]);
        let t = steam_seconds(200.0, 1.5, 55.0, &s).unwrap();
        assert!(close(t, 40.0), "{t}");
    }

    #[test]
    fn two_flows_interpolate() {
        // 0.20 s/g at 1.0 ml/s, 0.10 s/g at 2.0 ml/s: 0.15 s/g at 1.5.
        let s = set(vec![point(1.0, 200.0, 40.0), point(2.0, 200.0, 20.0)]);
        let t = steam_seconds(200.0, 1.5, DEFAULT_FINISH_C, &s).unwrap();
        assert!(close(t, 30.0), "{t}");
        // A fifth of the way: flows count in tenths of ml/s.
        let t = steam_seconds(200.0, 1.2, DEFAULT_FINISH_C, &s).unwrap();
        assert!(close(t, 36.0), "{t}");
    }

    #[test]
    fn there_is_no_extrapolation() {
        let s = set(vec![point(1.0, 200.0, 40.0), point(2.0, 200.0, 20.0)]);
        assert_eq!(
            steam_seconds(200.0, 0.9, DEFAULT_FINISH_C, &s),
            Err(SteamCalcError::OutOfRange)
        );
        assert_eq!(
            steam_seconds(200.0, 2.1, DEFAULT_FINISH_C, &s),
            Err(SteamCalcError::OutOfRange)
        );
        // One flow is a range of one.
        let one = set(vec![point(1.5, 200.0, 45.0)]);
        assert_eq!(
            steam_seconds(200.0, 1.6, DEFAULT_FINISH_C, &one),
            Err(SteamCalcError::OutOfRange)
        );
        assert!(steam_seconds(200.0, 1.54, DEFAULT_FINISH_C, &one).is_ok());
    }

    #[test]
    fn the_time_is_clamped_to_the_bounds() {
        let s = set(vec![point(1.5, 100.0, 60.0)]);
        assert_eq!(
            steam_seconds(1000.0, 1.5, DEFAULT_FINISH_C, &s),
            Ok(STEAM_TIME_MAX_S)
        );
        let fast = set(vec![point(1.5, 1000.0, 1.0)]);
        assert_eq!(
            steam_seconds(60.0, 1.5, DEFAULT_FINISH_C, &fast),
            Ok(STEAM_TIME_MIN_S)
        );
    }

    #[test]
    fn several_points_at_one_flow_average() {
        let s = set(vec![point(1.5, 200.0, 40.0), point(1.5, 100.0, 25.0)]);
        // 0.20 and 0.25 s/g: 0.225.
        let t = steam_seconds(200.0, 1.5, DEFAULT_FINISH_C, &s).unwrap();
        assert!(close(t, 45.0), "{t}");
    }

    #[test]
    fn a_learned_point_counts_a_quarter() {
        let mut learned = point(1.5, 200.0, 60.0);
        learned.source = CalibrationSource::Learned;
        let s = set(vec![point(1.5, 200.0, 40.0), learned]);
        // (0.20 × 1 + 0.30 × 0.25) / 1.25 = 0.22 s/g.
        let t = steam_seconds(200.0, 1.5, DEFAULT_FINISH_C, &s).unwrap();
        assert!(close(t, 44.0), "{t}");
    }

    /// `n` points at `flow`, the milk from `from` to `to` grams, on the line
    /// `offset + 0.2 s/g`.
    fn on_line(flow: f32, offset: f32, from: f32, to: f32, n: u8) -> Vec<CalibrationPoint> {
        (0..n)
            .map(|i| from + (to - from) * f32::from(i) / f32::from(n - 1))
            .map(|g| point(flow, g, offset + 0.2 * g))
            .collect()
    }

    /// The model without a fixed part: the points' mean seconds per gram.
    fn without_offset(milk_g: f32, points: &[CalibrationPoint]) -> f32 {
        let (mut sum, mut weight) = (0.0, 0.0);
        for p in points {
            sum += p.k().unwrap() * p.weight();
            weight += p.weight();
        }
        sum / weight * milk_g * (DEFAULT_FINISH_C - FRIDGE_C)
    }

    /// #858: four points over twice the milk give the fixed part.
    #[test]
    fn enough_points_give_the_fixed_part() {
        let s = set(on_line(1.5, 5.0, 120.0, 260.0, 4));
        for (milk_g, seconds) in [(120.0, 29.0), (150.0, 35.0), (200.0, 45.0), (260.0, 57.0)] {
            let t = steam_time(milk_g, 1.5, DEFAULT_FINISH_C, &s).unwrap();
            assert!(close(t.seconds, seconds), "{milk_g} g: {t:?}");
            assert_eq!(t.model, SteamTimeModel::FixedPart);
        }
        // The finish moves the part that grows with the milk, not the rest.
        let t = steam_seconds(200.0, 1.5, 49.0, &s).unwrap();
        assert!(close(t, 5.0 + 40.0 * 44.0 / 55.0), "{t}");
    }

    /// #858: anything short of that is the model without one, to the bit.
    #[test]
    fn until_then_the_time_has_no_fixed_part() {
        let learned = |mut points: Vec<CalibrationPoint>| {
            for p in &mut points {
                p.source = CalibrationSource::Learned;
            }
            points
        };
        let negative = vec![
            point(1.5, 100.0, 15.0),
            point(1.5, 150.0, 27.5),
            point(1.5, 200.0, 40.0),
            point(1.5, 250.0, 52.5),
        ];
        let flat = vec![
            point(1.5, 100.0, 9.0),
            point(1.5, 150.0, 8.0),
            point(1.5, 200.0, 7.0),
            point(1.5, 250.0, 6.0),
        ];
        for (why, points) in [
            ("three points", on_line(1.5, 5.0, 100.0, 300.0, 3)),
            ("under twice the milk", on_line(1.5, 5.0, 130.0, 250.0, 10)),
            ("one weight", on_line(1.5, 5.0, 150.0, 150.0, 10)),
            ("15 learned", learned(on_line(1.5, 5.0, 100.0, 300.0, 15))),
            ("a fixed part under 0", negative),
            (
                "a fixed part past 10 s",
                on_line(1.5, 11.0, 100.0, 300.0, 6),
            ),
            ("more milk, less time", flat),
        ] {
            for milk_g in [50.0, 142.0, 260.0] {
                let plain = without_offset(milk_g, &points);
                let t = steam_time(milk_g, 1.5, DEFAULT_FINISH_C, &set(points.clone())).unwrap();
                assert_eq!(t.seconds, plain.min(STEAM_TIME_MAX_S), "{why}, {milk_g} g");
                assert_eq!(t.model, SteamTimeModel::PerGram, "{why}");
            }
        }
        // The sixteenth learned point is enough.
        let s = set(learned(on_line(1.5, 5.0, 100.0, 300.0, 16)));
        let t = steam_seconds(200.0, 1.5, DEFAULT_FINISH_C, &s).unwrap();
        assert!(close(t, 45.0), "{t}");
    }

    /// #858: points at another flow don't count towards a flow's fit, and
    /// between a fitted flow and one that isn't the time is interpolated.
    #[test]
    fn the_fixed_part_is_per_flow() {
        let mut points = on_line(1.0, 6.0, 100.0, 300.0, 4);
        points.push(point(2.0, 200.0, 20.0));
        let s = set(points);
        let at = |flow| steam_seconds(100.0, flow, DEFAULT_FINISH_C, &s).unwrap();
        assert!(close(at(1.0), 26.0), "{}", at(1.0));
        assert!(close(at(2.0), 10.0), "{}", at(2.0));
        assert!(close(at(1.5), 18.0), "{}", at(1.5));
        let mut split = on_line(1.0, 6.0, 100.0, 300.0, 2);
        split.extend(on_line(1.2, 6.0, 100.0, 300.0, 2));
        assert!(set(split).flows().iter().all(|l| l.fixed.is_none()));
    }

    /// #858: past the milk the line was fitted on, the time at that end goes
    /// with the milk, and nothing jumps at either end. The line run on gave
    /// 500 g 60 s here.
    #[test]
    fn past_the_fitted_milk_the_time_goes_with_the_milk() {
        let mut points = vec![point(1.5, 100.0, 20.0); 3];
        points.push(point(1.5, 200.0, 30.0));
        points.push(point(2.5, 100.0, 10.0));
        let s = set(points);
        let at = |milk_g, flow| steam_seconds(milk_g, flow, DEFAULT_FINISH_C, &s).unwrap();
        for (milk_g, seconds) in [(50.0, 10.0), (100.0, 20.0), (150.0, 25.0), (500.0, 75.0)] {
            assert!(close(at(milk_g, 1.5), seconds), "{}", at(milk_g, 1.5));
        }
        // Between flows the same ends hold: half of 75 s and 50 s.
        assert!(close(at(500.0, 2.0), 62.5), "{}", at(500.0, 2.0));
        for flow in [1.5, 2.0] {
            for end in [100.0, 200.0] {
                let step = at(end + 0.01, flow) - at(end - 0.01, flow);
                assert!((0.0..0.01).contains(&step), "{step} s at {end} g");
            }
        }
    }

    /// #858: how hot the milk got says nothing about how the time grows with
    /// the milk. Four points at 100 g gave 200 g 31 s.
    #[test]
    fn other_finishes_are_no_range_of_milk() {
        let points: Vec<_> = [(30.0, 15.0), (45.0, 19.0), (60.0, 23.0), (85.0, 29.0)]
            .into_iter()
            .map(|(finish_c, seconds)| CalibrationPoint {
                finish_c,
                ..point(1.5, 100.0, seconds)
            })
            .collect();
        let t = steam_time(200.0, 1.5, DEFAULT_FINISH_C, &set(points.clone())).unwrap();
        assert_eq!(t.model, SteamTimeModel::PerGram);
        assert_eq!(t.seconds, without_offset(200.0, &points));
    }

    /// #858: one learned point can't make the range. Beside four of the
    /// user's at much the same milk it took 300 g from 59 s to 42 s; beside
    /// fifteen learned it does no more. Outside the range the user's own
    /// cover, it isn't fitted.
    #[test]
    fn one_learned_point_makes_no_range() {
        let learned = |milk_g, seconds| CalibrationPoint {
            source: CalibrationSource::Learned,
            ..point(1.5, milk_g, seconds)
        };
        let far = learned(400.0, 52.0);
        let mut own: Vec<_> = [95.0, 100.0, 105.0, 110.0]
            .map(|g| point(1.5, g, 0.2 * g))
            .into();
        own.push(far.clone());
        let mut fifteen: Vec<_> = (0..15_u8)
            .map(|n| 95.0 + f32::from(n))
            .map(|g| learned(g, 0.2 * g))
            .collect();
        fifteen.push(far.clone());
        for points in [own, fifteen] {
            let t = steam_time(300.0, 1.5, DEFAULT_FINISH_C, &set(points.clone())).unwrap();
            assert_eq!(t.model, SteamTimeModel::PerGram);
            assert_eq!(t.seconds, without_offset(300.0, &points));
        }
        let mut covering = on_line(1.5, 5.0, 100.0, 200.0, 4);
        let alone = steam_seconds(300.0, 1.5, DEFAULT_FINISH_C, &set(covering.clone()));
        covering.push(far);
        let with_far = steam_seconds(300.0, 1.5, DEFAULT_FINISH_C, &set(covering));
        assert_eq!(with_far, alone);
    }

    /// #858: whatever the points, a time stays inside the bounds, and more
    /// milk never takes less time.
    #[test]
    fn no_points_take_the_time_past_the_bounds() {
        let seconds = [0.1, 4.0, 30.0, 119.0, 600.0, f32::MAX];
        let grams = [1.0, 60.0, 130.0, 400.0, 5_000.0, f32::MAX];
        for code in 0..6_usize.pow(4) {
            let mut points = Vec::new();
            for (g, place) in [(60.0, 1), (130.0, 6), (260.0, 36)] {
                points.push(point(1.5, g, seconds[code / place % 6]));
            }
            points.push(point(1.5, grams[code / 216], 30.0));
            let s = set(points);
            let mut last = 0.0;
            for milk_g in [50.0, 51.0, 90.0, 200.0, 800.0, f32::MAX] {
                let t = steam_seconds(milk_g, 1.5, DEFAULT_FINISH_C, &s).unwrap();
                assert!((STEAM_TIME_MIN_S..=STEAM_TIME_MAX_S).contains(&t), "{t}");
                assert!(t >= last, "{milk_g} g: {t} after {last}");
                last = t;
            }
        }
    }

    #[test]
    fn too_little_milk_or_no_calibration_gives_no_time() {
        let s = set(vec![point(1.5, 200.0, 45.0)]);
        assert_eq!(
            steam_seconds(49.0, 1.5, DEFAULT_FINISH_C, &s),
            Err(SteamCalcError::TooLittle)
        );
        assert_eq!(
            steam_seconds(f32::NAN, 1.5, DEFAULT_FINISH_C, &s),
            Err(SteamCalcError::TooLittle)
        );
        assert_eq!(
            steam_seconds(200.0, 1.5, DEFAULT_FINISH_C, &SteamCalibration::default()),
            Err(SteamCalcError::NotCalibrated)
        );
    }

    #[test]
    fn a_fifth_flow_or_a_bad_point_is_refused() {
        let mut s = SteamCalibration::default();
        for flow in [0.8, 1.2, 1.6, 2.0] {
            s.add(point(flow, 200.0, 40.0)).unwrap();
        }
        assert_eq!(
            s.add(point(2.4, 200.0, 40.0)),
            Err(AddPointError::TooManyFlows)
        );
        // Another point at a calibrated flow is fine.
        assert!(s.add(point(1.2, 150.0, 30.0)).is_ok());
        assert_eq!(s.add(point(1.2, 0.0, 30.0)), Err(AddPointError::Invalid));
        let mut cold = point(1.2, 150.0, 30.0);
        cold.finish_c = 5.0;
        assert_eq!(s.add(cold), Err(AddPointError::Invalid));
    }

    /// Retention trims learned points only, oldest first: a flow's guided
    /// point survives any number of newer points at another flow.
    #[test]
    fn retention_never_removes_the_users_points() {
        let mut s = SteamCalibration::default();
        let mut guided = point(0.8, 200.0, 40.0);
        guided.at_ms = 1;
        s.add(guided).unwrap();
        let mut at = 2;
        let mut learned = |source| {
            let mut p = point(1.6, 180.0, 36.0);
            p.at_ms = at;
            p.source = source;
            at += 1;
            p
        };
        for _ in 0..(MAX_POINTS + 10) {
            s.add(learned(CalibrationSource::Learned)).unwrap();
        }
        assert_eq!(s.points.len(), MAX_POINTS);
        assert_eq!(s.points[0].at_ms, 1, "the guided point stays");
        // The oldest learned went first.
        assert_eq!(s.points[1].at_ms, 13);
        assert_eq!(s.flows().len(), 2);
        // All the user's own: the next one is refused, nothing is trimmed.
        let mut s = SteamCalibration::default();
        for _ in 0..MAX_POINTS {
            s.add(learned(CalibrationSource::Typed)).unwrap();
        }
        assert_eq!(
            s.add(learned(CalibrationSource::Guided)),
            Err(AddPointError::Full)
        );
        assert_eq!(s.points.len(), MAX_POINTS);
    }

    #[test]
    fn a_point_is_removed_by_its_time() {
        let mut s = SteamCalibration::default();
        let mut a = point(1.5, 200.0, 40.0);
        a.at_ms = 7;
        s.add(a).unwrap();
        s.add(point(1.5, 200.0, 44.0)).unwrap();
        assert!(s.remove(7));
        assert!(!s.remove(7));
        assert_eq!(s.points.len(), 1);
    }

    #[test]
    fn the_doc_is_per_machine_and_round_trips() {
        let mut doc = SteamCalibrationDoc::default();
        doc.machine_mut(1)
            .calibration
            .add(point(1.5, 200.0, 45.0))
            .unwrap();
        for i in 0..(MAX_STOPS + 3) {
            #[allow(clippy::cast_possible_wrap)]
            doc.record_stop(
                1,
                SteamStopRecord {
                    at_ms: i as i64,
                    steaming_s: 30.0,
                    milk_g: Some(150.0),
                    flow_ml_s: Some(1.5),
                    timeout_s: Some(34.0),
                    from_milk: true,
                    by: SteamStopBy::Machine,
                    milk_probe: None,
                },
            );
        }
        let back = SteamCalibrationDoc::load_json(Some(&doc.to_json()));
        assert_eq!(back, doc);
        assert_eq!(back.machines["1"].stops.len(), MAX_STOPS);
        assert_eq!(back.machines["1"].stops[0].at_ms, 3);
        assert!(back.calibration(2).points.is_empty());
        assert_eq!(back.calibration(1).points.len(), 1);
        assert_eq!(
            SteamCalibrationDoc::load_json(Some("{\"v\":99,\"machines\":{}}")),
            SteamCalibrationDoc::default()
        );
        assert_eq!(
            SteamCalibrationDoc::load_json(Some("not json")),
            SteamCalibrationDoc::default()
        );
    }

    /// #1095: a stop with a cause this build doesn't know (round one's
    /// `"timer"`), a bad point or an unreadable machine is dropped alone;
    /// the rest of the document, other DE1s included, loads.
    #[test]
    fn an_entry_this_build_cannot_read_drops_alone() {
        let blob = r#"{"v":1,"machines":{
            "1":{"calibration":{"points":[
                {"flowMlS":1.5,"milkG":200.0,"seconds":45.0,"finishC":60.0,"atMs":1,"source":"guided"},
                {"flowMlS":"fast"}]},
              "stops":[
                {"atMs":1,"steamingS":30.0,"fromMilk":true,"by":"timer"},
                {"atMs":2,"steamingS":31.0,"fromMilk":false,"by":"app"}]},
            "2":"garbled",
            "3":{"stops":[{"atMs":5,"steamingS":20.0,"fromMilk":false,"by":"machine"}]}}}"#;
        let doc = SteamCalibrationDoc::load_json(Some(blob));
        assert_eq!(doc.calibration(1).points.len(), 1);
        let one: Vec<_> = doc.machines["1"]
            .stops
            .iter()
            .map(|s| (s.at_ms, s.by))
            .collect();
        assert_eq!(one, [(2, SteamStopBy::App)]);
        assert!(!doc.machines.contains_key("2"));
        assert_eq!(doc.machines["3"].stops.len(), 1);
    }
}
