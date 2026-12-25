//! Time to ready (#671): the pure maths behind "ready in ~3 min" while the
//! DE1 heats after a wake.
//!
//! Neither prior app estimates it. de1app shows "(heating)" while the group
//! head is more than 5 °C under the espresso temperature
//! (`de1plus/vars.tcl:827`, `group_head_heating_text`) and Decenza shows a
//! Heating phase for Idle + Heating / FinalHeating, with Ready / Stabilising
//! as ready (`src/machine/machinestate.cpp:515-521`). Crema keeps both rules
//! (the firmware decides Ready; the group-head temperature is the reading)
//! and adds the estimate:
//!
//! - **Live:** a least-squares slope of the group-head temperature over the
//!   last [`LIVE_WINDOW_MS`] ([`slope_fit`], [`live_eta_s`]).
//! - **Prior:** the median of the [`PRIOR_NEAREST`] learned warm-ups nearest
//!   in (start temperature, target), each scaled to the degrees still to go
//!   ([`prior_eta_s`]).
//! - **Blend:** the live value's weight grows to 1 over its first
//!   [`BLEND_FULL_LIVE_S`] ([`blend`]).
//! - **Copy:** the words every surface shows ([`time_to_ready_copy`]), the
//!   conformance-pinned rule both shells call.
//!
//! The session, the display hold and the learning live in
//! `de1-app`'s `WarmupTracker`; this module has no clock and no state.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use typeshare::typeshare;

/// The live slope's window: samples older than this before the newest drop.
pub const LIVE_WINDOW_MS: u64 = 20_000;
/// The live slope needs at least this many samples in its window.
pub const LIVE_MIN_SAMPLES: usize = 8;
/// …spanning at least this long.
pub const LIVE_MIN_SPAN_MS: u64 = 6_000;
/// A slope at or under this (°C/s) gives no live value: the head isn't
/// warming measurably.
pub const LIVE_MIN_SLOPE_C_PER_S: f64 = 0.01;
/// The prior uses this many learned rows, the nearest first.
pub const PRIOR_NEAREST: usize = 6;
/// With fewer learned rows than this there is no prior.
pub const PRIOR_MIN_ROWS: usize = 3;
/// The learned rows kept per machine, the newest.
pub const MODEL_ROWS: usize = 30;
/// The live value's blend weight reaches 1 after this many seconds of it.
pub const BLEND_FULL_LIVE_S: f64 = 60.0;
/// An estimate over this (s) is no estimate: "Heating" alone.
pub const MAX_ETA_S: f64 = 1_200.0;
/// Under this many seconds the readout is "Almost ready".
pub const ALMOST_READY_S: u32 = 15;
/// The group within this of its target (°C) while still heating is "Almost
/// ready" too.
pub const ALMOST_READY_C: f32 = 0.3;
/// From [`ALMOST_READY_S`] to [`MINUTES_ABOVE_S`] the readout moves in steps
/// of this many seconds ("1:45").
pub const STEP_S: u32 = 15;
/// Over this many seconds the readout is whole minutes ("~4 min").
pub const MINUTES_ABOVE_S: u32 = 120;
/// The version [`WarmupModel`] writes.
pub const MODEL_VERSION: u32 = 1;
/// A learned row whose target is less than this over its start temperature
/// can't be scaled to another warm-up: it's left out of the prior.
const MIN_ROW_RISE_C: f32 = 0.5;

/// Where the time to ready stands.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum TtrStatus {
    /// Not heating after a wake (or a firmware flash, or a read-only core).
    #[default]
    Inactive,
    /// Heating, the live window still filling and nothing learned to go on.
    Learning,
    /// Heating, with an estimate: `secs` is the time still to go.
    Estimating,
    /// Heating, under [`ALMOST_READY_S`] to go or the group within
    /// [`ALMOST_READY_C`] of its target.
    AlmostReady,
    /// The firmware left Heating for Ready; `warmed_up_in_s` says how long it
    /// took. Shown for a minute, then [`TtrStatus::Inactive`].
    Ready,
    /// Heating with no estimate: no target yet, the head not warming, or an
    /// estimate over [`MAX_ETA_S`]. "Heating" plus the temperatures.
    NoEstimate,
}

/// What the estimate rests on.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TtrSource {
    /// Earlier warm-ups on this machine only.
    Learned,
    /// The live heating rate only.
    Live,
    /// Both, the live rate not yet fully trusted.
    Blend,
}

