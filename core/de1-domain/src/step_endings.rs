//! What ended each step of a shot (X103): the pressure or flow the step
//! waited for, the weight Crema skipped it at, its time, or the stop.
//!
//! The DE1 sends no reason, so it is worked out from the samples, the profile
//! the shot ran and what Crema itself sent, for a saved shot and for the
//! running one alike. Nothing here is stored. What the evidence doesn't show
//! is [`StepEnded::Unknown`], and the apps then show only the seconds.
//!
//! [`step_end`] is the rule Shot quality uses too
//! ([`crate::shot_quality`]), so the two never tell a shot differently.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use typeshare::typeshare;

use crate::first_step_guard::GUARD_STEP_SECONDS;
use crate::history::StoredShot;
use crate::profile::{BeverageType, Compare, ExitCondition, ExitMetric, Profile, ProfileStep};
use crate::shot::TimedSample;
use crate::stop::StopReason;
use crate::units::{bar_to_psi, grams_to_oz};

/// A step that ran to within this of its set time ended on time, seconds.
const TIME_EXIT_TOLERANCE_S: f64 = 0.25;

/// A longer silence than this at a step's end hides what ended it, seconds.
/// The DE1 sends four samples or more a second.
const MAX_BOUNDARY_GAP_S: f64 = 1.0;

// ── The rule ────────────────────────────────────────────────────────────

/// The recorded value at the step boundary — the last sample at or before
/// `t` (the reading the firmware acted on) — and the sample before it, if the
/// series has one.
pub(crate) fn reading_at(
    series: impl Iterator<Item = (f64, f64)>,
    t: f64,
) -> Option<(f64, Option<f64>)> {
    let mut last: Option<(f64, Option<f64>)> = None;
    for (at, v) in series {
        if at > t {
            break;
        }
        last = Some((v, last.map(|(v, _)| v)));
    }
    last
}

/// Whether a rising signal reached `threshold` within one more sample's worth
/// of the change observed between the previous sample and this one (Decenza
/// `5ae9edfa`, `FrameExit::reachedOver`). The DE1 checks its exit condition
/// an order of magnitude faster than the ~5-10 Hz sample stream, so a
/// fast-rising frame normally crosses its threshold *between* two samples —
/// a fixed margin could never confirm exactly the frames that exit fastest
/// (Decenza #1813: `pressure_over 2.10`, boundary sample 2.048 bar, the one
/// before 1.869 bar → a false "First step skipped"). The tolerance is the
/// measured per-sample change, never a constant: a flat or receding signal,
/// or a boundary with no earlier sample, gets none — so a genuinely skipped
/// frame still lands unconfirmed.
fn reached_over(now: f64, prev: Option<f64>, threshold: f64) -> bool {
    if now >= threshold {
        return true;
    }
    let Some(prev) = prev else {
        return false;
    };
    let rise = now - prev;
    rise > 0.0 && now + rise >= threshold
}

/// [`reached_over`] for a falling signal (`FrameExit::reachedUnder`).
fn reached_under(now: f64, prev: Option<f64>, threshold: f64) -> bool {
    if now <= threshold {
        return true;
    }
    let Some(prev) = prev else {
        return false;
    };
    let fall = prev - now;
    fall > 0.0 && now - fall <= threshold
}

/// A step's pressure or flow limit, and what was read as the step ended.
#[derive(Debug, Clone, Copy)]
pub(crate) struct StepLimit {
    /// Ends the step above the threshold, else below it.
    pub over: bool,
    pub threshold: f64,
    /// [`reading_at`] the step's end.
    pub reading: Option<(f64, Option<f64>)>,
}

impl StepLimit {
    fn reached(self) -> bool {
        // The `> 0` guard on the under arm keeps a zeroed / absent reading
        // from confirming an exit it never saw (Decenza `inferReason`).
        self.reading.is_some_and(|(v, prev)| {
            if self.over {
                reached_over(v, prev, self.threshold)
            } else {
                v > 0.0 && reached_under(v, prev, self.threshold)
            }
        })
    }
}

/// What the samples show of a step's end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StepEndEvidence {
    /// The reading was at the step's limit, or about to cross it.
    Limit,
    /// The step ran its set time.
    Time,
    None,
}

/// What ended a step that ran `ran_s` of its `max_s` seconds (`<= 0` when
/// unknown). A limit the readings confirm comes first, then the time; an
/// unconfirmed one is never guessed (Decenza `maincontroller.cpp:2700-2717`).
pub(crate) fn step_end(limit: Option<StepLimit>, ran_s: f64, max_s: f64) -> StepEndEvidence {
    if limit.is_some_and(StepLimit::reached) {
        StepEndEvidence::Limit
    } else if max_s > 0.0 && ran_s >= max_s - TIME_EXIT_TOLERANCE_S {
        StepEndEvidence::Time
    } else {
        StepEndEvidence::None
    }
}

// ── A shot's steps ──────────────────────────────────────────────────────

/// A skip to the next step that Crema sent the DE1 during a shot.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StepSkip {
    /// The profile step it left, zero-based.
    pub step: u8,
    /// The step's weight that Crema skipped at, grams. Absent: someone asked
    /// for the skip.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grams: Option<f32>,
}

