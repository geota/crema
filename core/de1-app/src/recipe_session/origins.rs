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
//! - **Start** ([`RunActionKind::StartMachine`]) on a machine step starts
//!   its flow on a machine that takes app starts (a headless DE1): espresso
//!   through today's start sequence (`shot_start.rs`) with the step's
//!   frozen profile, hot water or steam as the app's own buttons request
//!   them. The run checks the step is the one a flow would count for now
//!   ([`RecipeRun::start_flow`]); the flow then counts for it as any press
//!   does. On a group-head machine, or before `GhcInfo` is read, Start is
//!   refused and nothing is sent: the card shows the group-head prompt
//!   (§3.7). Steam is never chained: each Start is one tap.
use super::*;
use crate::MachineState;
use de1_domain::{CremaProfile, HeadlessSource, StartPolicy};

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
    /// The refused action's message; nothing changes and nothing is sent.
    pub fn recipe_action(
        &mut self,
        action: RunAction,
        origin: &ActionOrigin,
        at: RunNow,
        bag: Option<&BrewDebitBag>,
        group_evidence: Option<&de1_history::capture::RecipeCaptureGroupEvidence>,
    ) -> Result<RecipeHandChange, String> {
        match action.action {
            RunActionKind::StartMachine => self
                .recipe_start_machine(&action, origin, at)
                .map(RecipeHandChange::Machine),
            RunActionKind::Back | RunActionKind::Redo | RunActionKind::MarkDone => {
                self.recipe_live_runner_action(action, at, bag, group_evidence)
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

    /// Start the named machine step's flow (M4). Both origins start only
    /// where an app start works: a relayed Start is allowed where today's
    /// remote policy allows one, a headless machine (§3.8).
    fn recipe_start_machine(
        &mut self,
        action: &RunAction,
        _origin: &ActionOrigin,
        at: RunNow,
    ) -> Result<CoreOutput, String> {
        if self.read_only || !self.user_session.recipe_attribution {
            return Err("Start needs the local recipe run".into());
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
        match self.start_policy() {
            StartPolicy::AppStart => {}
            StartPolicy::GroupHeadOnly => return Err("Press it on the group head".into()),
            StartPolicy::Unknown => {
                return Err("The machine's start mode isn't known yet".into());
            }
        }
        let now = self.clock.max(ms_to_duration(at.mono_ms));
        self.clock = now;
        match kind {
            MachineSession::Shot => {
                // The step's frozen profile, which the core prepared (§3.6);
                // a step with none runs what the DE1 is to hold.
                let profile = action
                    .step_id
                    .as_ref()
                    .and_then(|id| self.user_session.recipe_shot_profiles.get(id))
                    .or_else(|| self.profile_sync.desired_profile().map(|(p, _)| p))
                    .cloned()
                    .ok_or("Choose a profile for this shot first")?;
                let qc = self.user_session.shell_qc;
                let started = self.start_shot(&profile, &qc, now);
                if started.accepted {
                    Ok(started.output)
                } else {
                    Err(started
                        .message
                        .unwrap_or_else(|| "The shot didn't start".to_owned()))
                }
            }
            MachineSession::Water => Ok(self.request_machine_state(MachineState::HotWater)),
            MachineSession::Steam => Ok(self.request_machine_state(MachineState::Steam)),
        }
    }
}

#[cfg(test)]
#[path = "origins_tests.rs"]
mod tests;
