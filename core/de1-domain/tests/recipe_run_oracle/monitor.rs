//! The guided-brew session engine — issue #10 Phase 2.
//!
//! [`BrewSessionMonitor`] runs one [`BrewRecipe`] as a live session:
//! a step clock with cues, optional start-on-first-pour, and a
//! weight-only telemetry recording. It is the non-machine sibling of
//! [`ShotMonitor`](crate::ShotMonitor): sans-IO, no clock of its own
//! (the caller supplies a monotonic `now`), and — deliberately — **no
//! DE1 anywhere**. Its cues terminate in shell-side sound/haptics,
//! never a machine write.
//!
//! Inputs are the two streams the app already has: scale weight
//! (`on_weight`, ~10 Hz while a scale is connected) and the shell tick
//! (`on_tick`, ~250 ms, run only while a session is active). Everything
//! a shell needs to render arrives as [`BrewSessionEvent`]s plus the
//! cheap state accessors.
//!
//! ## Step semantics
//!
//! - **Pour target only** — live progress against the cumulative weight
//!   target; auto-advances at target (scale present, `advance: Auto`),
//!   else holds with a [`BrewCue::Boundary`] cue.
//! - **Duration only** — a countdown; auto-advances at zero, or holds
//!   with a cue when `advance: Manual`.
//! - **Both** (bloom) — the pour target governs the *pour* (a Boundary
//!   cue says "stop pouring"), the duration governs the *step end*.
//! - **Neither** — open-ended (drawdown "until you tap"); only `skip`
//!   moves on.
//! - **Expected duration** — a tap-to-finish drawdown with a duration
//!   ([`BrewStep::has_expected_duration`]): the duration is guidance
//!   ("finishes around 3:00"), not a countdown. It never auto-advances
//!   and raises no cue — the drain ends when the coffee says so, and a
//!   "time's up" chime would read as a step change that didn't happen.
//!   Only `skip` moves on.

use std::time::Duration;

use de1_domain::{
    APPROACH_LEAD, BREW_SAMPLE_MIN_INTERVAL, BrewCue, BrewRecipe, BrewSample, BrewSeries, BrewStep,
    BrewStepKind, MAX_BREW_SAMPLES, START_ON_POUR_THRESHOLD_G, StageMark, StepAdvance,
};

/// Timed steps shorter than this skip the approach cue (it would fire
/// nearly at the boundary anyway).
const APPROACH_MIN_STEP: Duration = Duration::from_secs(5);

/// The human stop-reaction allowance added to the scale's sensor lag
/// when leading a weight target.
const REACTION_ALLOWANCE_S: f32 = 0.8;

/// What phase the session is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrewSessionPhase {
    /// Waiting to start — for the tap, or for the first pour.
    Armed,
    Running,
    Paused,
    Done,
}

/// Everything the completed session hands back — the shell pre-fills
/// the log form from this and attaches the series to the stored row.
#[derive(Debug, Clone, PartialEq)]
pub struct BrewSessionSummary {
    pub method: String,
    pub recipe_id: String,
    pub recipe_name: String,
    /// Total session time, milliseconds (pauses excluded).
    pub duration_ms: u64,
    /// Last net scale weight seen, grams — the measured water total.
    pub final_weight_g: Option<f32>,
    pub series: BrewSeries,
}

/// Something the session did that the UI reacts to.
#[derive(Debug, Clone, PartialEq)]
pub enum BrewSessionEvent {
    /// The session clock started (tap, or first pour detected).
    Started,
    /// A new step began. Fires for step 0 at start. Shells chime here
    /// for auto-advanced boundaries.
    StepChanged { step_index: usize },
    /// A cue is due for the *current* step.
    Cue { cue: BrewCue, step_index: usize },
    /// The session ended — last step finished, or an explicit finish.
    Completed(BrewSessionSummary),
}

