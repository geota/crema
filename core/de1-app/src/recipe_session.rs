//! The old guided-brew shell API is a facade over the unified runner. It
//! emits the same legacy summary for a hand brew, not a second session state
//! machine. The old shell consumes that summary and logs the brew itself.
use std::time::Duration;

use de1_domain::{
    BrewRecipe, BrewSessionSummary, DeviceRole, MigrateCtx, RecipeEntry, RecipeRun, RunAction,
    RunActionKind, RunArm, RunEvent, RunNow, RunPhase, RunReading, migrate_recipe, new_run_id,
};

use crate::{CoreOutput, CremaCore, Event, duration_to_ms, ms_to_duration};

impl CremaCore {
    pub(crate) fn recipe_now(&self, now: Duration) -> RunNow {
        RunNow {
            mono_ms: duration_to_ms(now),
            wall_ms: self.wall_ms_at(now),
        }
    }

    /// Arm a guided brew session for `recipe_json` (a [`BrewRecipe`]).
    /// Replaces a previously armed session; a running or paused one is refused
    /// so a stray double-tap cannot discard its recording. The legacy shell
    /// still receives only its normal guided-brew events.
    pub fn brew_session_arm(&mut self, recipe_json: &str, start_on_pour: bool) -> CoreOutput {
        let mut out = CoreOutput::default();
        if self
            .user_session
            .recipe_run
            .as_ref()
            .is_some_and(|run| matches!(run.phase(), RunPhase::Running | RunPhase::Paused))
        {
            out.events.push(Event::DecodeError {
                message: "brew_session_arm refused: a session is already running".to_owned(),
            });
            return out;
        }
        // Decode the exact legacy shape first, including its defaults, then
        // reuse the shared migration (implicit step, cumulative targets, etc.).
        let doc = serde_json::from_str::<BrewRecipe>(recipe_json)
            .map_err(|e| e.to_string())
            .and_then(|recipe| serde_json::to_value(recipe).map_err(|e| e.to_string()))
            .and_then(|raw| migrate_recipe(&raw, MigrateCtx::default()).map_err(|e| e.to_string()));
        match doc {
            Ok(doc) => {
                let lag = self
                    .scale
                    .codec
                    .as_ref()
                    .map_or(Duration::ZERO, |s| s.sensor_lag());
                let arm = RunArm {
                    start_on_pour,
                    sensor_lag_ms: duration_to_ms(lag),
                    ..RunArm::default()
                };
                self.user_session.recipe_run = Some(RecipeRun::arm(
                    doc,
                    arm,
                    new_run_id(),
                    self.recipe_now(self.clock),
                ));
            }
            Err(e) => out.events.push(Event::DecodeError {
                message: format!("brew_session_arm: bad recipe JSON: {e}"),
            }),
        }
        out
    }

    /// Start an armed session's clock now (the Start tap).
    pub fn brew_session_begin(&mut self, now_ms: u64) -> CoreOutput {
        self.legacy_run_action(RunActionKind::Start, now_ms, |p| p == RunPhase::Armed)
    }

    /// Freeze a running session's clock.
    pub fn brew_session_pause(&mut self, now_ms: u64) -> CoreOutput {
        self.legacy_run_action(RunActionKind::Pause, now_ms, |p| p == RunPhase::Running)
    }

    /// Resume a paused session.
    pub fn brew_session_resume(&mut self, now_ms: u64) -> CoreOutput {
        self.legacy_run_action(RunActionKind::Resume, now_ms, |p| p == RunPhase::Paused)
    }

    /// Advance to the next recipe step (the legacy Skip tap).
    pub fn brew_session_skip(&mut self, now_ms: u64) -> CoreOutput {
        self.legacy_run_action(RunActionKind::Skip, now_ms, |p| p == RunPhase::Running)
    }

    /// End the session now and emit its summary.
    pub fn brew_session_finish(&mut self, now_ms: u64) -> CoreOutput {
        self.legacy_run_action(RunActionKind::End, now_ms, |p| {
            matches!(p, RunPhase::Running | RunPhase::Paused)
        })
    }

