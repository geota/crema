//! Origins: the arm-only headless entry and Start from the runner
//! (`recipes-unified.md` §3.7, §3.8; M4, M5).
//!
//! - **A headless source arms, and only arms.** MQTT, Home Assistant and the
//!   widget reach the runner through [`CremaCore::recipe_arm_headless`] and
//!   nothing else. Its [`HeadlessArm`] has no field for a step, an action or
//!   a start, so a headless caller can't express one: arm-only is a type,
//!   not a check (Core A.8). The arm is the local arm's, with its source
//!   recorded for the card ("Armed by Home Assistant · Undo"). From the next
//!   drive the core prepares the first Shot step's profile, uploaded only
//!   while the DE1 is idle (§3.6); nothing else is sent: no machine step, no
//!   eco lift, no grinder write.
//! - **Steps go through [`CremaCore::recipe_action`]** with an
//!   [`ActionOrigin`]: [`ActionOrigin::LocalTap`] from the UI's tap
//!   handlers, or [`ActionOrigin::Relayed`] with a [`RelayToken`] that only
//!   the core mints, in its relay decoder (§7.1, M6). There is no headless
//!   origin.
//! - **Start** ([`RunActionKind::StartMachine`]) on a machine step is the
//!   app's own button for its flow, the same as Coffee (#808): espresso
//!   through today's start sequence (`shot_start.rs`) with the step's
//!   frozen profile and values (its layered body, never another profile),
//!   hot water and steam as the app's own buttons request them, under every start
//!   policy (`GroupHeadOnly` and `Unknown` included, as the Coffee button
//!   and a scale-button start send). This departs from §3.7, which refuses
//!   Start on a group-head machine; the spec follows #808.
//!   - The run checks the step is the one a flow would count for now
//!     ([`RecipeRun::start_flow`]): nothing is sent while a flow runs, the
//!     run is paused, parked or deactivated (its close waiting), the step
//!     is stale, or on a mirror. The flow then counts for it as any press
//!     does.
//!   - **Bound to its run and step.** A Start that doesn't go at once (a
//!     shot waiting on its upload or flush, a pour or steam held behind the guard)
//!     is checked again before it is sent, and dropped if the run or step
//!     was replaced or the run deactivated meanwhile.
//!   - **Steam is never chained.** It takes a tap of its own in a run that
//!     has started, never the one that starts the recipe; the wand must be
//!     in the milk. A shell sends it only from a Steam card (#856).
//! - **Skip, End, Pause and Resume on a machine step** are the runner's,
//!   with its contract (a close needs the group's evidence); on a hand step
//!   they stay the hand input's. A tick reaches the run on any step, so the
//!   20-minute timeout, the Done card's fade and the Detach offer's end
//!   happen on machine steps too.
use super::*;
use crate::MachineState;
use de1_domain::{CremaProfile, HeadlessSource};

/// Who asked for a run action (§3.8). A headless source has no variant: it
/// arms through [`CremaCore::recipe_arm_headless`] and can't act.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActionOrigin {
    /// A tap in this app's UI.
    LocalTap,
    /// A remote's tap, decoded by the hub's core.
    Relayed(RelayToken),
}

/// Proof that an action came through the core's relay decoder. Only the
/// core mints one, so no shell, MQTT or widget path can claim it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelayToken(());

impl RelayToken {
    /// The hub's relay decoder (§7.1) mints one per decoded command.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "the hub's recipe relay decoder (M6) mints it")
    )]
    pub(crate) fn mint() -> Self {
        Self(())
    }
}

/// A headless arm (§3.8): the recipe, its plan and the profile each Shot
/// step runs, resolved by the caller as for a local arm (§3.5), and where it
/// came from. Nothing else: it can't name a step or a start.
#[derive(Debug, Clone)]
pub struct HeadlessArm {
    pub source: HeadlessSource,
    pub recipe: RecipeDoc,
    pub plan: RunArm,
    pub shot_profiles: BTreeMap<String, CremaProfile>,
}

