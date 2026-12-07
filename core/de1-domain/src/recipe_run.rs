//! # recipe_run
//!
//! The one runner (recipes-unified §3.1): a recipe's run, sans-IO, with no
//! clock of its own. The caller feeds actions, role-tagged scale readings and
//! ticks, each with the time on both clocks ([`RunNow`]); the run answers
//! with [`RunEvent`]s and a [`RecipeRunView`] the shells draw as it is.
//!
//! **The hand-step engine is `BrewSessionMonitor`'s logic, moved, not
//! rewritten**: the session clock, start on first pour, pause and resume, the
//! approach and boundary cues with the sensor-lag lead, expected durations,
//! the 4 Hz weight recording and the stage marks. A differential test runs
//! both on migrated recipes and asserts the same events, cues, marks and
//! series. What is new for hand steps: this cup's targets ([`resolve_steps`]:
//! ratio scaling, the scale a target is weighed on) and Add targets measured
//! from the weight when the step began.
//!
//! **Machine steps** (Shot, Steam, Water) end with their machine session, so
//! nothing here ends them by itself: until flows are matched to steps they
//! end only by Skip. Nothing here writes to the machine or decides when a
//! flow stops; a weight target on a hand step is a cue to the person.
//!
//! **Actions are compare-and-set** (§3.10): each names its run and, for a step
//! action, the step it means. A stale one (a Next racing an auto-advance) is
//! refused and never applied to the next step.
//!
//! **Done** (§3.12) closes the run ([`RunEvent::Closed`]), ends the cup
//! ([`RunEvent::CupEnded`]) and re-arms the same recipe with a new run id,
//! showing the Done card until it fades. **End** and the 20-minute timeout
//! close the run as Partial and end the cup too; the run then stays ended
//! until it is armed again.

use serde::{Deserialize, Serialize};
use serde_json::Map;
use typeshare::typeshare;

use crate::brew::{BrewSample, BrewSeries, StageMark};
use crate::brew_session::{
    APPROACH_LEAD, BREW_SAMPLE_MIN_INTERVAL, BrewCue, MAX_BREW_SAMPLES, START_ON_POUR_THRESHOLD_G,
};
use crate::container::{DeviceRole, TargetMode};
use crate::cup_lines::weight;
use crate::ids::new_run_id;
use crate::recipe::{RecipeDoc, RecipeEntry, StepGroup, StepKind};
use crate::recipe_rules::{
    EndRule, ResolveCup, ResolvedRecipe, StepEnd, WeightRule, resolve_steps,
};
use crate::recipe_view::{
    ClockCounts, DoneCard, RecipeRunView, RunClock, RunHolds, RunPhase, StepClock, StepStatus,
    ViewUnits, recipe_needs, recipe_page, step_views,
};
use crate::run_record::{PartDetail, PartRecord, PartStatus, RunPart, RunRecord, RunStatus};

/// 20 minutes with no progress ends an in-progress run as Partial (§3.10).
pub const RUN_TIMEOUT_MS: u64 = 20 * 60 * 1000;

/// The Done card fades after a minute (§3.12).
pub const DONE_FADE_MS: u64 = 60 * 1000;

/// A step timed this long or longer lets the screen sleep (§3.13, #636).
pub const SCREEN_LONG_STEP_S: u32 = 15 * 60;

/// An armed hand brew that starts on the first pour holds the screen this
/// long (Q1).
pub const ARMED_SCREEN_HOLD_MS: u64 = 15 * 60 * 1000;

/// A step's reached weight rising by this much is progress (§3.10): more
/// than scale noise on an abandoned cup.
pub const PROGRESS_STEP_G: f32 = 1.0;

/// Timed steps shorter than this skip the approach cue.
const APPROACH_MIN_STEP_MS: u64 = 5_000;

/// The human stop-reaction allowance added to the scale's sensor lag when
/// leading a weight target (as `BrewSessionMonitor`).
const REACTION_ALLOWANCE_S: f32 = 0.8;

/// The reason tags a closed run carries ([`RunRecord::end_reason`]).
pub mod end_reason {
    /// Every step done or skipped.
    pub const DONE: &str = "done";
    /// The End action.
    pub const ENDED: &str = "ended";
    /// 20 minutes with no progress.
    pub const TIMED_OUT: &str = "timedOut";
}

/// Now, on both clocks: the core's monotonic ms (deadlines, the session
/// clock) and the wall clock (what the view's anchors and the record carry).
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunNow {
    #[typeshare(serialized_as = "I64")]
    pub mono_ms: u64,
    #[typeshare(serialized_as = "I64")]
    pub wall_ms: u64,
}

/// How a recipe is armed for this cup.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RunArm {
    /// This cup: its dose and the scales connected.
    pub cup: ResolveCup,
    pub units: ViewUnits,
    /// A hand brew starts its clock on the first pour on the cup scale.
    pub start_on_pour: bool,
    /// The cup scale's settle lag, which leads weight-target cues.
    pub sensor_lag_ms: u64,
}

