//! Time to ready (#671, #1485): the pure maths behind "ready in 1:48" while
//! the DE1 heats after a wake.
//!
//! de1app shows "(heating)" while the group head is more than 5 °C under the
//! espresso temperature (`de1plus/vars.tcl:827`, `group_head_heating_text`)
//! and Decenza shows a Heating phase for Idle + Heating / `FinalHeating`, with
//! Ready / Stabilising as ready (`src/machine/machinestate.cpp:515-521`);
//! neither says when it ends. Crema keeps both rules (the firmware decides
//! Ready; the group-head temperature is the reading) and adds the estimate:
//!
//! - **Finish line:** a DE1 says Ready with the head about
//!   [`READY_OFFSET_C`] under its target ([`ready_c`]): 77.7 °C of 88 in our
//!   recording, 83.7–83.9 °C of 94 in four warm-ups of another machine
//!   (decentespresso/decaid#1396). A Bengle heats to its full target, as
//!   decaid has it.
//! - **Curve:** the head stands still for about [`START_DELAY_S`], then heats
//!   at [`FAST_C_PER_S`] up to [`KNEE_C`] and at [`SLOW_C_PER_S`] above
//!   ([`curve_s`]; measured in decentespresso/decaid#1440). No Bengle has been
//!   recorded: it takes the same rates, and its pace corrects them.
//! - **Pace:** one number per machine, its time against the curve's, learned
//!   from earlier warm-ups ([`learned_pace`]) when they're clearly off the
//!   curve, and refined during this one ([`live_pace`]).
//! - **After Ready:** a DE1's group goes on warming to its target, another 84 s
//!   to within 0.5 °C of it in one of decentespresso/decaid#1396's
//!   recordings. A quiet line says so ([`still_warming`], #1486); Ready is
//!   Ready all the same.
//! - **Copy:** the words every surface shows ([`time_to_ready_copy`]), the
//!   conformance-pinned rule both shells call, and the seconds between two
//!   updates ([`time_to_ready_tick`]).
//!
//! The session, the countdown and the learning live in `de1-app`'s
//! `WarmupTracker`; this module has no clock and no state.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use typeshare::typeshare;

/// A DE1 says Ready with the group head this far under its target, °C.
pub const READY_OFFSET_C: f32 = 10.0;
/// The head heats fast up to here, slower above, °C.
pub const KNEE_C: f32 = 63.0;
/// Up to [`KNEE_C`], °C/s.
pub const FAST_C_PER_S: f64 = 0.72;
/// Above [`KNEE_C`], °C/s.
pub const SLOW_C_PER_S: f64 = 0.30;
/// After Ready the group counts as warm this close to its target, °C.
pub const WARM_WITHIN_C: f32 = 1.0;
/// How long the head stands still before it heats, seconds.
pub const START_DELAY_S: f64 = 10.0;
/// While the head hasn't moved, at least this much of the delay is still to
/// go, seconds.
const MIN_DELAY_S: f64 = 2.0;
/// The head has moved, and this warm-up's own pace counts, from this rise on
/// (°C): well past the sensor's noise.
pub const MOVED_C: f32 = 3.0;
/// The pace known before this warm-up weighs as much as this many curve
/// seconds of it.
const PACE_WEIGHT_S: f64 = 30.0;
/// A pace outside this isn't believed: a row's is left out, a live one is
/// held at the end.
const PACE_RANGE: std::ops::RangeInclusive<f64> = 0.5..=2.5;
/// A learned pace this near 1 is a usual machine: the curve is no more exact
/// than that, and correcting by it makes the countdown worse.
const USUAL_PACE: std::ops::RangeInclusive<f64> = 0.8..=1.2;
/// A warm-up shorter than this on the curve (seconds, without the delay)
/// says nothing about the pace.
pub const MIN_CURVE_S: f64 = 5.0;
/// "Usually takes" needs this many learned warm-ups.
pub const TYPICAL_MIN_ROWS: usize = 3;
/// A usual warm-up shorter than this isn't worth saying, seconds.
const TYPICAL_MIN_S: f64 = 15.0;
/// The learned rows kept per machine, the newest.
pub const MODEL_ROWS: usize = 30;
/// An estimate over this (s) is no estimate: "Heating" alone.
pub const MAX_ETA_S: f64 = 1_200.0;
/// Under this many seconds the readout is "Almost ready".
pub const ALMOST_READY_S: u32 = 5;
/// From [`ALMOST_READY_S`] to [`MINUTES_ABOVE_S`] the coarse words move in
/// steps of this many seconds ("1:45").
pub const STEP_S: u32 = 15;
/// Over this many seconds the coarse words are whole minutes ("~4 min").
pub const MINUTES_ABOVE_S: u32 = 120;
/// The version [`WarmupModel`] writes.
pub const MODEL_VERSION: u32 = 1;