/// The time to ready, as every surface shows it (`Event::TimeToReady`).
/// Emitted when its words or status change, never per sample.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimeToReadyView {
    /// Where it stands.
    pub status: TtrStatus,
    /// Whole seconds still to go when this view was made; `null` with no
    /// estimate. [`time_to_ready_copy`] rounds it for display.
    pub secs: Option<u32>,
    /// When the machine should be ready, in the core's clock (the `now_ms`
    /// the shell passes in); `null` with no estimate. A shell wanting a wall
    /// time adds `secs` to its own clock on receipt.
    #[typeshare(serialized_as = "Option<U64>")]
    pub ready_at_ms: Option<u64>,
    /// The group-head temperature, °C; `null` before a sample.
    pub head_c: Option<f32>,
    /// The group target (`ShotSettingsRead.group_temp`), °C; `null` before
    /// it's read.
    pub target_c: Option<f32>,
    /// How far from the start temperature to the target the head has come,
    /// 0–1; `null` without both ends.
    pub progress: Option<f32>,
    /// What the estimate rests on; `null` with none.
    pub source: Option<TtrSource>,
    /// The learned warm-ups the prior used (0 when it had none).
    pub prior_rows: u32,
    /// With [`TtrStatus::Ready`]: how long the warm-up took, seconds.
    pub warmed_up_in_s: Option<u32>,
}

/// One group-head reading for the live slope.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HeatSample {
    /// When it arrived, ms (any monotonic clock).
    pub at_ms: u64,
    /// The group-head temperature, °C.
    pub head_c: f32,
}

/// A least-squares line through the live window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LiveFit {
    /// °C per second.
    pub slope_c_per_s: f64,
    /// The samples it used.
    pub samples: usize,
    /// From the oldest to the newest of them, ms.
    pub span_ms: u64,
}

/// The slope of the group-head temperature over the [`LIVE_WINDOW_MS`] before
/// the newest sample. `None` with fewer than [`LIVE_MIN_SAMPLES`] in it or a
/// span under [`LIVE_MIN_SPAN_MS`]. `samples` must be in arrival order.
#[must_use]
pub fn slope_fit(samples: &[HeatSample]) -> Option<LiveFit> {
    let newest = samples.last()?.at_ms;
    let from = newest.saturating_sub(LIVE_WINDOW_MS);
    let window: Vec<&HeatSample> = samples.iter().filter(|s| s.at_ms >= from).collect();
    let span_ms = newest - window.first()?.at_ms;
    if window.len() < LIVE_MIN_SAMPLES || span_ms < LIVE_MIN_SPAN_MS {
        return None;
    }
    let origin = window[0].at_ms;
    #[allow(clippy::cast_precision_loss)] // ms offsets inside a 20 s window
    let points: Vec<(f64, f64)> = window
        .iter()
        .map(|s| ((s.at_ms - origin) as f64 / 1000.0, f64::from(s.head_c)))
        .collect();
    #[allow(clippy::cast_precision_loss)]
    let n = points.len() as f64;
    let mean_t = points.iter().map(|p| p.0).sum::<f64>() / n;
    let mean_c = points.iter().map(|p| p.1).sum::<f64>() / n;
    let sxx: f64 = points.iter().map(|p| (p.0 - mean_t).powi(2)).sum();
    let sxy: f64 = points.iter().map(|p| (p.0 - mean_t) * (p.1 - mean_c)).sum();
    if sxx <= 0.0 {
        return None;
    }
    Some(LiveFit {
        slope_c_per_s: sxy / sxx,
        samples: window.len(),
        span_ms,
    })
}

/// Seconds to `target_c` at the fitted rate: `(target − head) / slope`.
/// `None` when the slope is at or under [`LIVE_MIN_SLOPE_C_PER_S`].
#[must_use]
pub fn live_eta_s(fit: &LiveFit, head_c: f32, target_c: f32) -> Option<f64> {
    if fit.slope_c_per_s <= LIVE_MIN_SLOPE_C_PER_S {
        return None;
    }
    Some((f64::from(target_c - head_c) / fit.slope_c_per_s).max(0.0))
}

/// One completed warm-up on a machine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WarmupRow {
    /// The group-head temperature at the session's first sample, °C.
    pub start_head_c: f32,
    /// The group target it heated to, °C.
    pub target_c: f32,
    /// From the first sample to the firmware's Ready, seconds.
    pub secs_to_ready: f32,
    /// Minutes since the machine last went to sleep, when known.
    pub slept_min: Option<u32>,
    /// When it finished, in the core's clock.
    pub at_ms: u64,
}