/// What a run action asks.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RunActionKind {
    /// Start the clock (an armed run).
    Start,
    Pause,
    Resume,
    /// End the current hand step.
    Next,
    /// Skip the current step.
    Skip,
    /// Go back to the previous step; its result stays until it is redone.
    Back,
    /// Go back to the previous done step, and replace its result.
    Redo,
    /// End the run as Partial.
    End,
}

/// A run action (§3.10): a compare-and-set on the run and, for a step
/// action, on the step it names.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunAction {
    pub run_id: String,
    /// The step the action means: the current one for Next, Skip and Back,
    /// the done step for Redo. Run actions (Start, Pause, Resume, End) don't
    /// need one.
    pub step_id: Option<String>,
    pub action: RunActionKind,
}

/// One scale reading, tagged with the scale's role (Ext E3).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RunReading {
    pub role: DeviceRole,
    /// Net weight, grams (spike-gated, tared).
    pub weight_g: f32,
    pub flow_g_s: Option<f32>,
}

/// A closed run: what the core records (§4.3, wired with the history writes
/// in the app core).
#[derive(Debug, Clone, PartialEq)]
pub struct RunClosed {
    pub record: RunRecord,
    /// The weight series and stage marks across the hand steps.
    pub series: BrewSeries,
    /// Session time, pauses excluded.
    pub duration_ms: u64,
    /// The last net weight on the cup scale.
    pub final_weight_g: Option<f32>,
}

/// Something the run did.
#[derive(Debug, Clone, PartialEq)]
pub enum RunEvent {
    /// The clock started (a Start tap, or the first pour).
    Started,
    /// A step became current.
    StepChanged { index: usize, step_id: String },
    /// A cue is due for the current step.
    Cue {
        cue: BrewCue,
        index: usize,
        step_id: String,
    },
    /// A recorded sample (4 Hz), for the live chart.
    Sample(BrewSample),
    /// An action was refused; the shell shows the message.
    Refused { message: String },
    /// The run closed: Done, End or the timeout.
    Closed(Box<RunClosed>),
    /// The cup ended (settings-layering §2.4): its one-offs end now. While a
    /// recipe is armed this, not a kept shot, is what ends the cup.
    CupEnded,
}

/// One step's state in the run.
#[derive(Debug, Clone, PartialEq, Default)]
struct StepRun {
    status: StepStatus,
    /// Session ms the step last became current.
    began_ms: Option<u64>,
    /// Session ms it last ended.
    ended_ms: Option<u64>,
    /// The weight on its scale when it became current (Add targets).
    baseline_g: Option<f32>,
    /// What it reached, grams (Add: from its baseline).
    reached_g: Option<f32>,
}

/// A recipe's run: armed, in progress, done (and re-armed) or ended.
#[derive(Debug, Clone)]
pub struct RecipeRun {
    doc: RecipeDoc,
    arm: RunArm,
    run_id: String,
    resolved: ResolvedRecipe,
    /// Each step's label as the view shows it.
    labels: Vec<String>,
    needs_de1: bool,
    phase: RunPhase,
    end_reason: Option<String>,
    armed_at: RunNow,
    started: Option<RunNow>,
    paused_since: Option<u64>,
    paused_accum: u64,
    current: usize,
    approach_cued: bool,
    boundary_cued: bool,
    target_met: bool,
    steps: Vec<StepRun>,
    samples: Vec<BrewSample>,
    stage_marks: Vec<StageMark>,
    last_sample_at: Option<u64>,
    weights: Vec<(DeviceRole, f32)>,
    /// The cup scale's last weight for the record: as `BrewSessionMonitor`
    /// keeps it, every reading but those waiting for the first pour.
    final_weight: Option<f32>,
    pour_hits: u8,
    /// After a re-arm with the last cup still on the scale: first-pour
    /// readings count only once the cup scale has read under the threshold
    /// (the cup lifted, or a tare). Otherwise the finished brew would start
    /// the next cup's run.
    await_low: bool,
    /// The current step's highest reached weight: a new high (by
    /// [`PROGRESS_STEP_G`] or more) is progress, so a slow pour to weight
    /// never times out while it rises.
    reached_high: Option<f32>,
    last_progress_mono: u64,
    done: Option<DoneCard>,
    done_fades_mono: Option<u64>,
}

fn ms_u64(d: std::time::Duration) -> u64 {
    u64::try_from(d.as_millis()).unwrap_or(u64::MAX)
}

impl RecipeRun {
    /// Arm `doc` for this cup with `run_id` (`run:<uuid-v7>`). Its targets
    /// are resolved now and frozen for the run (§3.5).
    #[must_use]
    pub fn arm(doc: RecipeDoc, arm: RunArm, run_id: String, now: RunNow) -> Self {
        let resolved = resolve_steps(&doc, &arm.cup);
        let labels = step_views(&doc, &resolved, &[], &arm.units)
            .into_iter()
            .map(|v| v.label)
            .collect();
        let needs_de1 = recipe_needs(&doc).contains(&DeviceRole::De1);
        let steps = vec![StepRun::default(); doc.steps.len()];
        Self {
            doc,
            arm,
            run_id,
            resolved,
            labels,
            needs_de1,
            phase: RunPhase::Armed,
            end_reason: None,
            armed_at: now,
            started: None,
            paused_since: None,
            paused_accum: 0,
            current: 0,
            approach_cued: false,
            boundary_cued: false,
            target_met: false,
            steps,
            samples: Vec::new(),
            stage_marks: Vec::new(),
            last_sample_at: None,
            weights: Vec::new(),
            final_weight: None,
            pour_hits: 0,
            await_low: false,
            reached_high: None,
            last_progress_mono: now.mono_ms,
            done: None,
            done_fades_mono: None,
        }
    }