/// How a shot ended, as far as Crema knows.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum ShotStop {
    /// Crema stopped nothing, or an older shot doesn't say.
    #[default]
    Unknown,
    /// The user's Stop in Crema.
    User,
    /// The scale's own button.
    ScaleButton,
    /// The weight target; its grams unless an older shot doesn't have them.
    Weight {
        /// The target that fired.
        grams: Option<f32>,
        /// By estimate, with no scale to read.
        estimated: bool,
    },
    /// The volume target, or the volume Crema falls back on without a scale.
    Volume,
    /// The longest a shot may take.
    MaxTime,
}

/// What ended one step.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum StepEnded {
    /// Its pressure or flow limit.
    Exit(ExitCondition),
    /// Crema skipped it at its weight, grams.
    Weight(f32),
    /// Its time ran out, before `missed` if it waited for one.
    Time {
        /// The limit it had and didn't reach.
        missed: Option<ExitCondition>,
    },
    /// The shot was stopped in it.
    Stop(ShotStop),
    /// The evidence doesn't say.
    Unknown,
}

/// One step a shot ran.
#[derive(Debug, Clone, PartialEq)]
pub struct StepEnding {
    /// The profile step, zero-based.
    pub step: u8,
    /// Its name, or "Step 2" for one without.
    pub name: String,
    /// When it began and ended, shot time in seconds. A running step ends at
    /// the last sample.
    pub start_s: f64,
    pub end_s: f64,
    /// The step the shot is in.
    pub running: bool,
    pub avg_pressure_bar: f32,
    pub avg_flow_ml_s: f32,
    pub ended: StepEnded,
}

/// A shot to read the steps of.
#[derive(Debug, Clone, Copy)]
pub struct StepShot<'a> {
    /// The profile it ran.
    pub profile: &'a Profile,
    pub samples: &'a [TimedSample],
    /// Its length; `None` while it runs.
    pub duration: Option<Duration>,
    pub stop: ShotStop,
    /// The skips Crema sent; `None` when they weren't recorded.
    pub skips: Option<&'a [StepSkip]>,
    /// The first-step guard ran in front of the profile.
    pub first_step_guard: bool,
}

/// The steps `shot` ran, in order, from the step numbers in its samples: a
/// step no sample shows is left out. Empty when they can't be told: a
/// pour-over, no steps, numbers the profile doesn't have, or a finished shot
/// of several steps whose samples all say the first (a record without them).
#[must_use]
pub fn step_endings(shot: &StepShot) -> Vec<StepEnding> {
    let steps = &shot.profile.steps;
    if shot.profile.beverage_type == BeverageType::Pourover {
        return Vec::new();
    }
    let runs: Vec<&[TimedSample]> = shot
        .samples
        .chunk_by(|a, b| a.sample.frame_number == b.sample.frame_number)
        .collect();
    let frame = |run: &[TimedSample]| run[0].sample.frame_number;
    let ordered = runs.windows(2).all(|w| frame(w[0]) < frame(w[1]));
    let known = runs
        .last()
        .is_some_and(|r| usize::from(frame(r)) < steps.len());
    let unnumbered =
        shot.duration.is_some() && steps.len() > 1 && runs.len() == 1 && frame(runs[0]) == 0;
    if !ordered || !known || unnumbered {
        return Vec::new();
    }
    let last_sample_s = shot.samples.last().map_or(0.0, at);
    let shot_end_s = shot
        .duration
        .map_or(last_sample_s, |d| d.as_secs_f64().max(last_sample_s));
    runs.iter()
        .enumerate()
        .map(|(i, run)| {
            let index = frame(run);
            let step = &steps[usize::from(index)];
            // The shot's clock starts with its first step.
            let start_s = if i == 0 { 0.0 } else { at(&run[0]) };
            let next = runs.get(i + 1).map(|next| at(&next[0]));
            let end_s = next.unwrap_or(shot_end_s);
            let running = next.is_none() && shot.duration.is_none();
            StepEnding {
                step: index,
                name: match step.name.trim() {
                    "" => format!("Step {}", u16::from(index) + 1),
                    name => name.to_owned(),
                },
                start_s,
                end_s,
                running,
                avg_pressure_bar: mean(run, |s| s.sample.group_pressure),
                avg_flow_ml_s: mean(run, |s| s.sample.group_flow),
                ended: if running {
                    StepEnded::Unknown
                } else {
                    let seen = boundary_seen(steps, &runs, i, end_s);
                    ended(shot, index, (start_s, end_s), next.is_none(), seen)
                },
            }
        })
        .collect()
}

fn at(sample: &TimedSample) -> f64 {
    sample.elapsed.as_secs_f64()
}

fn mean(run: &[TimedSample], value: impl Fn(&TimedSample) -> f32) -> f32 {
    #[allow(clippy::cast_precision_loss)]
    let n = run.len().max(1) as f32;
    run.iter().map(value).sum::<f32>() / n
}