/// The learned estimate: the [`PRIOR_NEAREST`] rows nearest in
/// `(start_head_c, target_c)`, each row's `secs_to_ready` scaled by
/// `(target − head) / (target_row − start_head_row)`, and the median.
/// `Some((secs, rows_used))`; `None` with fewer than [`PRIOR_MIN_ROWS`]
/// usable rows.
#[must_use]
pub fn prior_eta_s(rows: &[WarmupRow], head_c: f32, target_c: f32) -> Option<(f64, usize)> {
    let mut usable: Vec<&WarmupRow> = rows
        .iter()
        .filter(|r| {
            r.target_c - r.start_head_c >= MIN_ROW_RISE_C
                && r.secs_to_ready.is_finite()
                && r.secs_to_ready >= 0.0
        })
        .collect();
    if usable.len() < PRIOR_MIN_ROWS {
        return None;
    }
    let distance = |r: &WarmupRow| {
        let dh = f64::from(r.start_head_c - head_c);
        let dt = f64::from(r.target_c - target_c);
        dh.hypot(dt)
    };
    usable.sort_by(|a, b| distance(a).total_cmp(&distance(b)));
    usable.truncate(PRIOR_NEAREST);
    let to_go = f64::from((target_c - head_c).max(0.0));
    let mut scaled: Vec<f64> = usable
        .iter()
        .map(|r| f64::from(r.secs_to_ready) * to_go / f64::from(r.target_c - r.start_head_c))
        .collect();
    scaled.sort_by(f64::total_cmp);
    let mid = scaled.len() / 2;
    let median = if scaled.len().is_multiple_of(2) {
        f64::midpoint(scaled[mid - 1], scaled[mid])
    } else {
        scaled[mid]
    };
    Some((median, usable.len()))
}

/// The estimate from what there is. With no live value, the prior or
/// nothing. With both, `w = min(1, live_for_s / 60)` and
/// `eta = w · live + (1 − w) · prior` ([`TtrSource::Blend`], or
/// [`TtrSource::Live`] once `w` is 1). `live` is `(eta_s, live_for_s)`:
/// the live estimate and how long the live samples have been running.
#[must_use]
pub fn blend(live: Option<(f64, f64)>, prior: Option<f64>) -> Option<(f64, TtrSource)> {
    match (live, prior) {
        (None, None) => None,
        (None, Some(prior)) => Some((prior, TtrSource::Learned)),
        (Some((live, _)), None) => Some((live, TtrSource::Live)),
        (Some((live, live_for_s)), Some(prior)) => {
            let w = (live_for_s / BLEND_FULL_LIVE_S).clamp(0.0, 1.0);
            let eta = w.mul_add(live, (1.0 - w) * prior);
            let source = if w >= 1.0 {
                TtrSource::Live
            } else {
                TtrSource::Blend
            };
            Some((eta, source))
        }
    }
}

/// How a time to go reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Readout {
    /// Over [`MINUTES_ABOVE_S`]: "~N min", N rounded to the nearest minute.
    Minutes(u32),
    /// From [`ALMOST_READY_S`] to [`MINUTES_ABOVE_S`]: "m:ss", rounded up to
    /// the next [`STEP_S`].
    Clock(u32),
    /// Under [`ALMOST_READY_S`].
    AlmostReady,
}

/// The readout for `secs` still to go.
#[must_use]
pub fn readout(secs: u32) -> Readout {
    if secs < ALMOST_READY_S {
        Readout::AlmostReady
    } else if secs <= MINUTES_ABOVE_S {
        Readout::Clock(secs.div_ceil(STEP_S) * STEP_S)
    } else {
        Readout::Minutes((secs + 30) / 60)
    }
}

/// `m:ss`.
fn clock(secs: u32) -> String {
    format!("{}:{:02}", secs / 60, secs % 60)
}

impl Readout {
    /// "~4 min", "1:45", or "Almost ready".
    #[must_use]
    pub fn text(self) -> String {
        match self {
            Self::Minutes(m) => format!("~{m} min"),
            Self::Clock(s) => clock(s),
            Self::AlmostReady => "Almost ready".to_owned(),
        }
    }
}