    // ── State ──

    #[must_use]
    pub fn run_id(&self) -> &str {
        &self.run_id
    }

    #[must_use]
    pub fn phase(&self) -> RunPhase {
        self.phase
    }

    #[must_use]
    pub fn doc(&self) -> &RecipeDoc {
        &self.doc
    }

    /// The current step's index, once the run has started.
    #[must_use]
    pub fn current_index(&self) -> Option<usize> {
        matches!(self.phase, RunPhase::Running | RunPhase::Paused).then_some(self.current)
    }

    /// Session time, pauses excluded; 0 before the clock starts.
    #[must_use]
    pub fn elapsed_ms(&self, mono_ms: u64) -> u64 {
        let Some(started) = self.started else {
            return 0;
        };
        let effective = self.paused_since.unwrap_or(mono_ms);
        effective
            .saturating_sub(started.mono_ms)
            .saturating_sub(self.paused_accum)
    }

    fn in_progress(&self) -> bool {
        matches!(self.phase, RunPhase::Running | RunPhase::Paused)
    }

    fn step_began(&self) -> u64 {
        self.steps[self.current].began_ms.unwrap_or(0)
    }

    fn step_elapsed_ms(&self, mono_ms: u64) -> u64 {
        self.elapsed_ms(mono_ms).saturating_sub(self.step_began())
    }

    fn end_of(&self, i: usize) -> &StepEnd {
        &self.resolved.steps[i].end
    }

    fn step_id(&self, i: usize) -> String {
        self.doc.steps[i].id.clone()
    }

    fn is_hand(&self, i: usize) -> bool {
        self.doc.steps[i].group() == StepGroup::Hand
    }

    fn weight_on(&self, role: DeviceRole) -> Option<f32> {
        self.weights
            .iter()
            .find(|(r, _)| *r == role)
            .map(|(_, w)| *w)
    }

    /// The weight rule the current step watches (its end, or its "stop
    /// pouring"), with the scale it is weighed on now.
    fn watched(&self, i: usize) -> Option<(WeightRule, DeviceRole)> {
        let end = self.end_of(i);
        let rule = match &end.rule {
            EndRule::Weight { weight } => Some(*weight),
            _ => end.stop_pouring,
        }?;
        let on = self.resolved.steps[i].target.and_then(|t| t.weighed_on)?;
        Some((rule, on))
    }

    /// The current step's countdown, ms, when it has one.
    fn countdown_ms(&self, i: usize) -> Option<u64> {
        match self.end_of(i).rule {
            EndRule::Timer { s } => Some(u64::from(s) * 1000),
            _ => None,
        }
    }

    /// Session ms → monotonic ms, while the clock runs.
    fn mono_at(&self, session_ms: u64) -> Option<u64> {
        let started = self.started?;
        (self.phase == RunPhase::Running).then(|| started.mono_ms + self.paused_accum + session_ms)
    }

    /// The monotonic ms of the last progress. A running step timer is
    /// progress until it ends (§3.10): a cold brew's steep never times out,
    /// and the 20 minutes count from its end. A paused timer isn't running.
    fn progress_mono(&self) -> u64 {
        let timer_end = self
            .countdown_ms(self.current)
            .and_then(|len| self.mono_at(self.step_began() + len));
        timer_end.map_or(self.last_progress_mono, |end| {
            end.max(self.last_progress_mono)
        })
    }

    // ── Actions ──

    /// Apply `action` (§3.10). A stale or misdirected one is refused with a
    /// message and changes nothing.
    pub fn action(&mut self, action: &RunAction, now: RunNow) -> Vec<RunEvent> {
        match self.check(action) {
            Ok(()) => {}
            Err(message) => return vec![RunEvent::Refused { message }],
        }
        self.last_progress_mono = now.mono_ms;
        match action.action {
            RunActionKind::Start => self.start(now),
            RunActionKind::Pause => {
                self.pause(now.mono_ms);
                Vec::new()
            }
            RunActionKind::Resume => {
                self.resume(now.mono_ms);
                Vec::new()
            }
            RunActionKind::Next => self.advance(now, StepStatus::Done),
            RunActionKind::Skip => self.advance(now, StepStatus::Skipped),
            RunActionKind::Back => self.back(now, false),
            RunActionKind::Redo => self.back(now, true),
            RunActionKind::End => self.close(now, RunStatus::Partial, end_reason::ENDED),
        }
    }