/// Whether the samples cover the end of run `i` at `end_s`: no silence there,
/// and no step between it and its neighbour that no sample shows. One of no
/// length hides nothing.
fn boundary_seen(steps: &[ProfileStep], runs: &[&[TimedSample]], i: usize, end_s: f64) -> bool {
    let frame = |i: usize| usize::from(runs[i][0].sample.frame_number);
    let unseen = |from: usize, to: usize| steps[from..to].iter().any(|s| s.duration_seconds > 0.0);
    let gap_s = runs[i].last().map_or(f64::INFINITY, |s| end_s - at(s));
    gap_s <= MAX_BOUNDARY_GAP_S
        && !(i == 0 && unseen(0, frame(0)))
        && !(i + 1 < runs.len() && unseen(frame(i) + 1, frame(i + 1)))
}

/// What ended step `index`. What Crema recorded counts always; a limit or the
/// time only when the samples cover the boundary (`seen`).
fn ended(
    shot: &StepShot,
    index: u8,
    (start_s, end_s): (f64, f64),
    last: bool,
    seen: bool,
) -> StepEnded {
    let steps = &shot.profile.steps;
    let step = &steps[usize::from(index)];
    if last {
        if shot.stop != ShotStop::Unknown {
            return StepEnded::Stop(shot.stop);
        }
        // The DE1 ends a shot by itself only after its last step.
        if usize::from(index) + 1 < steps.len() {
            return StepEnded::Unknown;
        }
    }
    if let Some(skip) = shot
        .skips
        .unwrap_or_default()
        .iter()
        .find(|s| s.step == index)
    {
        return skip.grams.map_or(StepEnded::Unknown, StepEnded::Weight);
    }
    if !seen {
        return StepEnded::Unknown;
    }
    // The guard's seconds are shown, and aren't the step's own.
    let guard_s = if shot.first_step_guard && index == 0 {
        f64::from(GUARD_STEP_SECONDS)
    } else {
        0.0
    };
    let ran_s = end_s - start_s - guard_s;
    let max_s = f64::from(step.duration_seconds);
    // A threshold of zero waits for nothing, and so does a step of no length.
    let exit = step
        .exit
        .filter(|exit| exit.threshold > 0.0 && step.duration_seconds > 0.0);
    let limit_at = |exit: ExitCondition, t: f64| StepLimit {
        over: exit.compare == Compare::Over,
        threshold: f64::from(exit.threshold),
        reading: reading_at(
            shot.samples.iter().map(|s| {
                let v = match exit.metric {
                    ExitMetric::Pressure => s.sample.group_pressure,
                    ExitMetric::Flow => s.sample.group_flow,
                };
                (at(s), f64::from(v))
            }),
            t,
        ),
    };
    let limit = exit.map(|exit| {
        let mut limit = limit_at(exit, end_s);
        if last {
            // No next step confirms it was about to cross.
            limit.reading = limit.reading.map(|(now, _)| (now, None));
        }
        limit
    });
    match (step_end(limit, ran_s, max_s), exit) {
        // An older shot can't say it wasn't stopped at that moment.
        (StepEndEvidence::Limit, Some(_)) if last && shot.skips.is_none() => StepEnded::Unknown,
        (StepEndEvidence::Limit, Some(exit)) => StepEnded::Exit(exit),
        (StepEndEvidence::Time, exit) => StepEnded::Time {
            // Reached as the time ran out: not missed, whichever came first.
            missed: exit.filter(|&exit| {
                !shot
                    .samples
                    .iter()
                    .map(at)
                    .filter(|&t| t >= end_s - TIME_EXIT_TOLERANCE_S && t <= end_s)
                    .any(|t| limit_at(exit, t).reached())
            }),
        },
        _ => StepEnded::Unknown,
    }
}

impl StoredShot {
    /// How this shot was stopped, as [`step_endings`] reads it.
    #[must_use]
    pub fn shot_stop(&self) -> ShotStop {
        match self.stop_reason {
            Some(StopReason::Weight) => ShotStop::Weight {
                grams: self.stop_target_g,
                estimated: self.stop_estimated,
            },
            Some(StopReason::EstimatedWeight | StopReason::FlowEstimate) => ShotStop::Weight {
                grams: self.stop_target_g,
                estimated: true,
            },
            Some(StopReason::Volume) => ShotStop::Volume,
            Some(StopReason::MaxTime) => ShotStop::MaxTime,
            Some(StopReason::ScaleButton) => ShotStop::ScaleButton,
            Some(StopReason::MilkTemperature) => ShotStop::Unknown,
            None if self.stop_by_scale_button => ShotStop::ScaleButton,
            None if self.stop_by_user => ShotStop::User,
            None => ShotStop::Unknown,
        }
    }
}

// ── What the apps show ──────────────────────────────────────────────────

/// The units the words are in, as the settings store them.
#[typeshare]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StepUnits {
    /// `"oz"`, else grams.
    pub weight: String,
    /// `"psi"`, else bar.
    pub pressure: String,
}

/// The colour of what ended a step: its line's on the graph.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StepTint {
    Pressure,
    Flow,
    Weight,
    /// Time, a stop by hand, or not known.
    Plain,
}