/// The words each surface shows for a [`TimeToReadyView`]. Empty strings
/// where a surface shows nothing.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TtrCopy {
    /// The tablet timer card's eyebrow: "Heating · ready in", "Heating",
    /// "Almost ready", "Ready".
    pub eyebrow: String,
    /// The timer card's readout: "~4 min", "1:45"; empty without a value.
    pub value: String,
    /// The tablet foot meta: "Heating · ~3 min", "Almost ready", "Heating".
    pub foot: String,
    /// The phone ready card and remote: "Heating · ready in ~3 min".
    pub phone: String,
    /// With Ready: "Warmed up in 0:33".
    pub warmed: String,
    /// Where the estimate comes from: "from your last 6 cold starts", "from
    /// the live heating rate".
    pub source: String,
    /// Whether to show the temperatures beside the words ("Heating" with no
    /// estimate shows them).
    pub show_temps: bool,
    /// Whether a value is shown: the saver's "ready about 7:42" line and the
    /// progress bar.
    pub has_eta: bool,
}

/// The words for `view` (#671's copy table). The saver's clock time is the
/// shell's: it adds `secs` to its own clock and formats it locally.
#[must_use]
pub fn time_to_ready_copy(view: &TimeToReadyView) -> TtrCopy {
    let source = match view.source {
        Some(TtrSource::Learned | TtrSource::Blend) if view.prior_rows > 0 => {
            let n = view.prior_rows;
            let noun = if n == 1 { "cold start" } else { "cold starts" };
            format!("from your last {n} {noun}")
        }
        Some(_) => "from the live heating rate".to_owned(),
        None => String::new(),
    };
    let heating = || TtrCopy {
        eyebrow: "Heating".to_owned(),
        foot: "Heating".to_owned(),
        phone: "Heating".to_owned(),
        show_temps: true,
        ..TtrCopy::default()
    };
    let almost = |source: String| TtrCopy {
        eyebrow: "Almost ready".to_owned(),
        foot: "Almost ready".to_owned(),
        phone: "Almost ready".to_owned(),
        source,
        ..TtrCopy::default()
    };
    match view.status {
        TtrStatus::Inactive => TtrCopy::default(),
        TtrStatus::Learning | TtrStatus::NoEstimate => heating(),
        TtrStatus::AlmostReady => almost(source),
        TtrStatus::Estimating => match view.secs.map(readout) {
            None => heating(),
            Some(Readout::AlmostReady) => almost(source),
            Some(r) => {
                let value = r.text();
                TtrCopy {
                    eyebrow: "Heating · ready in".to_owned(),
                    foot: format!("Heating · {value}"),
                    phone: format!("Heating · ready in {value}"),
                    value,
                    source,
                    has_eta: true,
                    ..TtrCopy::default()
                }
            }
        },
        TtrStatus::Ready => TtrCopy {
            eyebrow: "Ready".to_owned(),
            foot: "Ready".to_owned(),
            phone: "Ready".to_owned(),
            warmed: view
                .warmed_up_in_s
                .map(|s| format!("Warmed up in {}", clock(s)))
                .unwrap_or_default(),
            ..TtrCopy::default()
        },
    }
}

/// JSON-bridged [`time_to_ready_copy`]: a [`TimeToReadyView`] JSON in, a
/// [`TtrCopy`] JSON out.
///
/// # Errors
/// The JSON parse error string on a malformed `input_json`.
pub fn time_to_ready_copy_json(input_json: &str) -> Result<String, String> {
    let view: TimeToReadyView = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&time_to_ready_copy(&view)).map_err(|e| e.to_string())
}

/// The usual warm-up of machine `serial` from `head_c` to `target_c`, whole
/// seconds, from the learned blob; `None` with too few learned, or already
/// warm.
#[must_use]
pub fn typical_warmup_s(model_json: &str, serial: u32, head_c: f32, target_c: f32) -> Option<u32> {
    let model = WarmupModel::load_json(Some(model_json));
    let (secs, _) = prior_eta_s(model.rows(serial), head_c, target_c)?;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // checked range
    (secs >= f64::from(ALMOST_READY_S) && secs <= MAX_ETA_S).then(|| secs.round() as u32)
}

/// The learned warm-ups, per machine: the persisted blob. Device-local and
/// not in backups. Keyed by the DE1's serial (MMR `SerialNumber`) as a
/// decimal string.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WarmupModel {
    /// [`MODEL_VERSION`].
    pub v: u32,
    /// Each machine's rows, oldest first, at most [`MODEL_ROWS`].
    pub machines: BTreeMap<String, Vec<WarmupRow>>,
}

impl Default for WarmupModel {
    fn default() -> Self {
        Self {
            v: MODEL_VERSION,
            machines: BTreeMap::new(),
        }
    }
}