    fn check(&self, a: &RunAction) -> Result<(), String> {
        if a.run_id != self.run_id {
            return Err("That run has ended".to_owned());
        }
        let refuse = |m: &str| Err(m.to_owned());
        match a.action {
            RunActionKind::Start => match self.phase {
                RunPhase::Armed => Ok(()),
                _ => refuse("It has already started"),
            },
            RunActionKind::Pause => match self.phase {
                RunPhase::Running => Ok(()),
                _ => refuse("Nothing is running"),
            },
            RunActionKind::Resume => match self.phase {
                RunPhase::Paused => Ok(()),
                _ => refuse("It isn't paused"),
            },
            RunActionKind::End => match self.phase {
                RunPhase::Running | RunPhase::Paused => Ok(()),
                _ => refuse("Nothing has started"),
            },
            RunActionKind::Next | RunActionKind::Skip | RunActionKind::Back => {
                self.check_step(a, self.current)?;
                match a.action {
                    RunActionKind::Next if !self.is_hand(self.current) => {
                        refuse("This step ends with the machine \u{b7} Skip it on screen")
                    }
                    RunActionKind::Back if self.prev_runnable(self.current).is_none() => {
                        refuse("This is the first step")
                    }
                    _ => Ok(()),
                }
            }
            RunActionKind::Redo => {
                let Some(prev) = self.prev_runnable(self.current) else {
                    return refuse("Nothing to redo");
                };
                self.check_step(a, prev)?;
                match self.steps[prev].status {
                    StepStatus::Done => Ok(()),
                    _ => refuse("Only a done step can be redone"),
                }
            }
        }
    }

    fn check_step(&self, a: &RunAction, i: usize) -> Result<(), String> {
        if self.phase == RunPhase::Paused {
            return Err("It's paused \u{b7} Resume first".to_owned());
        }
        if self.phase != RunPhase::Running {
            return Err("Nothing has started".to_owned());
        }
        if a.step_id.as_deref() != Some(self.doc.steps[i].id.as_str()) {
            return Err("That step has already moved on".to_owned());
        }
        Ok(())
    }

    fn start(&mut self, now: RunNow) -> Vec<RunEvent> {
        self.started = Some(now);
        self.phase = RunPhase::Running;
        self.done = None;
        self.done_fades_mono = None;
        let mut events = vec![RunEvent::Started];
        events.extend(self.enter(0, now));
        events
    }

    fn pause(&mut self, mono_ms: u64) {
        self.phase = RunPhase::Paused;
        self.paused_since = Some(mono_ms);
    }

    fn resume(&mut self, mono_ms: u64) {
        if let Some(since) = self.paused_since.take() {
            self.paused_accum += mono_ms.saturating_sub(since);
        }
        self.phase = RunPhase::Running;
    }

    /// Make step `i` current, skipping any step that never runs here (an
    /// Unknown machine or device step). Past the last step, the run is done.
    fn enter(&mut self, mut i: usize, now: RunNow) -> Vec<RunEvent> {
        let at = self.elapsed_ms(now.mono_ms);
        while i < self.steps.len() && self.end_of(i).rule == EndRule::Skipped {
            self.steps[i].status = StepStatus::Skipped;
            i += 1;
        }
        if i >= self.steps.len() {
            return self.close(now, RunStatus::Complete, end_reason::DONE);
        }
        self.current = i;
        self.approach_cued = false;
        self.boundary_cued = false;
        self.target_met = false;
        self.reached_high = None;
        let baseline = self.watched(i).and_then(|(_, on)| self.weight_on(on));
        let s = &mut self.steps[i];
        s.status = StepStatus::Current;
        s.began_ms = Some(at);
        s.ended_ms = None;
        s.baseline_g = baseline;
        let mark_target = self.resolved.steps[i]
            .target
            .filter(|t| t.mode == TargetMode::Total)
            .map(|t| t.g);
        self.stage_marks.push(StageMark {
            elapsed_ms: at,
            step_index: u64::try_from(i).unwrap_or(u64::MAX),
            target_water_g: mark_target,
        });
        vec![RunEvent::StepChanged {
            index: i,
            step_id: self.step_id(i),
        }]
    }

    /// End the current step with `status` and move on.
    fn advance(&mut self, now: RunNow, status: StepStatus) -> Vec<RunEvent> {
        let at = self.elapsed_ms(now.mono_ms);
        let reached = self.reached(self.current);
        let s = &mut self.steps[self.current];
        s.status = status;
        s.ended_ms = Some(at);
        if status == StepStatus::Done {
            s.reached_g = reached.or(s.reached_g);
        }
        self.enter(self.current + 1, now)
    }

    /// What the current step reached on its scale: the weight, or for an Add
    /// target the weight since the step began.
    fn reached(&self, i: usize) -> Option<f32> {
        let (rule, on) = self.watched(i)?;
        let w = self.weight_on(on)?;
        Some(match rule.mode {
            TargetMode::Total => w,
            TargetMode::Add => w - self.steps[i].baseline_g.unwrap_or(0.0),
        })
    }