/// Where the time to ready stands.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum TtrStatus {
    /// Not heating after a wake (or a firmware flash, or a read-only core).
    #[default]
    Inactive,
    /// Heating, before the first temperature sample.
    Learning,
    /// Heating, with an estimate: `secs` is the time still to go.
    Estimating,
    /// Heating, under [`ALMOST_READY_S`] to go, or the head at the ready point
    /// already (no `secs` then: how long the firmware still takes isn't known).
    AlmostReady,
    /// The firmware left Heating for Ready; `warmed_up_in_s` says how long it
    /// took. Shown for a minute, or while `still_warming`, then
    /// [`TtrStatus::Inactive`].
    Ready,
    /// Heating with no estimate: no target yet, the heating stalled, or an
    /// estimate over [`MAX_ETA_S`]. "Heating" plus the temperatures.
    NoEstimate,
}

/// What the estimate rests on.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TtrSource {
    /// This machine's earlier warm-ups; this one hasn't moved yet.
    Learned,
    /// How fast this warm-up goes, nothing learned before it.
    Live,
    /// Both.
    Blend,
}

/// The time to ready, as every surface shows it (`Event::TimeToReady`).
/// Emitted when its coarse words, its status or its countdown's rate change,
/// never per sample: a screen counts the seconds in between with
/// [`time_to_ready_tick`].
#[typeshare]
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimeToReadyView {
    /// Where it stands.
    pub status: TtrStatus,
    /// Whole seconds still to go when this view was made; `null` with no
    /// estimate.
    pub secs: Option<u32>,
    /// How many seconds of `secs` pass in one real second until the next
    /// view: 1, or a little less or more while a correction is worked in, so
    /// the countdown never jumps. `null` (an older hub's) is 1.
    pub countdown_rate: Option<f32>,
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
    /// Where the head is when the machine says Ready ([`ready_c`]), °C: the
    /// end of the bar and of the projection. `null` before the target's read.
    pub ready_c: Option<f32>,
    /// How far from the start temperature to the ready point the head has
    /// come, 0–1; `null` without both ends.
    pub progress: Option<f32>,
    /// What the estimate rests on; `null` with none, or with a DE1's usual
    /// heating only.
    pub source: Option<TtrSource>,
    /// The learned warm-ups the estimate uses: 0 for a machine that heats as
    /// usual.
    pub prior_rows: u32,
    /// With [`TtrStatus::Ready`]: how long the warm-up took, seconds.
    pub warmed_up_in_s: Option<u32>,
    /// With [`TtrStatus::Ready`]: the group is still warming to its target
    /// (#1486). `head_c` then moves in steps of about 1 °C. `null` (also an
    /// older hub's) is no.
    pub still_warming: Option<bool>,
}

/// One group-head reading.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HeatSample {
    /// When it arrived, ms (any monotonic clock).
    pub at_ms: u64,
    /// The group-head temperature, °C.
    pub head_c: f32,
}

/// Where the group head is when the machine says Ready, °C. A model not read
/// yet counts as a DE1 (`bengle` false).
#[must_use]
pub fn ready_c(target_c: f32, bengle: bool) -> f32 {
    if bengle {
        target_c
    } else {
        target_c - READY_OFFSET_C
    }
}

