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
//! - Between calibrated flows `k` is interpolated linearly. Outside them there
//!   is no estimate (the Auto Steam Calculator's no-extrapolation rule).
//! - The estimate is clamped to the steam time bounds (A13: up to
//!   [`STEAM_TIME_MAX_S`]).
//!
//! The calibration is per DE1, keyed by serial like the warm-up model, in a
//! [`SteamCalibrationDoc`] that also keeps every steam stop
//! ([`SteamStopRecord`], A11) so the later `a + b × grams` model can be
//! fitted from them.

use std::collections::BTreeMap;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use typeshare::typeshare;

/// The milk's starting temperature the model assumes, °C: fridge-cold.
pub const FRIDGE_C: f32 = 5.0;
/// The finish a point or an estimate takes when none is given, °C
/// (`milk/02-design.md` decision 2: "hand-hot").
pub const DEFAULT_FINISH_C: f32 = 60.0;
/// Less milk than this, grams, gets no estimate (`TooLittle`): leave the
/// timer alone.
pub const MILK_MIN_G: f32 = 50.0;
/// A calibration holds points at up to this many flows.
pub const MAX_FLOWS: usize = 4;
/// A learned point's weight against a guided or typed one.
pub const LEARNED_WEIGHT: f32 = 0.25;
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
        ok.then(|| self.seconds / (self.milk_g * (self.finish_c - FRIDGE_C)))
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
    /// One `(flow, k)` per calibrated flow, by flow: the weighted mean of
    /// the points at that flow.
    #[must_use]
    pub fn flows(&self) -> Vec<(f32, f32)> {
        let mut by_flow: BTreeMap<i32, (f32, f32)> = BTreeMap::new();
        for p in &self.points {
            if let Some(k) = p.k() {
                let w = p.weight();
                let e = by_flow.entry(flow_key(p.flow_ml_s)).or_insert((0.0, 0.0));
                e.0 += k * w;
                e.1 += w;
            }
        }
        #[allow(clippy::cast_precision_loss)]
        by_flow
            .into_iter()
            .filter(|(_, (_, w))| *w > 0.0)
            .map(|(key, (sum, w))| (key as f32 / 10.0, sum / w))
            .collect()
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
        if flows.len() >= MAX_FLOWS && !flows.iter().any(|&(f, _)| flow_key(f) == key) {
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

/// The steam time for `milk_g` grams at `flow_ml_s` to a finish of
/// `finish_c`, from `set`, clamped to [`STEAM_TIME_MIN_S`]..=
/// [`STEAM_TIME_MAX_S`] (see the module docs).
///
/// # Errors
/// [`SteamCalcError::TooLittle`] under [`MILK_MIN_G`] (or a milk weight that
/// isn't a number), [`SteamCalcError::NotCalibrated`] with no usable point,
/// and [`SteamCalcError::OutOfRange`] at a flow outside the calibrated ones.
pub fn steam_seconds(
    milk_g: f32,
    flow_ml_s: f32,
    finish_c: f32,
    set: &SteamCalibration,
) -> Result<f32, SteamCalcError> {
    steam_seconds_needed(milk_g, flow_ml_s, finish_c, set)
        .map(|s| s.clamp(STEAM_TIME_MIN_S, STEAM_TIME_MAX_S))
}

/// [`steam_seconds`] before the clamp: what the milk needs, for "520 g milk
/// needs 125 s".
///
/// # Errors
/// As [`steam_seconds`].
pub fn steam_seconds_needed(
    milk_g: f32,
    flow_ml_s: f32,
    finish_c: f32,
    set: &SteamCalibration,
) -> Result<f32, SteamCalcError> {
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
    let key = flow_key(flow_ml_s);
    let k = if let Some(&(_, k)) = flows.iter().find(|&&(f, _)| flow_key(f) == key) {
        k
    } else {
        let below = flows.iter().rev().find(|&&(f, _)| flow_key(f) < key);
        let above = flows.iter().find(|&&(f, _)| flow_key(f) > key);
        let (Some(&(f0, k0)), Some(&(f1, k1))) = (below, above) else {
            return Err(SteamCalcError::OutOfRange);
        };
        #[allow(clippy::cast_precision_loss)]
        let flow = key as f32 / 10.0;
        k0 + (k1 - k0) * (flow - f0) / (f1 - f0)
    };
    Ok(k * milk_g * (finish_c - FRIDGE_C))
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

/// One steam stop, recorded for the later `a + b × grams` model (A11), and
/// what a guided or learned point is made from.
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