    /// Back (§3.10): the previous step becomes current; the current one goes
    /// back to pending. A Back keeps the previous step's result until it is
    /// redone, and doesn't end it again on a weight it already reached; a
    /// Redo clears its result.
    fn back(&mut self, now: RunNow, redo: bool) -> Vec<RunEvent> {
        let Some(prev) = self.prev_runnable(self.current) else {
            return Vec::new();
        };
        let cur = &mut self.steps[self.current];
        cur.status = StepStatus::Pending;
        cur.began_ms = None;
        cur.ended_ms = None;
        let kept = self.steps[prev].reached_g;
        let events = self.enter(prev, now);
        if redo {
            self.steps[prev].reached_g = None;
        } else {
            self.steps[prev].reached_g = kept;
            self.target_met = kept.is_some();
        }
        events
    }

    // ── Inputs ──

    /// Feed one scale reading.
    pub fn reading(&mut self, r: &RunReading, now: RunNow) -> Vec<RunEvent> {
        match self.weights.iter_mut().find(|(role, _)| *role == r.role) {
            Some(slot) => slot.1 = r.weight_g,
            None => self.weights.push((r.role, r.weight_g)),
        }
        let cup = r.role == DeviceRole::CupScale;
        let mut events = Vec::new();
        match self.phase {
            RunPhase::Armed if self.arm.start_on_pour && cup => {
                // Not the record's final weight (as the monitor).
                if self.await_low {
                    if r.weight_g < START_ON_POUR_THRESHOLD_G {
                        self.await_low = false;
                    }
                } else if r.weight_g >= START_ON_POUR_THRESHOLD_G {
                    self.pour_hits = self.pour_hits.saturating_add(1);
                    // Two readings in a row over the threshold: a real pour,
                    // not a bump the spike gate let through.
                    if self.pour_hits >= 2 {
                        self.last_progress_mono = now.mono_ms;
                        events.extend(self.start(now));
                    }
                } else {
                    self.pour_hits = 0;
                }
            }
            RunPhase::Running => {
                if cup {
                    self.final_weight = Some(r.weight_g);
                }
                if cup && let Some(sample) = self.record(now.mono_ms, r.weight_g, r.flow_g_s) {
                    events.push(RunEvent::Sample(sample));
                }
                if self.steps[self.current].baseline_g.is_none()
                    && self
                        .watched(self.current)
                        .is_some_and(|(_, on)| on == r.role)
                {
                    self.steps[self.current].baseline_g = Some(r.weight_g);
                }
                self.note_weight_progress(r.role, now);
                events.extend(self.check_target(r, now));
            }
            _ => {
                if cup {
                    self.final_weight = Some(r.weight_g);
                }
            }
        }
        events
    }

    /// A new high on the current step's reached weight, on the scale it is
    /// weighed on, is progress.
    fn note_weight_progress(&mut self, role: DeviceRole, now: RunNow) {
        let i = self.current;
        if !self.watched(i).is_some_and(|(_, on)| on == role) {
            return;
        }
        let Some(reached) = self.reached(i) else {
            return;
        };
        match self.reached_high {
            Some(high) if reached < high + PROGRESS_STEP_G => {}
            _ => {
                self.reached_high = Some(reached);
                self.last_progress_mono = now.mono_ms;
            }
        }
    }

    /// The tick, when the core asks for one ([`Self::next_wake_ms`]); safe at
    /// any cadence, since every boundary is computed from timestamps.
    pub fn tick(&mut self, now: RunNow) -> Vec<RunEvent> {
        if self.done_fades_mono.is_some_and(|at| now.mono_ms >= at) {
            self.done = None;
            self.done_fades_mono = None;
        }
        // A timer end that is already due comes first, stamped as progress at
        // the time it ended, so a late tick never turns it into a timeout.
        let mut events = self.timer_tick(now);
        if self.in_progress() && now.mono_ms >= self.progress_mono() + RUN_TIMEOUT_MS {
            events.extend(self.close(now, RunStatus::Partial, end_reason::TIMED_OUT));
        }
        events
    }

    /// The current step's timer: its approach cue, and its end (a Boundary
    /// cue when it holds for a tap, else the next step).
    fn timer_tick(&mut self, now: RunNow) -> Vec<RunEvent> {
        let mut events = Vec::new();
        if self.phase != RunPhase::Running {
            return events;
        }
        let i = self.current;
        let Some(len) = self.countdown_ms(i) else {
            return events;
        };
        let in_step = self.step_elapsed_ms(now.mono_ms);
        let lead = ms_u64(APPROACH_LEAD);
        // Approach only inside the lead window: a coarse tick past the end
        // goes straight to the boundary.
        if !self.approach_cued
            && len >= APPROACH_MIN_STEP_MS
            && in_step + lead >= len
            && in_step < len
        {
            self.approach_cued = true;
            events.push(self.cue(BrewCue::Approach));
        }
        if in_step >= len {
            if self.end_of(i).holds_for_tap {
                if !self.boundary_cued {
                    self.boundary_cued = true;
                    events.push(self.cue(BrewCue::Boundary));
                }
            } else {
                let ended = self.mono_at(self.step_began() + len).unwrap_or(now.mono_ms);
                self.last_progress_mono = self.last_progress_mono.max(ended);
                events.extend(self.advance(now, StepStatus::Done));
            }
        }
        events
    }