impl WarmupModel {
    /// The model in `json`, or an empty one when it's absent, unparsable or
    /// another version.
    #[must_use]
    pub fn load_json(json: Option<&str>) -> Self {
        json.and_then(|raw| serde_json::from_str::<Self>(raw).ok())
            .filter(|m| m.v == MODEL_VERSION)
            .unwrap_or_default()
    }

    /// The model as its blob.
    #[must_use]
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| "{}".to_owned())
    }

    /// The rows learned on machine `serial`.
    #[must_use]
    pub fn rows(&self, serial: u32) -> &[WarmupRow] {
        self.machines
            .get(&serial.to_string())
            .map_or(&[], Vec::as_slice)
    }

    /// Learn `row` on machine `serial`, keeping the newest [`MODEL_ROWS`].
    pub fn learn(&mut self, serial: u32, row: WarmupRow) {
        let rows = self.machines.entry(serial.to_string()).or_default();
        rows.push(row);
        if rows.len() > MODEL_ROWS {
            let excess = rows.len() - MODEL_ROWS;
            rows.drain(..excess);
        }
    }
}

#[cfg(test)]
#[allow(clippy::cast_precision_loss)]
mod tests {
    use super::*;

    fn ramp(n: usize, every_ms: u64, slope_c_per_s: f32) -> Vec<HeatSample> {
        (0..n)
            .map(|i| {
                let at_ms = i as u64 * every_ms;
                HeatSample {
                    at_ms,
                    head_c: 70.0 + slope_c_per_s * at_ms as f32 / 1000.0,
                }
            })
            .collect()
    }

    fn row(start: f32, target: f32, secs: f32) -> WarmupRow {
        WarmupRow {
            start_head_c: start,
            target_c: target,
            secs_to_ready: secs,
            slept_min: None,
            at_ms: 0,
        }
    }

    #[test]
    fn slope_fit_needs_8_samples_over_6_s() {
        // 7 samples over 6 s: too few.
        assert_eq!(slope_fit(&ramp(7, 1_000, 0.2)), None);
        // 8 samples over 5.6 s: too short.
        assert_eq!(slope_fit(&ramp(8, 800, 0.2)), None);
        // 8 samples over 7 s: a fit, at the ramp's slope.
        let fit = slope_fit(&ramp(8, 1_000, 0.2)).expect("a fit");
        assert_eq!(fit.samples, 8);
        assert_eq!(fit.span_ms, 7_000);
        assert!((fit.slope_c_per_s - 0.2).abs() < 1e-4);
        // Only the last 20 s count.
        let fit = slope_fit(&ramp(60, 1_000, 0.2)).expect("a fit");
        assert_eq!(fit.samples, 21);
        assert_eq!(fit.span_ms, 20_000);
    }

    #[test]
    fn live_eta_needs_a_slope_over_0_01() {
        let flat = LiveFit {
            slope_c_per_s: 0.01,
            samples: 8,
            span_ms: 7_000,
        };
        assert_eq!(live_eta_s(&flat, 80.0, 88.0), None);
        let warming = LiveFit {
            slope_c_per_s: 0.2,
            ..flat
        };
        let eta = live_eta_s(&warming, 80.0, 88.0).expect("an eta");
        assert!((eta - 40.0).abs() < 1e-9);
        // Past the target: nothing to go, never negative.
        assert_eq!(live_eta_s(&warming, 89.0, 88.0), Some(0.0));
    }

    #[test]
    fn no_prior_under_3_rows() {
        let rows = vec![row(70.0, 88.0, 300.0), row(72.0, 88.0, 280.0)];
        assert_eq!(prior_eta_s(&rows, 70.0, 88.0), None);
        // A row with no rise can't be scaled and doesn't count.
        let mut flat = rows.clone();
        flat.push(row(88.0, 88.0, 5.0));
        assert_eq!(prior_eta_s(&flat, 70.0, 88.0), None);
        let mut three = rows;
        three.push(row(71.0, 88.0, 290.0));
        assert!(prior_eta_s(&three, 70.0, 88.0).is_some());
    }

    #[test]
    fn prior_scales_the_nearest_6_and_takes_the_median() {
        // Each row heated 18 °C; from 79 °C half is left, so half the time.
        let rows = vec![
            row(70.0, 88.0, 300.0),
            row(70.0, 88.0, 320.0),
            row(70.0, 88.0, 340.0),
            row(70.0, 88.0, 360.0),
            row(70.0, 88.0, 380.0),
            row(70.0, 88.0, 400.0),
            // Far away (a 20 °C start): not among the nearest 6.
            row(20.0, 88.0, 10_000.0),
        ];
        let (eta, used) = prior_eta_s(&rows, 79.0, 88.0).expect("a prior");
        assert_eq!(used, 6);
        // The median of 150, 160, 170, 180, 190, 200.
        assert!((eta - 175.0).abs() < 1e-6);
    }