/// The guided-brew session state machine. One session per monitor;
/// drop it (or [`finish`](Self::finish)) and build a new one for the
/// next brew.
#[derive(Debug)]
pub struct BrewSessionMonitor {
    recipe: BrewRecipe,
    phase: BrewSessionPhase,
    start_on_pour: bool,
    /// The scale's advertised settle lag — leads weight-target cues.
    sensor_lag: Duration,
    /// Monotonic `now` the clock started, if it has.
    started: Option<Duration>,
    paused_since: Option<Duration>,
    paused_accum: Duration,
    step_index: usize,
    /// Session-elapsed timestamp the current step began.
    step_started: Duration,
    approach_cued: bool,
    boundary_cued: bool,
    /// The current step's pour target has been met (bloom bookkeeping).
    target_met: bool,
    samples: Vec<BrewSample>,
    stage_marks: Vec<StageMark>,
    last_sample_at: Option<Duration>,
    last_weight: Option<f32>,
    /// Consecutive over-threshold readings while armed (spike guard).
    pour_hits: u8,
    /// A scale has reported at least once — pour targets are live.
    scale_seen: bool,
}

impl BrewSessionMonitor {
    /// Arm a session for `recipe`. `start_on_pour` starts the clock at
    /// the first sustained weight rise; `sensor_lag` is the connected
    /// scale's settle lag ([`Duration::ZERO`] when no scale).
    ///
    /// A recipe with no steps gets one implicit open pour step to its
    /// water target, so "just time it for me" recipes still run.
    pub fn new(mut recipe: BrewRecipe, start_on_pour: bool, sensor_lag: Duration) -> Self {
        if recipe.steps.is_empty() {
            recipe.steps.push(BrewStep {
                kind: BrewStepKind::Pour,
                target_water_g: (recipe.water_g > 0.0).then_some(recipe.water_g),
                ..BrewStep::default()
            });
        }
        BrewSessionMonitor {
            recipe,
            phase: BrewSessionPhase::Armed,
            start_on_pour,
            sensor_lag,
            started: None,
            paused_since: None,
            paused_accum: Duration::ZERO,
            step_index: 0,
            step_started: Duration::ZERO,
            approach_cued: false,
            boundary_cued: false,
            target_met: false,
            samples: Vec::new(),
            stage_marks: Vec::new(),
            last_sample_at: None,
            last_weight: None,
            pour_hits: 0,
            scale_seen: false,
        }
    }

    // ── State accessors ──────────────────────────────────────────

    /// Session time, pauses excluded. Zero before the clock starts.
    pub fn elapsed(&self, now: Duration) -> Duration {
        let Some(started) = self.started else {
            return Duration::ZERO;
        };
        let effective = self.paused_since.unwrap_or(now);
        effective
            .saturating_sub(started)
            .saturating_sub(self.paused_accum)
    }

    /// Time inside the current step.
    pub fn step_elapsed(&self, now: Duration) -> Duration {
        self.elapsed(now).saturating_sub(self.step_started)
    }

    // ── Commands ─────────────────────────────────────────────────

    /// Start the clock now (the Start tap). No-op unless armed.
    pub fn start(&mut self, now: Duration) -> Vec<BrewSessionEvent> {
        if self.phase != BrewSessionPhase::Armed {
            return Vec::new();
        }
        self.started = Some(now);
        self.phase = BrewSessionPhase::Running;
        self.stage_marks.push(stage_mark_for(&self.recipe, 0, 0));
        vec![
            BrewSessionEvent::Started,
            BrewSessionEvent::StepChanged { step_index: 0 },
        ]
    }

    /// Freeze the session clock. The scale keeps streaming; recording
    /// resumes with the clock.
    pub fn pause(&mut self, now: Duration) {
        if self.phase == BrewSessionPhase::Running {
            self.phase = BrewSessionPhase::Paused;
            self.paused_since = Some(now);
        }
    }