    fn cue(&self, cue: BrewCue) -> RunEvent {
        RunEvent::Cue {
            cue,
            index: self.current,
            step_id: self.step_id(self.current),
        }
    }

    fn record(&mut self, mono_ms: u64, weight_g: f32, flow_g_s: Option<f32>) -> Option<BrewSample> {
        if self.samples.len() >= MAX_BREW_SAMPLES {
            return None;
        }
        let elapsed = self.elapsed_ms(mono_ms);
        if let Some(last) = self.last_sample_at
            && elapsed.saturating_sub(last) < ms_u64(BREW_SAMPLE_MIN_INTERVAL)
        {
            return None;
        }
        self.last_sample_at = Some(elapsed);
        let sample = BrewSample {
            elapsed_ms: elapsed,
            weight_g,
            flow_g_s,
        };
        self.samples.push(sample);
        Some(sample)
    }

    fn check_target(&mut self, r: &RunReading, now: RunNow) -> Vec<RunEvent> {
        let i = self.current;
        let Some((rule, on)) = self.watched(i) else {
            return Vec::new();
        };
        if on != r.role || self.target_met {
            return Vec::new();
        }
        let weight_g = match rule.mode {
            TargetMode::Total => r.weight_g,
            TargetMode::Add => r.weight_g - self.steps[i].baseline_g.unwrap_or(r.weight_g),
        };
        let target = rule.g;
        let mut events = Vec::new();
        // Lead the target by what the scale hasn't reported yet plus a
        // human stop-reaction, as espresso's stop-at-weight does.
        #[allow(clippy::cast_precision_loss)] // a lag of milliseconds
        let lead_s = self.arm.sensor_lag_ms as f32 / 1000.0 + REACTION_ALLOWANCE_S;
        let margin = match r.flow_g_s {
            Some(f) if f > 0.2 => (f * lead_s).max(2.0),
            _ => 2.0,
        };
        if !self.approach_cued && weight_g >= target - margin && weight_g < target {
            self.approach_cued = true;
            events.push(self.cue(BrewCue::Approach));
        }
        if weight_g >= target {
            self.target_met = true;
            self.steps[i].reached_g = Some(weight_g);
            let end = self.end_of(i);
            let ends_here = matches!(end.rule, EndRule::Weight { .. }) && !end.holds_for_tap;
            if ends_here {
                // A pure pour step: the target is the boundary.
                self.last_progress_mono = now.mono_ms;
                events.extend(self.advance(now, StepStatus::Done));
            } else if !self.boundary_cued {
                // A bloom ("stop pouring", the countdown carries on) or a
                // pour that holds for a tap.
                self.boundary_cued = true;
                events.push(self.cue(BrewCue::Boundary));
            }
        }
        events
    }

    // ── Closing ──

    fn close(&mut self, now: RunNow, status: RunStatus, reason: &str) -> Vec<RunEvent> {
        let at = self.elapsed_ms(now.mono_ms);
        if status == RunStatus::Partial && self.in_progress() {
            let reached = self.reached(self.current);
            let s = &mut self.steps[self.current];
            s.reached_g = reached.or(s.reached_g);
            s.ended_ms = Some(at);
        }
        for s in &mut self.steps {
            if matches!(s.status, StepStatus::Pending | StepStatus::Current) {
                s.status = StepStatus::NotRun;
            }
        }
        // Freeze the clock where it closed.
        if self.paused_since.is_none() {
            self.paused_since = Some(now.mono_ms);
        }
        let closed = RunClosed {
            record: self.record_of(now, status.clone(), reason),
            series: BrewSeries {
                samples: std::mem::take(&mut self.samples),
                stage_marks: std::mem::take(&mut self.stage_marks),
            },
            duration_ms: at,
            final_weight_g: self.final_weight,
        };
        let events = vec![RunEvent::Closed(Box::new(closed)), RunEvent::CupEnded];
        if status == RunStatus::Complete {
            self.rearm(now);
        } else {
            self.phase = RunPhase::Ended;
            self.end_reason = Some(reason.to_owned());
        }
        events
    }

    /// Done (§3.12): the same recipe armed again for the next cup, with a new
    /// run id, the cup's one-offs ended (its dose and poured shots spent),
    /// and the Done card until it fades.
    fn rearm(&mut self, now: RunNow) {
        let card = DoneCard {
            run_id: self.run_id.clone(),
            lines: self.done_lines(),
            reset_line: None,
            grind_line: None,
            fades_at_ms: now.wall_ms + DONE_FADE_MS,
        };
        let cup = ResolveCup {
            scales: self.arm.cup.scales.clone(),
            ..ResolveCup::default()
        };
        let arm = RunArm {
            cup,
            ..self.arm.clone()
        };
        let weights = std::mem::take(&mut self.weights);
        *self = Self::arm(self.doc.clone(), arm, new_run_id(), now);
        self.carry_weights(weights);
        self.done = Some(card);
        self.done_fades_mono = Some(now.mono_ms + DONE_FADE_MS);
    }