    #[test]
    fn blend_weight_reaches_live_at_60_s() {
        assert_eq!(blend(None, None), None);
        assert_eq!(blend(None, Some(200.0)), Some((200.0, TtrSource::Learned)));
        assert_eq!(
            blend(Some((100.0, 5.0)), None),
            Some((100.0, TtrSource::Live))
        );
        // At 30 s, half and half.
        let (eta, source) = blend(Some((100.0, 30.0)), Some(200.0)).expect("a blend");
        assert!((eta - 150.0).abs() < 1e-9);
        assert_eq!(source, TtrSource::Blend);
        // From 60 s, live alone.
        assert_eq!(
            blend(Some((100.0, 60.0)), Some(200.0)),
            Some((100.0, TtrSource::Live))
        );
        assert_eq!(
            blend(Some((100.0, 90.0)), Some(200.0)),
            Some((100.0, TtrSource::Live))
        );
    }

    #[test]
    fn rounding_boundaries_14_15_119_120_s() {
        assert_eq!(readout(14), Readout::AlmostReady);
        assert_eq!(readout(15), Readout::Clock(15));
        assert_eq!(readout(16), Readout::Clock(30));
        assert_eq!(readout(105), Readout::Clock(105));
        assert_eq!(readout(119), Readout::Clock(120));
        assert_eq!(readout(120), Readout::Clock(120));
        assert_eq!(readout(121), Readout::Minutes(2));
        assert_eq!(readout(210), Readout::Minutes(4));
        assert_eq!(Readout::Clock(105).text(), "1:45");
        assert_eq!(Readout::Minutes(4).text(), "~4 min");
        assert_eq!(readout(0).text(), "Almost ready");
    }

    #[test]
    fn copy_covers_each_status() {
        let view = |status, secs| TimeToReadyView {
            status,
            secs,
            source: Some(TtrSource::Blend),
            prior_rows: 6,
            ..TimeToReadyView::default()
        };
        let est = time_to_ready_copy(&view(TtrStatus::Estimating, Some(170)));
        assert_eq!(est.eyebrow, "Heating · ready in");
        assert_eq!(est.value, "~3 min");
        assert_eq!(est.foot, "Heating · ~3 min");
        assert_eq!(est.phone, "Heating · ready in ~3 min");
        assert_eq!(est.source, "from your last 6 cold starts");
        assert!(est.has_eta && !est.show_temps);
        let none = time_to_ready_copy(&view(TtrStatus::NoEstimate, None));
        assert_eq!(none.eyebrow, "Heating");
        assert!(none.show_temps && !none.has_eta);
        let ready = time_to_ready_copy(&TimeToReadyView {
            status: TtrStatus::Ready,
            warmed_up_in_s: Some(33),
            ..TimeToReadyView::default()
        });
        assert_eq!(ready.warmed, "Warmed up in 0:33");
        assert_eq!(
            time_to_ready_copy(&TimeToReadyView::default()),
            TtrCopy::default()
        );
    }

    #[test]
    fn corrupt_model_loads_empty() {
        assert_eq!(WarmupModel::load_json(None), WarmupModel::default());
        assert_eq!(
            WarmupModel::load_json(Some("{\"v\":1,\"mach")),
            WarmupModel::default()
        );
        assert_eq!(
            WarmupModel::load_json(Some("{\"v\":2,\"machines\":{}}")),
            WarmupModel::default()
        );
        let mut model = WarmupModel::default();
        model.learn(42, row(70.0, 88.0, 300.0));
        assert_eq!(WarmupModel::load_json(Some(&model.to_json())), model);
    }

    #[test]
    fn model_keeps_the_last_30_per_machine() {
        let mut model = WarmupModel::default();
        for i in 0..35 {
            #[allow(clippy::cast_precision_loss)]
            model.learn(7, row(70.0, 88.0, i as f32));
        }
        model.learn(8, row(70.0, 88.0, 1.0));
        let rows = model.rows(7);
        assert_eq!(rows.len(), MODEL_ROWS);
        assert!((rows[0].secs_to_ready - 5.0).abs() < f32::EPSILON);
        assert_eq!(model.rows(8).len(), 1);
        assert!(model.rows(9).is_empty());
    }
}