/// One step of a shot as the Steps card, the Phase card and the graph's step
/// lines show it.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShotStep {
    /// The profile step, zero-based.
    pub step: u8,
    pub name: String,
    /// When it began and ended, ms from the shot's start.
    pub start_ms: u32,
    pub end_ms: u32,
    /// The step the shot is in: it hasn't ended.
    pub running: bool,
    pub tint: StepTint,
    /// What ended it in a word or two, "4 bar"; absent when not known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub short: Option<String>,
    /// What ended it, "Reached 4 bar"; absent when not known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub long: Option<String>,
    /// How long it ran, "7 s".
    pub time: String,
    /// The Phase card's line, "4 bar · 7s", or only the seconds.
    pub brief: String,
    /// Its average pressure and flow, "2.4 bar · 5.1 ml/s".
    pub averages: String,
}

/// `v` with one decimal, or none when that is a zero.
fn short_number(v: f32) -> String {
    let s = format!("{v:.1}");
    s.strip_suffix(".0").map_or(s.clone(), str::to_owned)
}

impl StepUnits {
    fn pressure(&self, bar: f32) -> String {
        if self.pressure == "psi" {
            format!("{:.0} psi", bar_to_psi(bar))
        } else {
            format!("{} bar", short_number(bar))
        }
    }

    fn weight(&self, grams: f32) -> String {
        if self.weight == "oz" {
            format!("{:.2} oz", grams_to_oz(grams))
        } else {
            format!("{} g", short_number(grams))
        }
    }

    fn limit(&self, exit: ExitCondition) -> String {
        match exit.metric {
            ExitMetric::Pressure => self.pressure(exit.threshold),
            ExitMetric::Flow => format!("{:.1} ml/s", exit.threshold),
        }
    }
}

/// The short and the long words, and their colour.
fn words(ended: StepEnded, units: &StepUnits) -> Option<(String, String, StepTint)> {
    let fell = |exit: ExitCondition, pressure: &str, flow: &str| {
        let what = match exit.metric {
            ExitMetric::Pressure => pressure,
            ExitMetric::Flow => flow,
        };
        format!("{what} fell to {}", units.limit(exit))
    };
    let plain =
        |short: &str, long: &str| Some((short.to_owned(), long.to_owned(), StepTint::Plain));
    match ended {
        StepEnded::Exit(exit) => {
            let limit = units.limit(exit);
            let long = match exit.compare {
                Compare::Over => format!("Reached {limit}"),
                Compare::Under => fell(exit, "Pressure", "Flow"),
            };
            let tint = match exit.metric {
                ExitMetric::Pressure => StepTint::Pressure,
                ExitMetric::Flow => StepTint::Flow,
            };
            Some((limit, long, tint))
        }
        StepEnded::Weight(grams) => {
            let grams = units.weight(grams);
            Some((grams.clone(), format!("Reached {grams}"), StepTint::Weight))
        }
        StepEnded::Time { missed: None } => plain("time", "Time was up"),
        StepEnded::Time { missed: Some(exit) } => {
            let what = match exit.compare {
                Compare::Over => units.limit(exit),
                Compare::Under => fell(exit, "pressure", "flow"),
            };
            plain("time", &format!("Time was up before {what}"))
        }
        StepEnded::Stop(ShotStop::User) => plain("stopped", "You stopped it"),
        StepEnded::Stop(ShotStop::ScaleButton) => plain("stopped", "Stopped with the scale button"),
        StepEnded::Stop(ShotStop::Weight { grams, estimated }) => Some(match grams {
            Some(grams) => {
                let about = if estimated { "about " } else { "" };
                let grams = units.weight(grams);
                (
                    grams.clone(),
                    format!("Stopped at {about}{grams}"),
                    StepTint::Weight,
                )
            }
            None => {
                let long = if estimated {
                    "Stopped on estimated weight"
                } else {
                    "Stopped at the target weight"
                };
                ("weight".to_owned(), long.to_owned(), StepTint::Weight)
            }
        }),
        StepEnded::Stop(ShotStop::Volume) => plain("volume", "Stopped on volume"),
        StepEnded::Stop(ShotStop::MaxTime) => {
            plain("time limit", "Stopped at the longest shot time")
        }
        StepEnded::Stop(ShotStop::Unknown) | StepEnded::Unknown => None,
    }
}

impl StepEnding {
    /// The step as the apps show it.
    #[must_use]
    pub fn view(&self, units: &StepUnits) -> ShotStep {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let ms = |s: f64| (s * 1000.0).round() as u32;
        let ran_s = (self.end_s - self.start_s).max(0.0);
        let seconds = if ran_s < 0.95 {
            format!("{ran_s:.1}")
        } else {
            format!("{ran_s:.0}")
        };
        let words = words(self.ended, units);
        ShotStep {
            step: self.step,
            name: self.name.clone(),
            start_ms: ms(self.start_s),
            end_ms: ms(self.end_s),
            running: self.running,
            tint: words.as_ref().map_or(StepTint::Plain, |w| w.2),
            brief: words.as_ref().map_or_else(
                || format!("{seconds}s"),
                |(short, ..)| format!("{short} · {seconds}s"),
            ),
            time: format!("{seconds} s"),
            averages: format!(
                "{} · {:.1} ml/s",
                if units.pressure == "psi" {
                    units.pressure(self.avg_pressure_bar)
                } else {
                    format!("{:.1} bar", self.avg_pressure_bar)
                },
                self.avg_flow_ml_s,
            ),
            short: words.as_ref().map(|w| w.0.clone()),
            long: words.map(|w| w.1),
        }
    }
}