    /// Drop the session without a summary (backing out or discarding).
    pub fn brew_session_cancel(&mut self) -> CoreOutput {
        self.user_session.recipe_run = None;
        CoreOutput::default()
    }

    fn legacy_run_action(
        &mut self,
        kind: RunActionKind,
        now_ms: u64,
        allowed: impl FnOnce(RunPhase) -> bool,
    ) -> CoreOutput {
        let now = ms_to_duration(now_ms);
        let at = self.recipe_now(now);
        let mut out = CoreOutput::default();
        let Some(run) = self.user_session.recipe_run.as_mut() else {
            return out;
        };
        if !allowed(run.phase()) {
            return out;
        }
        let step_id = if kind == RunActionKind::Skip {
            run.current_index()
                .and_then(|i| run.doc().steps.get(i))
                .map(|s| s.id.clone())
        } else {
            None
        };
        let action = RunAction {
            run_id: run.run_id().to_owned(),
            step_id,
            action: kind,
        };
        let events = run.action(&action, at);
        self.map_legacy_run_events(events, now, &mut out);
        out
    }

    fn map_legacy_run_events(
        &mut self,
        events: Vec<RunEvent>,
        now: Duration,
        out: &mut CoreOutput,
    ) {
        for event in events {
            match event {
                RunEvent::Started => {
                    if let Some(run) = &self.user_session.recipe_run
                        && let Some(brew) = &run.doc().brew
                    {
                        out.events.push(Event::BrewSessionStarted {
                            method: brew.method.clone(),
                            recipe_name: run.doc().name.clone(),
                        });
                    }
                }
                RunEvent::StepChanged { index, .. } => {
                    let at_ms = self.user_session.recipe_run.as_ref().map_or(0, |run| {
                        u32::try_from(run.elapsed_ms(duration_to_ms(now))).unwrap_or(u32::MAX)
                    });
                    out.events.push(Event::BrewStepChanged {
                        step_index: u32::try_from(index).unwrap_or(u32::MAX),
                        at_ms,
                    });
                }
                RunEvent::Cue { cue, index, .. } => out.events.push(Event::BrewCueDue {
                    cue,
                    step_index: u32::try_from(index).unwrap_or(u32::MAX),
                }),
                RunEvent::Closed(closed) => {
                    self.user_session.recipe_run = None;
                    if let RecipeEntry::Doc(doc) = &closed.record.recipe
                        && let Some(brew) = &doc.brew
                    {
                        out.events.push(Event::BrewSessionCompleted {
                            summary: BrewSessionSummary {
                                method: brew.method.clone(),
                                recipe_id: closed.record.recipe_id,
                                recipe_name: closed.record.recipe_name,
                                duration_ms: closed.duration_ms,
                                final_weight_g: closed.final_weight_g,
                                series: closed.series,
                            },
                        });
                    }
                }
                // The legacy shell logs its summary. New-run ownership/cup
                // events are applied only by the unified integration.
                _ => {}
            }
        }
    }

    /// Feed the same smoothed cup-scale reading the shell sees.
    pub(crate) fn feed_brew_session_weight(
        &mut self,
        weight: f32,
        flow: f32,
        now: Duration,
        out: &mut CoreOutput,
    ) {
        let at = self.recipe_now(now);
        if let Some(run) = self.user_session.recipe_run.as_mut() {
            let events = run.reading(
                &RunReading {
                    role: DeviceRole::CupScale,
                    weight_g: weight,
                    flow_g_s: Some(flow),
                },
                at,
            );
            self.map_legacy_run_events(events, now, out);
        }
    }

    pub(crate) fn tick_recipe_run(&mut self, now: Duration, out: &mut CoreOutput) {
        let at = self.recipe_now(now);
        if let Some(run) = self.user_session.recipe_run.as_mut() {
            let events = run.tick(at);
            self.map_legacy_run_events(events, now, out);
        }
    }
}
