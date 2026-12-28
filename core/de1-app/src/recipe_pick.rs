//! [`CremaCore::pick`]: the pick gate (recipes-unified §3.4) over the core's
//! own state. The rule is [`de1_domain::recipe_pick::pick_verdict`]; this
//! reads its facts from the core, never from the caller: the lock from
//! [`CremaCore::pick_lock`], the run from the session's recipe run.
//!
//! [`CremaCore::pick`] decides and writes nothing. [`CremaCore::commit_pick`]
//! also ends the run an allowed pick leaves (X69); the shell then makes the
//! selection.
use de1_domain::recipe_pick::{
    PickFacts, PickRequest, PickRunFacts, PickVerdict, RunEffect, pick_verdict,
};
use de1_domain::{
    BagSelectInput, BagSelection, ProfileChoice, RunAction, RunActionKind, RunNow, RunPhase,
};

use crate::recipe_session::{ActionOrigin, RecipeActionError, RecipeHandChange, mode_lock};
use crate::{CoreOutput, CremaCore, ms_to_duration};

impl CremaCore {
    /// What the gate reads now.
    #[must_use]
    pub fn pick_facts(&self) -> PickFacts {
        let run = self.user_session.recipe_run.as_ref().and_then(|run| {
            let view = run.view(self.recipe_now(self.clock));
            let statuses: Vec<_> = view.steps.iter().map(|s| s.status).collect();
            PickRunFacts::of(run.doc(), view.phase, &statuses)
        });
        PickFacts {
            making: self
                .pick_lock()
                .map(|lock| lock.reason)
                .or_else(|| self.starting_mode().map(mode_lock))
                .map(Into::into),
            run,
        }
    }

    /// Every pick's gate: refused while something is being made, else
    /// allowed with what it does to the run (§3.4).
    #[must_use]
    pub fn pick(&self, request: &PickRequest) -> PickVerdict {
        pick_verdict(request, &self.pick_facts())
    }

    /// Decide a pick as [`Self::pick`] does, and end the run an allowed one
    /// leaves: a run only armed is disarmed, with no History row and no
    /// debit (nothing was made); a started one gets its End, as its own
    /// button does, and its entry is queued. The shell makes the selection
    /// next, in the same turn. It sends nothing to the machine, the scale
    /// or the grinder by itself.
    ///
    /// # Errors
    /// The run couldn't be ended: nothing changed and the pick isn't made.
    /// Ending a started run needs the write-behind route (X66).
    pub fn commit_pick(
        &mut self,
        request: &PickRequest,
        at: RunNow,
    ) -> Result<(PickVerdict, CoreOutput), RecipeActionError> {
        let verdict = self.pick(request);
        let mut out = CoreOutput::default();
        let PickVerdict::Allowed { run_effect, .. } = &verdict else {
            return Ok((verdict, out));
        };
        if matches!(run_effect, RunEffect::Ended { .. }) {
            out = self.leave_run(at)?;
        }
        // Somebody chose: a profile restored at a relaunch may upload now.
        self.profile_sync.attended();
        self.emit_wake(&mut out);
        Ok((verdict, self.gate_read_only(out)))
    }

    /// End the run a pick leaves. A parked one counts for nothing until it is
    /// armed again, so it stays.
    fn leave_run(&mut self, at: RunNow) -> Result<CoreOutput, RecipeActionError> {
        let mut out = CoreOutput::default();
        let Some(run) = self.user_session.recipe_run.as_ref() else {
            return Ok(out);
        };
        if self.read_only || !self.user_session.recipe_attribution {
            return Err("This run isn't the recipe runner's to end".into());
        }
        let step = run
            .active_index()
            .and_then(|i| run.doc().steps.get(i))
            .map(|step| step.id.clone());
        match run.phase() {
            RunPhase::Armed => {
                let now = self.clock.max(ms_to_duration(at.mono_ms));
                self.note_wall_clock(now, at.wall_ms);
                self.clock = now;
                self.recipe_disarm(&mut out);
            }
            RunPhase::Running | RunPhase::Paused => {
                let end = RunAction {
                    run_id: run.run_id().to_owned(),
                    step_id: step,
                    action: RunActionKind::End,
                };
                out = self.recipe_action_queued(end, at)?;
            }
            RunPhase::Parked | RunPhase::Done | RunPhase::Ended | RunPhase::Unknown => {}
        }
        Ok(out)
    }

    /// A tap on the run that the core makes itself (a pick's End, the scale's
    /// Next step), with no history facts: what it changes is queued for the
    /// shell to store. Its close, its row and its debit are in the queued
    /// change, not in the output.
    pub(crate) fn recipe_action_queued(
        &mut self,
        action: RunAction,
        at: RunNow,
    ) -> Result<CoreOutput, RecipeActionError> {
        if !self.recipe_write_behind() {
            return Err("The core's own recipe action needs the write-behind route".into());
        }
        match self.recipe_action(action, &ActionOrigin::LocalTap, at, None, None)? {
            RecipeHandChange::Checkpoint { change, output } => {
                self.queue_session_handoff(*change);
                Ok(output)
            }
            RecipeHandChange::Machine(output) => Ok(output),
            RecipeHandChange::Observed(_) => Ok(CoreOutput::default()),
        }
    }