/// A saved shot's steps, for its Steps card and the graph's step lines.
/// Empty when they can't be told ([`step_endings`]), without the profile it
/// ran, and for a brew log.
#[must_use]
pub fn stored_shot_steps(shot: &StoredShot, units: &StepUnits) -> Vec<ShotStep> {
    let Some(profile) = shot.profile.as_ref().filter(|_| !shot.is_brew_log()) else {
        return Vec::new();
    };
    step_endings(&StepShot {
        profile,
        samples: &shot.record.samples,
        duration: Some(shot.record.duration),
        stop: shot.shot_stop(),
        skips: shot.step_skips.as_deref(),
        first_step_guard: shot.first_step_guard,
    })
    .iter()
    .map(|step| step.view(units))
    .collect()
}

/// [`stored_shot_steps`] over JSON: a `StoredShot` and `StepUnits` in, the
/// `ShotStep` array out.
///
/// # Errors
///
/// The JSON error string on a malformed shot or units.
pub fn stored_shot_steps_json(shot_json: &str, units_json: &str) -> Result<String, String> {
    let shot: StoredShot = serde_json::from_str(shot_json).map_err(|e| e.to_string())?;
    let units: StepUnits = serde_json::from_str(units_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&stored_shot_steps(&shot, &units)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::{ProfileStep, Pump, TempSensor, Transition};
    use crate::shot::ShotRecord;
    use de1_protocol::ShotSample;

    fn step(name: &str, seconds: f32, exit: Option<(ExitMetric, Compare, f32)>) -> ProfileStep {
        ProfileStep {
            name: name.into(),
            pump: Pump::Pressure,
            target: 6.0,
            temperature_c: 92.0,
            temp_sensor: TempSensor::Coffee,
            transition: Transition::Fast,
            duration_seconds: seconds,
            exit: exit.map(|(metric, compare, threshold)| ExitCondition {
                metric,
                compare,
                threshold,
            }),
            volume_limit_ml: 0,
            limiter: None,
            weight: None,
        }
    }

    const OVER_4_BAR: Option<(ExitMetric, Compare, f32)> =
        Some((ExitMetric::Pressure, Compare::Over, 4.0));

    /// Fill to 4 bar within 10 s, soak for 3 s, then hold for 20 s.
    fn profile() -> Profile {
        let mut profile = crate::builtin::builtin_profiles()[0].clone();
        profile.beverage_type = BeverageType::Espresso;
        profile.steps = vec![
            step("Fill", 10.0, OVER_4_BAR),
            step("Soak", 3.0, None),
            step(" ", 20.0, None),
        ];
        profile
    }

    /// `(ms, step, bar, ml/s)`.
    fn samples(points: &[(u64, u8, f32, f32)]) -> Vec<TimedSample> {
        points
            .iter()
            .map(|&(ms, frame, pressure, flow)| TimedSample {
                elapsed: Duration::from_millis(ms),
                sample: ShotSample {
                    sample_time: 0,
                    group_pressure: pressure,
                    group_flow: flow,
                    mix_temp: 92.0,
                    head_temp: 92.0,
                    set_mix_temp: 92.0,
                    set_head_temp: 92.0,
                    set_group_pressure: 6.0,
                    set_group_flow: 0.0,
                    frame_number: frame,
                    steam_temp: 140.0,
                },
                scale_weight: None,
                scale_flow_weight: None,
                dispensed_volume: None,
                resistance: None,
                resistance_weight: None,
            })
            .collect()
    }

    /// A shot of [`profile`]: 4 bar at 2 s, the soak's 3 s, then to 9 s.
    fn shot() -> StoredShot {
        let record = ShotRecord {
            duration: Duration::from_secs(9),
            samples: samples(&[
                (0, 0, 0.5, 6.0),
                (1_000, 0, 2.0, 5.0),
                (2_000, 1, 4.1, 2.0),
                (3_500, 1, 3.9, 1.0),
                (4_500, 1, 3.9, 1.0),
                (5_000, 2, 5.0, 1.5),
                (9_000, 2, 7.0, 2.5),
            ]),
        };
        let mut shot = StoredShot::new(1, record).with_profile(profile());
        shot.step_skips = Some(Vec::new());
        shot
    }

    fn steps(shot: &StoredShot) -> Vec<ShotStep> {
        stored_shot_steps(shot, &StepUnits::default())
    }

    fn long(shot: &StoredShot, step: usize) -> Option<String> {
        steps(shot)[step].long.clone()
    }

    /// The first step of a two-step shot that ends at `end_ms`, from the
    /// pressures (or flows) before and at its end.
    fn first(exit: Option<(ExitMetric, Compare, f32)>, end_ms: u64, was: f32, now: f32) -> String {
        let mut shot = shot();
        let steps = &mut shot.profile.as_mut().unwrap().steps;
        steps[0].exit = step("", 1.0, exit).exit;
        shot.record.samples = samples(&[
            (0, 0, was, was),
            (end_ms - 200, 0, was, was),
            (end_ms, 1, now, now),
            (end_ms + 500, 1, now, now),
        ]);
        shot.record.duration = Duration::from_millis(end_ms + 500);
        long(&shot, 0).unwrap_or_default()
    }

    #[test]
    fn a_shot_reads_step_by_step() {
        let mut shot = shot();
        shot.stop_reason = Some(StopReason::Weight);
        shot.stop_target_g = Some(36.0);
        let steps = steps(&shot);
        let read = |f: fn(&ShotStep) -> &str| steps.iter().map(f).collect::<Vec<_>>();
        assert_eq!(read(|s| &s.name), ["Fill", "Soak", "Step 3"]);
        assert_eq!(read(|s| &s.time), ["2 s", "3 s", "4 s"]);
        assert_eq!(
            read(|s| s.long.as_deref().unwrap()),
            ["Reached 4 bar", "Time was up", "Stopped at 36 g"]
        );
        assert_eq!(read(|s| &s.brief), ["4 bar · 2s", "time · 3s", "36 g · 4s"]);
        assert_eq!(steps[0].averages, "1.2 bar · 5.5 ml/s");
        assert_eq!(
            steps.iter().map(|s| s.tint).collect::<Vec<_>>(),
            [StepTint::Pressure, StepTint::Plain, StepTint::Weight]
        );
        assert_eq!((steps[1].start_ms, steps[1].end_ms), (2_000, 5_000));
        assert!(steps.iter().all(|s| !s.running));
    }

    #[test]
    fn a_limit_says_which_way_it_was_reached() {
        let flow = |compare, t| Some((ExitMetric::Flow, compare, t));
        assert_eq!(
            first(flow(Compare::Under, 1.0), 4_000, 2.0, 0.9),
            "Flow fell to 1.0 ml/s"
        );
        assert_eq!(
            first(flow(Compare::Over, 3.0), 4_000, 2.0, 3.0),
            "Reached 3.0 ml/s"
        );
        let under = Some((ExitMetric::Pressure, Compare::Under, 2.5));
        assert_eq!(first(under, 4_000, 3.0, 2.4), "Pressure fell to 2.5 bar");
        // About to cross as the step ended, by the last change; and not.
        assert_eq!(first(OVER_4_BAR, 4_000, 3.0, 3.6), "Reached 4 bar");
        assert_eq!(first(OVER_4_BAR, 4_000, 3.5, 3.6), "");
    }

    #[test]
    fn a_step_that_ran_its_time_says_what_it_missed() {
        assert_eq!(first(OVER_4_BAR, 9_700, 2.0, 2.0), "", "still too early");
        assert_eq!(
            first(OVER_4_BAR, 9_800, 2.0, 2.0),
            "Time was up before 4 bar"
        );
        let under = Some((ExitMetric::Flow, Compare::Under, 1.0));
        assert_eq!(
            first(under, 10_000, 2.0, 2.0),
            "Time was up before flow fell to 1.0 ml/s"
        );
        // Reached as the time ran out: never "missed".
        assert_eq!(first(OVER_4_BAR, 10_000, 3.9, 4.0), "Reached 4 bar");
        assert_eq!(first(OVER_4_BAR, 10_000, 4.0, 3.9), "Time was up");
    }

    #[test]
    fn the_first_step_guard_is_in_the_time_and_not_the_limit() {
        let mut shot = shot();
        shot.first_step_guard = true;
        let run = |shot: &mut StoredShot, end: u64| {
            shot.record.samples = samples(&[
                (0, 0, 1.0, 1.0),
                (end - 200, 0, 1.0, 1.0),
                (end, 1, 1.0, 1.0),
            ]);
            shot.record.duration = Duration::from_millis(end);
            let step = steps(shot).remove(0);
            (step.time, step.long)
        };
        assert_eq!(run(&mut shot, 10_500), ("10 s".into(), None));
        let full = ("12 s".into(), Some("Time was up before 4 bar".into()));
        assert_eq!(run(&mut shot, 12_000), full);
    }

    #[test]
    fn only_a_recorded_skip_at_a_weight_is_a_weight() {
        let mut shot = shot();
        // Out of the soak after 1 s, with 20 s to go.
        let profile = shot.profile.as_mut().unwrap();
        profile.steps[1].duration_seconds = 20.0;
        profile.steps[1].weight = Some(8.0);
        for (skips, says) in [
            (None, None),
            (Some(vec![]), None),
            (
                Some(vec![StepSkip {
                    step: 1,
                    grams: None,
                }]),
                None,
            ),
            (
                Some(vec![StepSkip {
                    step: 1,
                    grams: Some(8.0),
                }]),
                Some("Reached 8 g"),
            ),
        ] {
            shot.step_skips = skips;
            assert_eq!(long(&shot, 1).as_deref(), says);
        }
        // A skip someone asked for wins over what the readings suggest.
        shot.step_skips = Some(vec![StepSkip {
            step: 0,
            grams: None,
        }]);
        assert_eq!(long(&shot, 0), None);
    }

    #[test]
    fn the_last_step_says_how_the_shot_was_stopped() {
        let mut shot = shot();
        assert_eq!(long(&shot, 2), None, "ended early, and nobody says why");
        shot.stop_by_user = true;
        assert_eq!(long(&shot, 2).as_deref(), Some("You stopped it"));
        shot.stop_by_user = false;
        shot.stop_by_scale_button = true;
        assert_eq!(
            long(&shot, 2).as_deref(),
            Some("Stopped with the scale button")
        );
        shot.stop_by_scale_button = false;
        shot.stop_reason = Some(StopReason::Weight);
        assert_eq!(
            long(&shot, 2).as_deref(),
            Some("Stopped at the target weight")
        );
        shot.stop_estimated = true;
        assert_eq!(
            long(&shot, 2).as_deref(),
            Some("Stopped on estimated weight")
        );
        shot.stop_target_g = Some(36.5);
        assert_eq!(long(&shot, 2).as_deref(), Some("Stopped at about 36.5 g"));
        shot.stop_reason = Some(StopReason::Volume);
        assert_eq!(long(&shot, 2).as_deref(), Some("Stopped on volume"));
        shot.stop_reason = Some(StopReason::MaxTime);
        assert_eq!(
            long(&shot, 2).as_deref(),
            Some("Stopped at the longest shot time")
        );
        // The profile ran out.
        shot.stop_reason = None;
        shot.record.duration = Duration::from_secs(25);
        let silent = long(&shot, 2);
        assert_eq!(silent, None, "16 s without a sample say nothing");
        let mut end = samples(&[(24_800, 2, 7.0, 2.5)]);
        shot.record.samples.append(&mut end);
        assert_eq!(long(&shot, 2).as_deref(), Some("Time was up"));
        // Over in an earlier step, which the DE1 doesn't do by itself.
        shot.record.samples.truncate(5);
        assert_eq!(steps(&shot).len(), 2);
        assert_eq!(long(&shot, 1), None);
    }

    /// An older shot doesn't say whether it was stopped, so a last reading at
    /// the limit proves nothing.
    #[test]
    fn an_older_shots_last_step_isnt_guessed() {
        let mut shot = shot();
        shot.profile.as_mut().unwrap().steps[2] = step("Hold", 20.0, OVER_4_BAR);
        assert_eq!(long(&shot, 2).as_deref(), Some("Reached 4 bar"));
        shot.step_skips = None;
        assert_eq!(long(&shot, 2), None);
        assert_eq!(long(&shot, 0).as_deref(), Some("Reached 4 bar"));
    }

    /// A last step's limit must have been read: nothing after it confirms one
    /// that was only about to be crossed.
    #[test]
    fn a_last_step_isnt_said_to_reach_what_it_neared() {
        let mut shot = shot();
        shot.profile.as_mut().unwrap().steps[2] = step("Hold", 20.0, OVER_4_BAR);
        let mut end = |was: f32, now: f32, at: u64| {
            shot.record.samples = samples(&[
                (0, 0, 0.5, 6.0),
                (2_000, 1, 4.1, 2.0),
                (5_000, 2, 1.0, 1.5),
                (at - 200, 2, was, 1.5),
                (at, 2, now, 1.5),
            ]);
            shot.record.duration = Duration::from_millis(at);
            long(&shot, 2)
        };
        assert_eq!(end(3.4, 3.8, 9_000), None);
        assert_eq!(end(3.4, 4.0, 9_000).as_deref(), Some("Reached 4 bar"));
        // At its time it isn't said to have missed it either.
        assert_eq!(end(3.4, 3.8, 25_000).as_deref(), Some("Time was up"));
    }

    /// Silence at a step's end, or a step in between that no sample shows,
    /// hides what ended it. What Crema recorded still counts.
    #[test]
    fn an_unseen_boundary_isnt_explained() {
        let at = |points: &[(u64, u8, f32, f32)], end: u64| {
            let mut shot = shot();
            shot.record.samples = samples(points);
            shot.record.duration = Duration::from_millis(end);
            shot
        };
        let (fill, soak) = ((0, 0, 1.0, 5.0), (1_200, 1, 4.2, 2.0));
        let silent = at(
            &[fill, soak, (4_200, 1, 4.0, 1.0), (4_300, 2, 4.0, 1.0)],
            4_300,
        );
        assert_eq!(long(&silent, 0), None, "1.2 s without a sample");
        assert_eq!(long(&silent, 1).as_deref(), Some("Time was up"));
        // The link dropped at 12 s, and the end was heard at 35 s.
        let mut dropped = at(
            &[
                fill,
                (900, 0, 3.0, 5.0),
                (1_000, 1, 4.2, 2.0),
                (4_000, 2, 5.0, 2.0),
                (12_000, 2, 8.0, 2.0),
            ],
            35_000,
        );
        assert_eq!(long(&dropped, 2), None);
        dropped.stop_by_user = true;
        assert_eq!(long(&dropped, 2).as_deref(), Some("You stopped it"));

        // From the fill to the hold, and no soak seen.
        let mut jumped = at(&[fill, (1_000, 0, 3.0, 5.0), (1_200, 2, 4.2, 2.0)], 1_200);
        assert_eq!(long(&jumped, 0), None);
        jumped.step_skips = Some(vec![StepSkip {
            step: 0,
            grams: Some(4.0),
        }]);
        assert_eq!(long(&jumped, 0).as_deref(), Some("Reached 4 g"));
        // A step of no length is passed at once, and hides nothing.
        jumped.step_skips = Some(Vec::new());
        jumped.profile.as_mut().unwrap().steps[1].duration_seconds = 0.0;
        assert_eq!(long(&jumped, 0).as_deref(), Some("Reached 4 bar"));
        // The first samples were on the second step: its start wasn't seen.
        let late = at(
            &[(0, 1, 1.0, 1.0), (3_000, 1, 1.0, 1.0), (3_200, 2, 1.0, 1.0)],
            3_200,
        );
        assert_eq!(long(&late, 0), None);
    }

    #[test]
    fn a_limit_of_zero_is_none() {
        for metric in [ExitMetric::Pressure, ExitMetric::Flow] {
            for compare in [Compare::Over, Compare::Under] {
                let exit = Some((metric, compare, 0.0));
                assert_eq!(first(exit, 10_000, 2.0, 2.0), "Time was up");
                assert_eq!(first(exit, 4_000, 2.0, 2.0), "");
            }
        }
    }

    /// Pre-infusion set to zero behind the guard: only the guard ran.
    #[test]
    fn a_step_of_no_length_misses_nothing_behind_the_guard() {
        let mut shot = shot();
        shot.first_step_guard = true;
        shot.profile.as_mut().unwrap().steps[0].duration_seconds = 0.0;
        for bar in [1.0, 5.0] {
            shot.record.samples = samples(&[
                (0, 0, bar, 1.0),
                (1_800, 0, bar, 1.0),
                (2_000, 1, bar, 1.0),
                (2_200, 1, bar, 1.0),
            ]);
            shot.record.duration = Duration::from_millis(2_200);
            assert_eq!(steps(&shot)[0].time, "2 s");
            assert_eq!(long(&shot, 0), None);
        }
    }

    #[test]
    fn no_steps_when_they_cant_be_told() {
        let with = |change: fn(&mut StoredShot)| {
            let mut shot = shot();
            change(&mut shot);
            steps(&shot).len()
        };
        assert_eq!(with(|_| ()), 3);
        assert_eq!(with(|s| s.profile = None), 0);
        assert_eq!(with(|s| s.profile.as_mut().unwrap().steps.clear()), 0);
        assert_eq!(with(|s| s.profile.as_mut().unwrap().steps.truncate(2)), 0);
        assert_eq!(with(|s| s.brew_method = Some("v60".into())), 0);
        assert_eq!(with(|s| s.record.samples.clear()), 0);
        assert_eq!(
            with(|s| s.profile.as_mut().unwrap().beverage_type = BeverageType::Pourover),
            0
        );
        // Every sample on the first step: a record without step numbers, but
        // not for a profile of one step.
        fn unnumbered(shot: &mut StoredShot) {
            for s in &mut shot.record.samples {
                s.sample.frame_number = 0;
            }
        }
        assert_eq!(with(unnumbered), 0);
        assert_eq!(
            with(|s| {
                unnumbered(s);
                s.profile.as_mut().unwrap().steps.truncate(1);
            }),
            1
        );
    }

    #[test]
    fn a_step_no_sample_shows_is_left_out() {
        let mut shot = shot();
        shot.record.samples.retain(|s| s.sample.frame_number != 1);
        let seen: Vec<_> = steps(&shot).iter().map(|s| s.step).collect();
        assert_eq!(seen, [0, 2]);
    }

    #[test]
    fn the_running_shot_reads_as_the_saved_one_will() {
        let shot = shot();
        let profile = shot.profile.as_ref().unwrap();
        let live = step_endings(&StepShot {
            profile,
            samples: &shot.record.samples[..6],
            duration: None,
            stop: ShotStop::Unknown,
            skips: Some(&[]),
            first_step_guard: false,
        });
        let live: Vec<_> = live.iter().map(|s| s.view(&StepUnits::default())).collect();
        assert_eq!(live[..2], steps(&shot)[..2]);
        assert!(live[2].running);
        assert_eq!(live[2].long, None);
    }

    #[test]
    fn the_words_are_in_the_users_units() {
        let units = r#"{"weight":"oz","pressure":"psi"}"#;
        let mut shot = shot();
        shot.stop_reason = Some(StopReason::Weight);
        shot.stop_target_g = Some(36.0);
        let json = stored_shot_steps_json(&serde_json::to_string(&shot).unwrap(), units).unwrap();
        let steps: Vec<ShotStep> = serde_json::from_str(&json).unwrap();
        assert_eq!(steps[0].long.as_deref(), Some("Reached 58 psi"));
        assert_eq!(steps[0].averages, "18 psi · 5.5 ml/s");
        assert_eq!(steps[2].short.as_deref(), Some("1.27 oz"));
    }
}