    /// Resume a paused session.
    pub fn resume(&mut self, now: Duration) {
        if self.phase == BrewSessionPhase::Paused
            && let Some(since) = self.paused_since.take()
        {
            self.paused_accum += now.saturating_sub(since);
            self.phase = BrewSessionPhase::Running;
        }
    }

    /// Advance to the next step immediately (the Skip tap / the tap
    /// that ends an open or manual-hold step). Completes the session
    /// when the current step is the last.
    pub fn skip(&mut self, now: Duration) -> Vec<BrewSessionEvent> {
        if self.phase != BrewSessionPhase::Running {
            return Vec::new();
        }
        self.advance(now)
    }

    /// End the session now, from Running or Paused.
    pub fn finish(&mut self, now: Duration) -> Vec<BrewSessionEvent> {
        match self.phase {
            BrewSessionPhase::Running | BrewSessionPhase::Paused => vec![self.complete(now)],
            _ => Vec::new(),
        }
    }

    // ── Inputs ───────────────────────────────────────────────────

    /// Feed one (spike-gated, tared) scale reading.
    pub fn on_weight(
        &mut self,
        now: Duration,
        weight_g: f32,
        flow_g_s: Option<f32>,
    ) -> Vec<BrewSessionEvent> {
        self.scale_seen = true;
        let mut events = Vec::new();
        match self.phase {
            BrewSessionPhase::Armed if self.start_on_pour => {
                if weight_g >= START_ON_POUR_THRESHOLD_G {
                    self.pour_hits = self.pour_hits.saturating_add(1);
                    // Two consecutive readings over threshold: a real
                    // pour, not a bump the spike gate let through.
                    if self.pour_hits >= 2 {
                        events.extend(self.start(now));
                    }
                } else {
                    self.pour_hits = 0;
                }
            }
            BrewSessionPhase::Running => {
                self.record_sample(now, weight_g, flow_g_s);
                self.last_weight = Some(weight_g);
                events.extend(self.check_pour_target(now, weight_g, flow_g_s));
            }
            _ => {
                self.last_weight = Some(weight_g);
            }
        }
        events
    }

    /// The shell's periodic tick (~250 ms while a session is active).
    /// Drives countdowns; safe to call at any cadence — boundaries
    /// compute from timestamps, never tick counts.
    pub fn on_tick(&mut self, now: Duration) -> Vec<BrewSessionEvent> {
        if self.phase != BrewSessionPhase::Running {
            return Vec::new();
        }
        let mut events = Vec::new();
        let step = &self.recipe.steps[self.step_index];
        let Some(duration_s) = step.duration_s else {
            return events;
        };
        if step.has_expected_duration() {
            // Guidance only: no approach, no boundary, no advance.
            return events;
        }
        let step_len = Duration::from_secs(duration_s);
        let in_step = self.step_elapsed(now);
        // Approach only inside the lead window — a coarse tick that
        // lands past the deadline goes straight to the boundary.
        if !self.approach_cued
            && step_len >= APPROACH_MIN_STEP
            && in_step + APPROACH_LEAD >= step_len
            && in_step < step_len
        {
            self.approach_cued = true;
            events.push(BrewSessionEvent::Cue {
                cue: BrewCue::Approach,
                step_index: self.step_index,
            });
        }
        if in_step >= step_len {
            if step.advance == StepAdvance::Auto {
                events.extend(self.advance(now));
            } else if !self.boundary_cued {
                self.boundary_cued = true;
                events.push(BrewSessionEvent::Cue {
                    cue: BrewCue::Boundary,
                    step_index: self.step_index,
                });
            }
        }
        events
    }

    // ── Internals ────────────────────────────────────────────────