    /// [`Self::commit_pick`] over JSON: `{ request, at }` in,
    /// `{ verdict, output }` out, or `{ refused }` with the message when the
    /// run's End was refused.
    ///
    /// # Errors
    /// A malformed request, or a run that couldn't be ended. Nothing changed.
    pub fn commit_pick_json(&mut self, request_json: &str) -> Result<String, String> {
        #[derive(serde::Deserialize)]
        #[serde(rename_all = "camelCase", deny_unknown_fields)]
        struct CommitRequest {
            request: PickRequest,
            at: RunNow,
        }
        let r: CommitRequest = serde_json::from_str(request_json).map_err(|e| e.to_string())?;
        let answer = match self.commit_pick(&r.request, r.at) {
            Ok((verdict, output)) => serde_json::json!({ "verdict": verdict, "output": output }),
            Err(RecipeActionError::Refused(message)) => serde_json::json!({ "refused": message }),
            Err(error) => return Err(error.to_string()),
        };
        serde_json::to_string(&answer).map_err(|e| e.to_string())
    }

    /// Whether the recipe keeps its profile, armed or between steps: its next
    /// Shot step names its own (X69 (6), #1307), or its shots are done and it
    /// still holds the last one's. A bag's linked profile isn't loaded then,
    /// and the recipe goes on (§3.4). A "bean's profile" step follows the bag,
    /// and so does a built-in drink's until its run starts.
    pub(crate) fn recipe_keeps_profile(&self) -> bool {
        let run = self.user_session.recipe_run.as_ref();
        match run.and_then(|run| run.pending_shot()) {
            Some(shot) => {
                matches!(shot.step.profile, ProfileChoice::Profile { .. })
                    && !self.recipe_shot_follows(&shot.step)
            }
            None => self.recipe_held_profile().is_some(),
        }
    }

    /// What selecting a bag changes ([`de1_domain::resolve_bag_selection`]),
    /// with what this core's run holds. Asked as the change is applied, so
    /// it is the run of that moment.
    #[must_use]
    pub fn resolve_bag_selection(&self, input: &BagSelectInput) -> BagSelection {
        de1_domain::resolve_bag_selection(&BagSelectInput {
            recipe_keeps_profile: self.recipe_keeps_profile(),
            ..input.clone()
        })
    }

    /// [`Self::resolve_bag_selection`] over JSON.
    ///
    /// # Errors
    /// Malformed input.
    pub fn resolve_bag_selection_json(&self, input_json: &str) -> Result<String, String> {
        let input = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
        serde_json::to_string(&self.resolve_bag_selection(&input)).map_err(|e| e.to_string())
    }

    /// [`Self::pick`] over JSON: a [`PickRequest`] in, a [`PickVerdict`] out.
    ///
    /// # Errors
    /// The JSON parse error string on a malformed request, including one
    /// without `origin`.
    pub fn pick_json(&self, request_json: &str) -> Result<String, String> {
        let request: PickRequest = serde_json::from_str(request_json).map_err(|e| e.to_string())?;
        serde_json::to_string(&self.pick(&request)).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use de1_domain::recipe_pick::{PickOrigin, PickRefusal, PickTarget, RunEffect};

    use super::*;

    const RECIPE: &str = r#"{
        "id": "recipe:test", "name": "Test Pour", "method": "pourover",
        "doseG": 15, "waterG": 250,
        "steps": [{"kind": "pour", "targetWaterG": 250, "advance": "manual"},
                  {"kind": "wait", "durationS": 30}],
        "favourite": false, "createdAt": 0, "updatedAt": 0
    }"#;

    fn pick(core: &CremaCore, target: PickTarget) -> PickVerdict {
        core.pick(&PickRequest {
            target,
            id: "x".into(),
            origin: PickOrigin::Picker,
            bag_changes_profile: None,
        })
    }

    #[test]
    fn the_gate_reads_the_cores_run_and_lock() {
        let mut core = CremaCore::new();
        assert_eq!(
            pick(&core, PickTarget::Recipe),
            PickVerdict::Allowed {
                run_effect: RunEffect::None,
                offer_undo: false
            }
        );
        core.arm_hand_brew(RECIPE);
        // Armed: allowed; a recipe pick ends it, a bag resolves it.
        assert_eq!(
            pick(&core, PickTarget::Recipe),
            PickVerdict::Allowed {
                run_effect: RunEffect::Ended { partial: false },
                offer_undo: true
            }
        );
        assert_eq!(
            pick(&core, PickTarget::Bag),
            PickVerdict::Allowed {
                run_effect: RunEffect::Resolved,
                offer_undo: false
            }
        );
        // The hand clock running: every pick refused.
        core.set_wall_clock(0, 100_000);
        core.tap_hand_brew(RunActionKind::Start, 1_000);
        for target in [
            PickTarget::Recipe,
            PickTarget::LibraryLoad,
            PickTarget::Grinder,
            PickTarget::Bag,
        ] {
            assert_eq!(
                core.pick_json(&format!(
                    r#"{{"target":{},"id":"x","origin":{{"kind":"beansSetActive"}}}}"#,
                    serde_json::to_string(&target).unwrap()
                ))
                .unwrap(),
                r#"{"kind":"refused","content":{"reason":"brew","message":"Finish the current brew first"}}"#
            );
        }
        core.drop_hand_brew();
        assert_eq!(core.pick_facts(), PickFacts::default());
    }

    #[test]
    fn a_running_shot_refuses_a_library_load() {
        let mut core = CremaCore::new();
        core.on_notification(crate::Source::De1State, &[4, 5], 1_000);
        assert_eq!(
            pick(&core, PickTarget::LibraryLoad),
            PickVerdict::Refused {
                reason: PickRefusal::Shot,
                message: "Finish the current shot first".into()
            }
        );
        assert!(
            core.pick_json(r#"{"target":"profile","id":"p"}"#).is_err(),
            "origin is required"
        );
    }
}
