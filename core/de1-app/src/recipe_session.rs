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
        self.legacy_run_action(RunActionKind::Next, now_ms, |p| p == RunPhase::Running)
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
        let step_id = if kind == RunActionKind::Next {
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
                                recipe_name: doc.name.clone(),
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
            let events = run.tick_legacy_brew(at);
            self.map_legacy_run_events(events, now, out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use de1_domain::{BrewSessionEvent, BrewSessionMonitor};

    // An old shell's stored recipe. It exercises target and timer progress,
    // pauses, the legacy Skip (Next), and an exact summary including the
    // original display name and all stage marks and samples.
    const RECIPE: &str = r#"{
        "id": "recipe:test", "name": " Test Pour ", "method": "pourover",
        "doseG": 15, "waterG": 250,
        "steps": [
            {"kind": "pour", "targetWaterG": 50, "advance": "auto"},
            {"kind": "wait", "durationS": 30, "advance": "manual"},
            {"kind": "pour", "targetWaterG": 250, "advance": "auto"}
        ], "createdAt": 0, "updatedAt": 0
    }"#;

    #[test]
    fn legacy_facade_does_not_add_an_inactivity_deadline() {
        let mut core = CremaCore::new();
        core.brew_session_arm(RECIPE, false);
        core.brew_session_begin(1_000);
        let mut out = CoreOutput::default();
        core.tick_recipe_run(Duration::from_millis(1_300_000), &mut out);
        assert_eq!(out, CoreOutput::default());
        assert!(
            core.user_session
                .recipe_run
                .as_ref()
                .is_some_and(|run| run.phase() == RunPhase::Running)
        );
        assert!(
            core.brew_session_finish(1_301_000)
                .events
                .iter()
                .any(|e| matches!(e, Event::BrewSessionCompleted { .. }))
        );
    }

    #[test]
    fn legacy_facade_emits_the_monitors_exact_wire_events() {
        let recipe: BrewRecipe = serde_json::from_str(RECIPE).unwrap();
        let mut monitor = BrewSessionMonitor::new(recipe.clone(), false, Duration::ZERO);
        let mut core = CremaCore::new();
        assert_eq!(core.brew_session_arm(RECIPE, false), CoreOutput::default());

        let compare = |events: Vec<BrewSessionEvent>, out: CoreOutput, at: Duration| {
            let expected: Vec<_> = events
                .into_iter()
                .map(|event| match event {
                    BrewSessionEvent::Started => Event::BrewSessionStarted {
                        method: recipe.method.clone(),
                        recipe_name: recipe.name.clone(),
                    },
                    BrewSessionEvent::StepChanged { step_index } => Event::BrewStepChanged {
                        step_index: u32::try_from(step_index).unwrap(),
                        at_ms: u32::try_from(at.as_millis()).unwrap(),
                    },
                    BrewSessionEvent::Cue { cue, step_index } => Event::BrewCueDue {
                        cue,
                        step_index: u32::try_from(step_index).unwrap(),
                    },
                    BrewSessionEvent::Completed(summary) => Event::BrewSessionCompleted { summary },
                })
                .collect();
            assert_eq!(out.events, expected);
            assert!(out.commands.is_empty());
        };
        let now = Duration::from_millis(1_000);
        compare(
            monitor.start(now),
            core.brew_session_begin(1_000),
            monitor.elapsed(now),
        );
        for (ms, weight) in [(2_000, 30.0), (3_000, 49.0), (4_000, 50.0)] {
            let now = Duration::from_millis(ms);
            let mut out = CoreOutput::default();
            core.feed_brew_session_weight(weight, 1.0, now, &mut out);
            compare(
                monitor.on_weight(now, weight, Some(1.0)),
                out,
                monitor.elapsed(now),
            );
        }
        monitor.pause(Duration::from_millis(5_000));
        compare(Vec::new(), core.brew_session_pause(5_000), Duration::ZERO);
        // Legacy had no inactivity timeout, including long pauses.
        let now = Duration::from_millis(1_300_000);
        let mut out = CoreOutput::default();
        core.tick_recipe_run(now, &mut out);
        compare(monitor.on_tick(now), out, monitor.elapsed(now));
        monitor.resume(now);
        compare(
            Vec::new(),
            core.brew_session_resume(1_300_000),
            Duration::ZERO,
        );
        let now = Duration::from_millis(1_301_000);
        compare(
            monitor.skip(now),
            core.brew_session_skip(1_301_000),
            monitor.elapsed(now),
        );
        let now = Duration::from_millis(1_302_000);
        let mut out = CoreOutput::default();
        core.feed_brew_session_weight(250.0, 1.0, now, &mut out);
        compare(
            monitor.on_weight(now, 250.0, Some(1.0)),
            out,
            monitor.elapsed(now),
        );
        assert_eq!(core.brew_session_finish(1_303_000), CoreOutput::default());
    }
}