/// The headless source of the run it armed, kept with the session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ArmedBy {
    run_id: String,
    source: HeadlessSource,
}

impl CremaCore {
    /// Arm a recipe from a headless source (§3.8): the local arm, and only
    /// the arm. See the module docs.
    ///
    /// # Errors
    /// As [`recipe_attributed_arm_with_profiles`](Self::recipe_attributed_arm_with_profiles).
    pub fn recipe_arm_headless(
        &mut self,
        arm: HeadlessArm,
        facts: &RecipeFacts,
        authority: &CaptureAuthority,
        at: RunNow,
    ) -> Result<RecipeSessionChange, String> {
        let HeadlessArm {
            source,
            recipe,
            plan,
            shot_profiles,
        } = arm;
        self.recipe_arm_from(
            recipe,
            plan,
            shot_profiles,
            facts,
            authority,
            at,
            Some(source),
        )
    }

    /// The source that armed `run_id`, if a headless one did.
    pub(crate) fn recipe_armed_by(&self, run_id: &str) -> Option<HeadlessSource> {
        self.user_session
            .recipe_armed_by
            .as_ref()
            .filter(|a| a.run_id == run_id)
            .map(|a| a.source)
    }

    /// Record what armed the run just armed.
    pub(super) fn note_armed_by(&mut self, source: Option<HeadlessSource>) {
        self.user_session.recipe_armed_by = source
            .zip(
                self.user_session
                    .recipe_run
                    .as_ref()
                    .map(|run| run.run_id().to_owned()),
            )
            .map(|(source, run_id)| ArmedBy { run_id, source });
    }

    /// A run action from the runner (§3.10), with its origin (§3.8). Start
    /// starts the named machine step's flow (see the module docs); every
    /// other action is the hand input's (`Start`, `Pause`, `Resume`, `Next`,
    /// `Skip`, `End`) or the runner's (`Back`, `Redo`, `Mark done`), with
    /// their contracts.
    ///
    /// # Errors
    /// [`RecipeActionError::Refused`] with the refused action's message:
    /// nothing changes and nothing is sent. [`RecipeActionError::Failed`]
    /// when the change couldn't be captured.
    pub fn recipe_action(
        &mut self,
        action: RunAction,
        origin: &ActionOrigin,
        at: RunNow,
        bag: Option<&BrewDebitBag>,
        group_evidence: Option<&de1_history::capture::RecipeCaptureGroupEvidence>,
    ) -> Result<RecipeHandChange, RecipeActionError> {
        // Only this device's own tap counts as now when the clock moved on
        // while it waited for the store. A remote's was made on what the
        // remote showed, so a late one is refused.
        if !matches!(origin, ActionOrigin::LocalTap) && at.mono_ms < duration_to_ms(self.clock) {
            return Err(RecipeActionError::refused("That tap came too late"));
        }
        match action.action {
            RunActionKind::StartMachine => self
                .recipe_start_machine(&action, origin, at)
                .map(RecipeHandChange::Machine),
            RunActionKind::Back | RunActionKind::Redo | RunActionKind::MarkDone => {
                self.recipe_live_runner_action(action, at, bag, group_evidence)
            }
            // On a machine step, Skip, End, Pause and Resume are the
            // runner's: the hand input takes only hand steps.
            RunActionKind::Skip
            | RunActionKind::End
            | RunActionKind::Pause
            | RunActionKind::Resume
                if self.recipe_on_machine_step() =>
            {
                self.recipe_live_machine_step_action(action, at, bag, group_evidence)
            }
            RunActionKind::Start
            | RunActionKind::Pause
            | RunActionKind::Resume
            | RunActionKind::Next
            | RunActionKind::Skip
            | RunActionKind::End
            | RunActionKind::Detach => self.recipe_live_hand_input_with_evidence(
                RecipeHandInput::Action(action),
                at,
                bag,
                group_evidence,
            ),
        }
    }