    /// The step before `i` that runs here, past any the run skipped by itself
    /// (an Unknown machine or device step).
    fn prev_runnable(&self, i: usize) -> Option<usize> {
        (0..i)
            .rev()
            .find(|j| self.end_of(*j).rule != EndRule::Skipped)
    }

    /// Carries the last readings into a new arm. With the last cup still on
    /// the cup scale, a start-on-pour run waits for it to read under the
    /// threshold first.
    fn carry_weights(&mut self, weights: Vec<(DeviceRole, f32)>) {
        self.weights = weights;
        self.await_low = self
            .weight_on(DeviceRole::CupScale)
            .is_some_and(|w| w >= START_ON_POUR_THRESHOLD_G);
    }

    /// Arm the same recipe again with a new run id (a tap on an ended run).
    pub fn rearm_after_end(&mut self, now: RunNow) {
        if self.phase == RunPhase::Ended {
            let weights = std::mem::take(&mut self.weights);
            *self = Self::arm(self.doc.clone(), self.arm.clone(), new_run_id(), now);
            self.carry_weights(weights);
        }
    }

    fn label(&self, i: usize) -> String {
        self.labels[i].clone()
    }

    fn done_lines(&self) -> Vec<String> {
        let unit = self.arm.units.weight.as_str();
        (0..self.steps.len())
            .filter_map(|i| {
                let s = &self.steps[i];
                let label = self.label(i);
                match s.status {
                    StepStatus::Skipped => Some(format!("{label} skipped")),
                    StepStatus::Done => {
                        let mut parts = vec![label];
                        if let Some(g) = s.reached_g {
                            parts.push(weight(g, unit));
                        }
                        if let (Some(a), Some(b)) = (s.began_ms, s.ended_ms) {
                            parts.push(clock_text(b.saturating_sub(a)));
                        }
                        Some(parts.join(" \u{b7} "))
                    }
                    _ => None,
                }
            })
            .collect()
    }

    fn record_of(&self, now: RunNow, status: RunStatus, reason: &str) -> RunRecord {
        let parts = self
            .doc
            .steps
            .iter()
            .zip(&self.steps)
            .zip(&self.resolved.steps)
            .enumerate()
            .map(|(i, ((step, run), resolved))| {
                let status = match run.status {
                    StepStatus::Done => PartStatus::Done,
                    StepStatus::Skipped => PartStatus::Skipped,
                    _ => PartStatus::NotRun,
                };
                let detail = match &step.kind {
                    StepKind::Shot(_) => PartDetail::Shot { shot_id: None },
                    StepKind::Steam(_) => PartDetail::Steam {
                        target_g: None,
                        weighed_g: None,
                        set_s: None,
                        ran_s: None,
                        time_source: None,
                        milk: None,
                        finish_c: None,
                        finish_measured_c: None,
                        vessel_id: None,
                    },
                    StepKind::Water(_) => PartDetail::Water {
                        asked_g: resolved.water_g,
                        basis: None,
                        measured_g: None,
                        source: None,
                        temp_c: None,
                    },
                    StepKind::Manual(m) => PartDetail::Manual {
                        title: Some(self.label(i)),
                        target: m.target.clone(),
                        reached_g: run.reached_g,
                        took_s: took_s(run),
                    },
                    StepKind::Unknown(_) => PartDetail::Manual {
                        title: Some(self.label(i)),
                        target: None,
                        reached_g: None,
                        took_s: took_s(run),
                    },
                };
                RunPart::Known(PartRecord {
                    step_id: step.id.clone(),
                    status,
                    measured: Vec::new(),
                    detail,
                    extra: Map::new(),
                })
            })
            .collect();
        let wall = |n: RunNow| i64::try_from(n.wall_ms).unwrap_or(i64::MAX);
        RunRecord {
            id: self.run_id.clone(),
            recipe_id: self.doc.id.clone(),
            recipe_name: self.doc.name.trim().to_owned(),
            recipe: RecipeEntry::Doc(Box::new(self.doc.clone())),
            drinker: self.doc.drinker.clone(),
            started_at: wall(self.started.unwrap_or(self.armed_at)),
            ended_at: Some(wall(now)),
            status,
            end_reason: Some(reason.to_owned()),
            parts,
            measured: Vec::new(),
            mirror: false,
            updated_at: wall(now),
            extra: Map::new(),
        }
    }

    // ── The view ──

    /// When the run wants its next tick, on the monotonic clock: a step
    /// timer's approach or end, the timeout, or the Done card's fade.
    #[must_use]
    pub fn next_wake_ms(&self) -> Option<u64> {
        let mut wake: Vec<u64> = Vec::new();
        if let Some(at) = self.done_fades_mono {
            wake.push(at);
        }
        if self.in_progress()
            && let Some(len) = self.countdown_ms(self.current)
        {
            let end = self.step_began() + len;
            if !self.approach_cued && len >= APPROACH_MIN_STEP_MS {
                wake.extend(self.mono_at(end.saturating_sub(ms_u64(APPROACH_LEAD))));
            }
            if !self.boundary_cued {
                wake.extend(self.mono_at(end));
            }
        }
        if self.in_progress() {
            wake.push(self.progress_mono() + RUN_TIMEOUT_MS);
        }
        wake.into_iter().min()
    }