    fn record_sample(&mut self, now: Duration, weight_g: f32, flow_g_s: Option<f32>) {
        if self.samples.len() >= MAX_BREW_SAMPLES {
            return;
        }
        let elapsed = self.elapsed(now);
        if let Some(last) = self.last_sample_at
            && elapsed.saturating_sub(last) < BREW_SAMPLE_MIN_INTERVAL
        {
            return;
        }
        self.last_sample_at = Some(elapsed);
        self.samples.push(BrewSample {
            elapsed_ms: u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX),
            weight_g,
            flow_g_s,
        });
    }

    fn check_pour_target(
        &mut self,
        now: Duration,
        weight_g: f32,
        flow_g_s: Option<f32>,
    ) -> Vec<BrewSessionEvent> {
        let step = &self.recipe.steps[self.step_index];
        let Some(target) = step.target_water_g else {
            return Vec::new();
        };
        if self.target_met {
            return Vec::new();
        }
        let mut events = Vec::new();
        // Lead the target by what the scale hasn't reported yet plus a
        // human stop-reaction — same trick as espresso stop-at-weight.
        let lead_s = self.sensor_lag.as_secs_f32() + REACTION_ALLOWANCE_S;
        let margin = match flow_g_s {
            Some(f) if f > 0.2 => (f * lead_s).max(2.0),
            _ => 2.0,
        };
        if !self.approach_cued && weight_g >= target - margin && weight_g < target {
            self.approach_cued = true;
            events.push(BrewSessionEvent::Cue {
                cue: BrewCue::Approach,
                step_index: self.step_index,
            });
        }
        if weight_g >= target {
            self.target_met = true;
            let timed = step.duration_s.is_some();
            let auto = step.advance == StepAdvance::Auto;
            if !timed && auto {
                // Pure pour step: the target IS the boundary.
                events.extend(self.advance(now));
            } else if !self.boundary_cued {
                // Bloom ("stop pouring", the countdown continues) or a
                // manual-hold pour.
                self.boundary_cued = true;
                events.push(BrewSessionEvent::Cue {
                    cue: BrewCue::Boundary,
                    step_index: self.step_index,
                });
            }
        }
        events
    }

    fn advance(&mut self, now: Duration) -> Vec<BrewSessionEvent> {
        if self.step_index + 1 >= self.recipe.steps.len() {
            return vec![self.complete(now)];
        }
        self.step_index += 1;
        self.step_started = self.elapsed(now);
        self.approach_cued = false;
        self.boundary_cued = false;
        self.target_met = false;
        self.stage_marks.push(stage_mark_for(
            &self.recipe,
            u64::try_from(self.step_index).unwrap_or(u64::MAX),
            u64::try_from(self.step_started.as_millis()).unwrap_or(u64::MAX),
        ));
        vec![BrewSessionEvent::StepChanged {
            step_index: self.step_index,
        }]
    }

    fn complete(&mut self, now: Duration) -> BrewSessionEvent {
        let duration = self.elapsed(now);
        self.phase = BrewSessionPhase::Done;
        BrewSessionEvent::Completed(BrewSessionSummary {
            method: self.recipe.method.clone(),
            recipe_id: self.recipe.id.clone(),
            recipe_name: self.recipe.name.clone(),
            duration_ms: u64::try_from(duration.as_millis()).unwrap_or(u64::MAX),
            final_weight_g: self.last_weight,
            series: BrewSeries {
                samples: std::mem::take(&mut self.samples),
                stage_marks: std::mem::take(&mut self.stage_marks),
            },
        })
    }
}

/// The mark of step `step_index`, begun at `at_ms`, with its planned water. A
/// step-less recipe is one implicit pour, so its step 0 carries `water_g`.
fn stage_mark_for(recipe: &BrewRecipe, step_index: u64, at_ms: u64) -> StageMark {
    let target = if recipe.steps.is_empty() {
        (step_index == 0 && recipe.water_g.is_finite() && recipe.water_g > 0.0)
            .then_some(recipe.water_g)
    } else {
        usize::try_from(step_index)
            .ok()
            .and_then(|i| recipe.steps.get(i))
            .and_then(|s| s.target_water_g)
    };
    StageMark {
        elapsed_ms: at_ms,
        step_index,
        target_water_g: target,
    }
}