    /// Start the named machine step's flow (M4), as the app's own button
    /// for it does under every start policy (#808). Every refusal is
    /// [`RecipeActionError::Refused`]: nothing has changed yet.
    fn recipe_start_machine(
        &mut self,
        action: &RunAction,
        origin: &ActionOrigin,
        at: RunNow,
    ) -> Result<CoreOutput, RecipeActionError> {
        self.recipe_start_machine_or_refuse(action, origin, at)
            .map_err(RecipeActionError::Refused)
    }

    fn recipe_start_machine_or_refuse(
        &mut self,
        action: &RunAction,
        _origin: &ActionOrigin,
        at: RunNow,
    ) -> Result<CoreOutput, String> {
        if self.read_only || !self.user_session.recipe_attribution {
            return Err("Start needs the local recipe run".into());
        }
        if self.recipe_close_waits() {
            return Err("This recipe has ended · End it to record it".into());
        }
        if let Some(lock) = self
            .pick_lock()
            .filter(|lock| lock.reason != PickLockReason::Brew)
        {
            return Err(lock.note);
        }
        let run = self
            .user_session
            .recipe_run
            .as_ref()
            .ok_or("No local recipe run")?;
        let kind = run.start_flow(action)?;
        let now = self.clock.max(ms_to_duration(at.mono_ms));
        self.clock = now;
        match kind {
            MachineSession::Shot => {
                // The step's frozen profile with its values, which the core
                // prepares (§3.6). Never another profile: a step whose body
                // wasn't frozen at arm doesn't start.
                let profile = action
                    .step_id
                    .as_deref()
                    .and_then(|id| self.recipe_step_profile(id))
                    .ok_or("This shot's profile wasn't saved with the recipe · Arm it again")?;
                let qc = self.user_session.shell_qc;
                // Bound to the run and step until its Espresso goes out.
                let started = self.start_shot_for(&profile, &qc, now, Some(action.clone()));
                if !started.accepted {
                    return Err(started
                        .message
                        .unwrap_or_else(|| "The shot didn't start".to_owned()));
                }
                Ok(started.output)
            }
            // Start only asks for the state, so a steam's time must be on
            // the DE1 already ([`crate::packet_sync`]): it would run for the
            // one the DE1 holds, not the one shown.
            MachineSession::Water | MachineSession::Steam => {
                if kind == MachineSession::Steam
                    && let Some(refusal) = self.steam_time_refusal()
                {
                    return Err(refusal.to_owned());
                }
                let state = match kind {
                    MachineSession::Steam => MachineState::Steam,
                    _ => MachineState::HotWater,
                };
                self.recipe_flow_request = true;
                let out = self.request_machine_state(state);
                self.recipe_flow_request = false;
                if self.request_held() {
                    self.recipe_pour_binding = Some(action.clone());
                }
                Ok(out)
            }
        }
    }

    /// The current step is a machine step (Shot, Water, Steam).
    fn recipe_on_machine_step(&self) -> bool {
        self.user_session.recipe_run.as_ref().is_some_and(|run| {
            // An armed run has nothing to skip or end (the run refuses).
            matches!(run.phase(), RunPhase::Running | RunPhase::Paused)
                .then(|| run.current_index())
                .flatten()
                .and_then(|i| run.doc().steps.get(i))
                .is_some_and(|s| s.group() != de1_domain::StepGroup::Hand)
        })
    }

    /// A runner Start `binding` of a `kind` flow still addresses the run and
    /// step it was admitted for, and the run still counts flows. True when
    /// none is bound.
    pub(crate) fn recipe_start_binding_holds(
        &self,
        binding: Option<&RunAction>,
        kind: MachineSession,
    ) -> bool {
        let Some(action) = binding else {
            return true;
        };
        !self.read_only
            && self.user_session.recipe_attribution
            && !self.recipe_close_waits()
            && self
                .user_session
                .recipe_run
                .as_ref()
                .is_some_and(|run| run.start_flow(action) == Ok(kind))
    }
}

#[cfg(test)]
#[path = "origins_tests.rs"]
mod tests;