/// Whether a group at `head_c` still has some way to its target after Ready.
#[must_use]
pub fn still_warming(head_c: f32, target_c: f32) -> bool {
    target_c - head_c > WARM_WITHIN_C
}

/// Seconds the usual curve takes from `head_c` to `ready_c`, without the
/// delay at the start; 0 at or past it.
#[must_use]
pub fn curve_s(head_c: f32, ready_c: f32) -> f64 {
    let fast = f64::from((KNEE_C.min(ready_c) - head_c).max(0.0));
    let slow = f64::from((ready_c - head_c.max(KNEE_C)).max(0.0));
    fast / FAST_C_PER_S + slow / SLOW_C_PER_S
}

/// Seconds to go while the head hasn't moved, `waited_s` into the delay.
#[must_use]
pub fn standing_eta_s(pace: f64, head_c: f32, ready_c: f32, waited_s: f64) -> f64 {
    pace * (curve_s(head_c, ready_c) + (START_DELAY_S - waited_s).max(MIN_DELAY_S))
}

/// This warm-up's pace: `took_s` real seconds for `covered_s` seconds of the
/// curve, with `before` (the learned pace, or 1) as [`PACE_WEIGHT_S`] more.
#[must_use]
pub fn live_pace(before: f64, took_s: f64, covered_s: f64) -> f64 {
    let pace = PACE_WEIGHT_S.mul_add(before, took_s) / (covered_s.max(0.0) + PACE_WEIGHT_S);
    pace.clamp(*PACE_RANGE.start(), *PACE_RANGE.end())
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

/// The machine's pace against the curve (1.2: a fifth slower), and how many
/// rows it rests on. The median of the rows' paces and of one usual warm-up
/// (pace 1), so a single row moves it half way and an odd one can't pull it
/// off; exactly 1 within [`USUAL_PACE`]. A row that says nothing is left out: broken, too short on the curve,
/// or a pace out of [`PACE_RANGE`]. `None` with no row left.
#[must_use]
pub fn learned_pace(rows: &[WarmupRow], bengle: bool) -> Option<(f64, usize)> {
    let mut paces: Vec<f64> = rows
        .iter()
        .filter_map(|r| {
            let curve = curve_s(r.start_head_c, ready_c(r.target_c, bengle));
            let pace = f64::from(r.secs_to_ready) / (curve + START_DELAY_S);
            (r.start_head_c.is_finite() && curve >= MIN_CURVE_S && PACE_RANGE.contains(&pace))
                .then_some(pace)
        })
        .collect();
    let used = paces.len();
    if used == 0 {
        return None;
    }
    paces.push(1.0);
    paces.sort_by(f64::total_cmp);
    let mid = paces.len() / 2;
    let median = if paces.len().is_multiple_of(2) {
        f64::midpoint(paces[mid - 1], paces[mid])
    } else {
        paces[mid]
    };
    let pace = if USUAL_PACE.contains(&median) {
        1.0
    } else {
        median
    };
    Some((pace, used))
}

/// How a time to go reads where it isn't counted down: the tablet's foot, the
/// widget, a screen reader.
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
/// where a surface shows nothing. `value` and `phone` count seconds; `foot`
/// moves in coarse steps.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TtrCopy {
    /// The tablet timer card's eyebrow: "Heating · ready in", "Heating",
    /// "Almost ready", "Ready".
    pub eyebrow: String,
    /// The timer card's readout: "3:12"; empty without a value.
    pub value: String,
    /// The tablet foot meta, and what a screen reader says for the card and
    /// the phone's badge: "Heating · ~3 min", "Almost ready", "Heating".
    pub foot: String,
    /// The phone ready card and remote: "Heating · ready in 3:12".
    pub phone: String,
    /// With Ready: "Warmed up in 0:33", or "Group still warming".
    pub warmed: String,
    /// The temperatures go after `warmed`: "Group still warming · 78° → 88°".
    pub warmed_temps: bool,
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
    let warming = view.still_warming == Some(true);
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
        TtrStatus::Estimating => match view.secs {
            None => heating(),
            Some(secs) if secs < ALMOST_READY_S => almost(source),
            Some(secs) => {
                let value = clock(secs);
                TtrCopy {
                    eyebrow: "Heating · ready in".to_owned(),
                    foot: format!("Heating · {}", readout(secs).text()),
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
            warmed: if warming {
                "Group still warming".to_owned()
            } else {
                view.warmed_up_in_s
                    .map(|s| format!("Warmed up in {}", clock(s)))
                    .unwrap_or_default()
            },
            warmed_temps: warming,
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

/// A [`TimeToReadyView`] some time after it was made, for a screen that
/// counts the seconds down by itself.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TtrTick {
    /// The view with the seconds left now.
    pub view: TimeToReadyView,
    /// Its words.
    pub copy: TtrCopy,
    /// Look again after this many ms; `null` when nothing changes any more
    /// until the next view.
    pub next_ms: Option<u32>,
}

/// `view` after `elapsed_ms` on the screen's own clock since it came: a
/// remote needs no clock in common with its hub.
#[must_use]
pub fn time_to_ready_tick(view: &TimeToReadyView, elapsed_ms: u32) -> TtrTick {
    let mut view = view.clone();
    let mut next_ms = None;
    if let Some(secs) = view.secs {
        let rate = view
            .countdown_rate
            .map(f64::from)
            .filter(|r| r.is_finite() && *r > 0.0)
            .unwrap_or(1.0);
        // The whole seconds gone. The slack is for a timer's own rounding.
        let gone = (f64::from(elapsed_ms) * rate / 1000.0 + 1e-3).floor();
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // 0..=u32::MAX
        let left = secs.saturating_sub(gone as u32);
        // Time's up and still heating: how much longer isn't known.
        view.secs = (left > 0).then_some(left);
        if view.status == TtrStatus::Estimating {
            if left < ALMOST_READY_S {
                view.status = TtrStatus::AlmostReady;
            } else {
                let next = (gone + 1.0) * 1000.0 / rate - f64::from(elapsed_ms);
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // over 0
                let next = next.ceil().max(1.0) as u32;
                next_ms = Some(next);
            }
        }
    }
    TtrTick {
        copy: time_to_ready_copy(&view),
        view,
        next_ms,
    }
}

/// JSON-bridged [`time_to_ready_tick`]: a [`TimeToReadyView`] JSON in, a
/// [`TtrTick`] JSON out.
///
/// # Errors
/// The JSON parse error string on a malformed `input_json`.
pub fn time_to_ready_tick_json(input_json: &str, elapsed_ms: u32) -> Result<String, String> {
    let view: TimeToReadyView = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&time_to_ready_tick(&view, elapsed_ms)).map_err(|e| e.to_string())
}

/// The usual warm-up of machine `serial` from `head_c` to its ready point at
/// `target_c`, whole seconds, from the learned blob: what the countdown would
/// start at. `model` is the `MachineModel` register, when read. `None` with
/// too few learned, or already warm.
#[must_use]
pub fn typical_warmup_s(
    model_json: &str,
    serial: u32,
    model: Option<u32>,
    head_c: f32,
    target_c: f32,
) -> Option<u32> {
    let bengle = model.is_some_and(de1_protocol::is_bengle_model);
    let ready = ready_c(target_c, bengle);
    let learned = WarmupModel::load_json(Some(model_json));
    let (pace, _) =
        learned_pace(learned.rows(serial), bengle).filter(|(_, n)| *n >= TYPICAL_MIN_ROWS)?;
    if curve_s(head_c, ready) <= 0.0 {
        return None;
    }
    let secs = standing_eta_s(pace, head_c, ready, 0.0);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // checked range
    (TYPICAL_MIN_S..=MAX_ETA_S)
        .contains(&secs)
        .then(|| secs.round() as u32)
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

    fn row(start: f32, target: f32, secs: f32) -> WarmupRow {
        WarmupRow {
            start_head_c: start,
            target_c: target,
            secs_to_ready: secs,
            slept_min: None,
            at_ms: 0,
        }
    }

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 0.05
    }

    #[test]
    fn the_ready_point_is_10_c_under_a_de1s_target() {
        assert!((ready_c(88.0, false) - 78.0).abs() < 1e-6);
        assert!((ready_c(88.0, true) - 88.0).abs() < 1e-6);
    }

    #[test]
    fn the_curve_bends_at_63_c() {
        // 63 → 84 at 0.3 °C/s.
        assert!(near(curve_s(63.0, 84.0), 70.0));
        // 27 → 63 at 0.72 °C/s on top.
        assert!(near(curve_s(27.0, 84.0), 120.0));
        // A ready point under the bend.
        assert!(near(curve_s(27.0, 45.0), 25.0));
        // At or past it.
        assert!(near(curve_s(84.0, 84.0), 0.0));
        assert!(near(curve_s(90.0, 84.0), 0.0));
    }

    /// decentespresso/decaid#1396's overnight-cold warm-up, target 94 °C: the
    /// curve alone is within 5 s of the time left all the way.
    #[test]
    fn the_curve_fits_a_recorded_cold_start() {
        for (head, left) in [
            (24.4, 123.0),
            (39.7, 103.0),
            (56.0, 83.0),
            (61.9, 73.0),
            (64.4, 63.0),
            (70.8, 43.0),
            (76.9, 23.0),
            (82.8, 3.0),
        ] {
            let eta = curve_s(head, ready_c(94.0, false));
            assert!((eta - left).abs() <= 5.0, "{head} °C: {eta} of {left}");
        }
        assert!((standing_eta_s(1.0, 18.9, 84.0, 0.0) - 143.0).abs() <= 5.0);
    }

    #[test]
    fn a_still_head_uses_up_the_delay_but_for_2_s() {
        // 72 → 78: 20 s of curve.
        assert!(near(standing_eta_s(1.0, 72.0, 78.0, 0.0), 30.0));
        assert!(near(standing_eta_s(1.0, 72.0, 78.0, 6.0), 24.0));
        assert!(near(standing_eta_s(1.0, 72.0, 78.0, 60.0), 22.0));
        assert!(near(standing_eta_s(1.5, 72.0, 78.0, 0.0), 45.0));
    }

    #[test]
    fn the_live_pace_moves_off_the_known_one_slowly() {
        assert!(near(live_pace(1.0, 0.0, 0.0), 1.0));
        // A machine at half speed: 20 s for 10 s of curve, then for much more.
        assert!(near(live_pace(1.0, 20.0, 10.0), 50.0 / 40.0));
        assert!(live_pace(1.0, 800.0, 400.0) > 1.9);
        // Held at the ends.
        assert!(near(live_pace(1.0, 1_000.0, 0.0), 2.5));
        assert!(near(live_pace(1.0, 0.0, 1_000.0), 0.5));
    }

    /// 27 °C to an 88 °C target takes the curve 50 + 50 s, and the delay 10.
    const USUAL_S: f32 = 110.0;

    #[test]
    fn the_pace_is_the_median_of_the_rows_and_a_usual_warm_up() {
        assert_eq!(learned_pace(&[], false), None);
        let slow = row(27.0, 88.0, USUAL_S * 1.5);
        // One row: half way.
        let (pace, used) = learned_pace(std::slice::from_ref(&slow), false).expect("a pace");
        assert_eq!(used, 1);
        assert!(near(pace, 1.25));
        // Two agreeing rows settle it.
        let (pace, _) = learned_pace(&vec![slow.clone(); 2], false).expect("a pace");
        assert!(near(pace, 1.5));
        // The pace holds for any start and target: 63 °C to a 94 °C target is
        // 70 + 10 s of curve and delay.
        let rows = [slow.clone(), row(63.0, 94.0, 80.0 * 1.5)];
        let (pace, _) = learned_pace(&rows, false).expect("a pace");
        assert!(near(pace, 1.5));
        // A Bengle's row ran to the full target: 33.3 s more curve.
        let (pace, _) = learned_pace(&vec![row(27.0, 88.0, 143.33); 2], true).expect("a pace");
        assert!(near(pace, 1.0));
    }

    #[test]
    fn a_pace_within_20_percent_is_a_usual_machine() {
        let pace = |of: f32| {
            let (pace, used) =
                learned_pace(&vec![row(27.0, 88.0, USUAL_S * of); 4], false).expect("a pace");
            assert_eq!(used, 4);
            pace
        };
        for of in [0.81, 0.9, 1.0, 1.09, 1.16, 1.19] {
            assert!((pace(of) - 1.0).abs() < f64::EPSILON, "{of}");
        }
        for of in [0.6, 0.78, 1.22, 1.5, 2.0] {
            assert!(near(pace(of), f64::from(of)), "{of}");
        }
    }

    #[test]
    fn odd_rows_do_not_move_the_pace() {
        let good = vec![row(27.0, 88.0, USUAL_S * 1.4); 3];
        let odd = [
            row(27.0, 88.0, f32::NAN),
            row(f32::NAN, 88.0, 100.0),
            row(27.0, f32::INFINITY, 100.0),
            row(27.0, 88.0, 0.0),
            row(27.0, 88.0, -40.0),
            // Left heating for an hour.
            row(27.0, 88.0, 3_600.0),
            // Warm already: nothing to measure.
            row(77.0, 88.0, 12.0),
            row(85.0, 88.0, 5.0),
        ];
        assert_eq!(learned_pace(&odd, false), None);
        let mut rows = good;
        rows.extend(odd);
        // A believable but odd one is outvoted.
        rows.push(row(27.0, 88.0, USUAL_S * 2.4));
        let (pace, used) = learned_pace(&rows, false).expect("a pace");
        assert_eq!(used, 4);
        assert!(near(pace, 1.4));
    }

    #[test]
    fn the_usual_warm_up_is_what_the_countdown_starts_at() {
        let mut model = WarmupModel::default();
        let typical =
            |model: &WarmupModel, m, head| typical_warmup_s(&model.to_json(), 7, m, head, 88.0);
        for n in 0..3 {
            assert_eq!(typical(&model, None, 27.0), None, "{n} rows");
            model.learn(7, row(27.0, 88.0, USUAL_S * 1.4));
        }
        assert_eq!(typical(&model, None, 27.0), Some(154));
        assert_eq!(typical(&model, Some(3), 27.0), Some(154));
        // 63 → 78 is 50 s of curve.
        assert_eq!(typical(&model, None, 63.0), Some(84));
        // At the ready point already.
        assert_eq!(typical(&model, None, 78.0), None);
        // Another machine.
        assert_eq!(
            typical_warmup_s(&model.to_json(), 8, None, 27.0, 88.0),
            None
        );
        // Rows of an older version, in its own format.
        let old = r#"{"v":1,"machines":{"7":[
            {"startHeadC":27.0,"targetC":88.0,"secsToReady":154.0,"sleptMin":480,"atMs":1},
            {"startHeadC":27.0,"targetC":88.0,"secsToReady":154.0,"sleptMin":null,"atMs":2},
            {"startHeadC":63.0,"targetC":88.0,"secsToReady":84.0,"sleptMin":9,"atMs":3}]}}"#;
        assert_eq!(typical_warmup_s(old, 7, None, 27.0, 88.0), Some(154));
    }

    #[test]
    fn coarse_words_at_their_boundaries() {
        assert_eq!(readout(0).text(), "Almost ready");
        assert_eq!(readout(4), Readout::AlmostReady);
        assert_eq!(readout(5), Readout::Clock(15));
        assert_eq!(readout(15), Readout::Clock(15));
        assert_eq!(readout(16), Readout::Clock(30));
        assert_eq!(readout(105), Readout::Clock(105));
        assert_eq!(readout(119), Readout::Clock(120));
        assert_eq!(readout(120), Readout::Clock(120));
        assert_eq!(readout(121), Readout::Minutes(2));
        assert_eq!(readout(210), Readout::Minutes(4));
        assert_eq!(Readout::Clock(105).text(), "1:45");
        assert_eq!(Readout::Minutes(4).text(), "~4 min");
    }

    fn estimating(secs: u32) -> TimeToReadyView {
        TimeToReadyView {
            status: TtrStatus::Estimating,
            secs: Some(secs),
            source: Some(TtrSource::Blend),
            prior_rows: 6,
            ..TimeToReadyView::default()
        }
    }

    #[test]
    fn copy_covers_each_status() {
        let est = time_to_ready_copy(&estimating(170));
        assert_eq!(est.eyebrow, "Heating · ready in");
        assert_eq!(est.value, "2:50");
        assert_eq!(est.foot, "Heating · ~3 min");
        assert_eq!(est.phone, "Heating · ready in 2:50");
        assert_eq!(est.source, "from your last 6 cold starts");
        assert!(est.has_eta && !est.show_temps);
        let none = time_to_ready_copy(&TimeToReadyView {
            status: TtrStatus::NoEstimate,
            ..TimeToReadyView::default()
        });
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
    fn a_tick_counts_whole_seconds() {
        let v = estimating(48);
        let at = |ms| time_to_ready_tick(&v, ms);
        assert_eq!((at(0).view.secs, at(0).next_ms), (Some(48), Some(1_000)));
        assert_eq!((at(990).view.secs, at(990).next_ms), (Some(48), Some(10)));
        assert_eq!(
            (at(1_000).view.secs, at(1_000).next_ms),
            (Some(47), Some(1_000))
        );
        assert_eq!(at(3_400).copy.value, "0:45");
        assert_eq!(at(3_400).next_ms, Some(600));
        // "Almost ready" from 4 s on, and the ticking stops.
        assert_eq!(at(43_000).copy.value, "0:05");
        let almost = at(44_000);
        assert_eq!(almost.view.status, TtrStatus::AlmostReady);
        assert_eq!(almost.copy.phone, "Almost ready");
        assert_eq!(almost.next_ms, None);
        assert_eq!(at(47_500).view.secs, Some(1));
        assert_eq!(at(u32::MAX).view.secs, None);
    }

    #[test]
    fn a_tick_follows_the_rate() {
        let v = TimeToReadyView {
            countdown_rate: Some(0.5),
            ..estimating(48)
        };
        assert_eq!(time_to_ready_tick(&v, 1_900).view.secs, Some(48));
        assert_eq!(time_to_ready_tick(&v, 1_900).next_ms, Some(100));
        assert_eq!(time_to_ready_tick(&v, 2_000).view.secs, Some(47));
        let bad = TimeToReadyView {
            countdown_rate: Some(0.0),
            ..estimating(48)
        };
        assert_eq!(time_to_ready_tick(&bad, 2_000).view.secs, Some(46));
    }

    #[test]
    fn nothing_to_count_never_ticks() {
        for status in [
            TtrStatus::Inactive,
            TtrStatus::Learning,
            TtrStatus::AlmostReady,
            TtrStatus::Ready,
            TtrStatus::NoEstimate,
        ] {
            let v = TimeToReadyView {
                status,
                ..TimeToReadyView::default()
            };
            let tick = time_to_ready_tick(&v, 60_000);
            assert_eq!((tick.view, tick.next_ms), (v, None));
        }
    }

    /// An older hub's view has neither the rate nor the ready point.
    #[test]
    fn an_older_hubs_view_still_ticks() {
        let json = r#"{"status":"Estimating","secs":105,"readyAtMs":1,"headC":70.0,"targetC":88.0,"progress":0.4,"source":"Live","priorRows":0,"warmedUpInS":null}"#;
        let tick: TtrTick =
            serde_json::from_str(&time_to_ready_tick_json(json, 2_000).expect("a tick"))
                .expect("JSON");
        assert_eq!(tick.copy.value, "1:43");
        assert_eq!(tick.view.ready_c, None);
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