    /// What the run holds, one field per surface (§3.13).
    #[must_use]
    pub fn holds(&self) -> RunHolds {
        let live = self.in_progress();
        let long_step = live
            && match &self.doc.steps[self.current].kind {
                StepKind::Manual(m) => m.duration_s.is_some_and(|s| s >= SCREEN_LONG_STEP_S),
                _ => false,
            };
        let screen_until_ms =
            (self.phase == RunPhase::Armed && self.arm.start_on_pour && self.doc.brew.is_some())
                .then(|| self.armed_at.wall_ms + ARMED_SCREEN_HOLD_MS);
        RunHolds {
            de1_awake: live && self.needs_de1,
            saver: live,
            screen: live && !long_step,
            screen_until_ms,
            keep_alive: live,
            flash_blocked: live,
            reload_waits: live,
        }
    }

    /// The whole view (§3.2), anchored at `now`.
    #[must_use]
    pub fn view(&self, now: RunNow) -> RecipeRunView {
        let live = self.in_progress();
        let mut steps = step_views(&self.doc, &self.resolved, &[], &self.arm.units);
        for (i, v) in steps.iter_mut().enumerate() {
            let run = &self.steps[i];
            v.status = if self.phase == RunPhase::Armed {
                if i == self.first_runnable() {
                    StepStatus::Current
                } else {
                    StepStatus::Pending
                }
            } else {
                run.status
            };
            let current = live && i == self.current;
            v.actions.next = current && self.phase == RunPhase::Running && self.is_hand(i);
            v.actions.skip = current && self.phase == RunPhase::Running;
            v.actions.back =
                current && self.phase == RunPhase::Running && self.prev_runnable(i).is_some();
            v.actions.redo = live
                && self.phase == RunPhase::Running
                && self.prev_runnable(self.current) == Some(i)
                && run.status == StepStatus::Done;
            v.progress = current.then(|| self.progress(now.mono_ms)).flatten();
        }
        let elapsed = self.elapsed_ms(now.mono_ms);
        let running = self.phase == RunPhase::Running;
        RecipeRunView {
            run_id: Some(self.run_id.clone()),
            recipe_id: self.doc.id.clone(),
            recipe_name: self.doc.name.trim().to_owned(),
            phase: self.phase,
            page: recipe_page(&self.doc),
            current: match self.phase {
                RunPhase::Armed => steps.get(self.first_runnable()).map(|s| s.id.clone()),
                RunPhase::Running | RunPhase::Paused => Some(self.step_id(self.current)),
                RunPhase::Done | RunPhase::Ended => None,
            },
            steps,
            clock: RunClock {
                elapsed_ms: elapsed,
                at_ms: now.wall_ms,
                running,
            },
            step_clock: live.then(|| self.step_clock(now)),
            holds: self.holds(),
            next_wake_ms: self.next_wake_ms(),
            done: self.done.clone(),
        }
    }

    fn first_runnable(&self) -> usize {
        (0..self.steps.len())
            .find(|i| self.end_of(*i).rule != EndRule::Skipped)
            .unwrap_or(0)
    }

    fn step_clock(&self, now: RunNow) -> StepClock {
        let in_step = self.step_elapsed_ms(now.mono_ms);
        let running = self.phase == RunPhase::Running;
        match self.countdown_ms(self.current) {
            Some(len) => StepClock {
                remaining_ms: len.saturating_sub(in_step),
                at_ms: now.wall_ms,
                running: running && in_step < len,
                counts: ClockCounts::Down,
            },
            None => StepClock {
                remaining_ms: in_step,
                at_ms: now.wall_ms,
                running,
                counts: ClockCounts::Up,
            },
        }
    }

    /// The current step's progress, 0–1: its weight against the target, else
    /// its countdown.
    fn progress(&self, mono_ms: u64) -> Option<f32> {
        let i = self.current;
        if let Some((rule, _)) = self.watched(i)
            && let Some(reached) = self.reached(i)
        {
            return Some((reached / rule.g).clamp(0.0, 1.0));
        }
        let len = self.countdown_ms(i)?;
        #[allow(clippy::cast_precision_loss)] // ms within a step
        Some((self.step_elapsed_ms(mono_ms) as f32 / len as f32).clamp(0.0, 1.0))
    }
}

fn took_s(run: &StepRun) -> Option<f32> {
    let (a, b) = (run.began_ms?, run.ended_ms?);
    #[allow(clippy::cast_precision_loss)] // ms within a run
    Some(b.saturating_sub(a) as f32 / 1000.0)
}

/// `m:ss`, or `h:mm:ss` past an hour.
fn clock_text(ms: u64) -> String {
    let s = ms / 1000;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}
