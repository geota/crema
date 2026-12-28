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
//!     was replaced or the run deactivated meanwhile. A remote's is dropped
//!     too once its tap is too old ([`super::relayed`]), or the DE1 is no
//!     longer known to start from the app.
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
use crate::shot_start::StartOrigin;
use de1_domain::recipe_pick::{PickOrigin, PickRequest, PickTarget, PickVerdict};
use de1_domain::{CremaProfile, HeadlessSource};

const ALREADY_STARTING: &str = "It\u{2019}s already starting";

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
pub struct RelayToken {
    /// The last moment, on the core's clock, its tap still counts.
    fresh_until_ms: u64,
}

impl RelayToken {
    /// The hub's relay decoder ([`super::relayed`], §7.1) mints one per
    /// decoded command.
    pub(super) fn mint(fresh_until_ms: u64) -> Self {
        Self { fresh_until_ms }
    }
}

/// A runner Start not yet sent: the run and step it was admitted for, and
/// the limits of a remote's.
#[derive(Debug, Clone)]
pub(crate) struct StartBinding {
    action: RunAction,
    remote: Option<RemoteStart>,
}

/// A remote's Start, which only goes to a DE1 known to start from the app.
#[derive(Debug, Clone, Copy)]
struct RemoteStart {
    /// The last moment it may go; `None` once its pre-shot flush went out,
    /// the start's own first write.
    fresh_until: Option<Duration>,
}

impl StartBinding {
    fn new(action: &RunAction, origin: &ActionOrigin) -> Self {
        Self {
            action: action.clone(),
            remote: match origin {
                ActionOrigin::LocalTap => None,
                ActionOrigin::Relayed(token) => Some(RemoteStart {
                    fresh_until: Some(ms_to_duration(token.fresh_until_ms)),
                }),
            },
        }
    }

    fn fresh_until(&self) -> Option<Duration> {
        self.remote.and_then(|remote| remote.fresh_until)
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
    /// Why a headless `source` can't arm recipe `id` now: the pick gate's
    /// answer (§3.4), which also counts a start still waiting to go, then
    /// what refuses any arm ([`Self::recipe_arm_refusal`]). An expected
    /// refusal: it changes nothing.
    #[must_use]
    pub fn recipe_headless_refusal(&self, source: HeadlessSource, id: &str) -> Option<String> {
        let request = PickRequest {
            target: PickTarget::Recipe,
            id: id.to_owned(),
            origin: PickOrigin::Headless(source),
            bag_changes_profile: None,
        };
        match self.pick(&request) {
            PickVerdict::Refused { message, .. } => Some(message),
            PickVerdict::Allowed { .. } => self.recipe_arm_refusal(),
        }
    }

    /// Arm a recipe from a headless source (§3.8): the pick gate, then the
    /// local arm, and only the arm. See the module docs.
    ///
    /// # Errors
    /// [`Self::recipe_headless_refusal`], or as
    /// [`recipe_attributed_arm_with_profiles`](Self::recipe_attributed_arm_with_profiles).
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
        if let Some(refusal) = self.recipe_headless_refusal(source, &recipe.id) {
            return Err(refusal);
        }
        let change = self.recipe_arm_from(
            recipe,
            plan,
            shot_profiles,
            facts,
            authority,
            at,
            Some(source),
        )?;
        // Somebody chose, as in a pick: a profile restored at a relaunch may
        // upload now (while the DE1 is idle).
        self.profile_sync.attended();
        Ok(change)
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
        // Any of them, also one refused below, ends a water to come (#864);
        // one already let out too, unless the tap asks for it again.
        if matches!(
            action.action,
            RunActionKind::StartMachine | RunActionKind::Start
        ) {
            self.cancel_water_follow(None);
        } else {
            self.withdraw_water_follow(None);
        }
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
            // A remote begins a recipe and starts its first flow in two taps,
            // so its Start takes any first step.
            RunActionKind::Start if matches!(origin, ActionOrigin::Relayed(_)) => {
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
        origin: &ActionOrigin,
        at: RunNow,
    ) -> Result<CoreOutput, String> {
        if self.read_only || !self.user_session.recipe_attribution {
            return Err("Start needs the local recipe run".into());
        }
        if self.recipe_close_waits() {
            return Err(super::RECIPE_HAS_ENDED.into());
        }
        if let Some(lock) = self
            .pick_lock()
            .filter(|lock| lock.reason != PickLockReason::Brew)
        {
            return Err(lock.note);
        }
        // The next shot couldn't be saved either (X66), whoever taps.
        if let Some(refusal) = self.recipe_saves_refusal() {
            return Err(refusal);
        }
        if self.follow_requested() {
            return Err(ALREADY_STARTING.to_owned());
        }
        let run = self
            .user_session
            .recipe_run
            .as_ref()
            .ok_or("No local recipe run")?;
        let kind = run.start_flow(action)?;
        let binding = StartBinding::new(action, origin);
        if binding.remote.is_some() {
            self.remote_start_refusal()?;
        }
        let now = self.clock.max(ms_to_duration(at.mono_ms));
        self.clock = now;
        // A valid start of the user's own ends the wait for a water that
        // never came, and with it the hold on the steam time's packet (#864).
        self.follow_gives_way();
        match kind {
            MachineSession::Shot => {
                // The step's frozen profile with its values, which the core
                // prepares (§3.6). Never another profile: a step whose body
                // wasn't frozen at arm doesn't start.
                let profile = action
                    .step_id
                    .as_deref()
                    .and_then(|id| self.recipe_step_profile(id))
                    .ok_or_else(|| self.no_step_profile(action.step_id.as_deref()))?;
                // Bound to the run and step until its Espresso goes out.
                let origin = match origin {
                    ActionOrigin::LocalTap => StartOrigin::Here,
                    ActionOrigin::Relayed(_) => StartOrigin::Elsewhere,
                };
                let started = self.start_shot_for(&profile, None, now, Some(binding), origin);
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
                let mut out = self.request_machine_state(state);
                self.recipe_flow_request = false;
                if self.request_held() {
                    self.recipe_pour_binding = Some(binding);
                    // A remote's wait may end before the hold does.
                    self.emit_wake(&mut out);
                }
                Ok(out)
            }
        }
    }

    /// Why the Shot step `step_id` has no profile to start on: there was none
    /// for one that takes Brew's, else its body isn't here.
    fn no_step_profile(&self, step_id: Option<&str>) -> &'static str {
        let run = self.user_session.recipe_run.as_ref();
        let takes_brews = run.is_some_and(|run| {
            let step = run.doc().steps.iter().find(|s| Some(&*s.id) == step_id);
            step.is_some_and(|s| match &s.kind {
                de1_domain::StepKind::Shot(shot) => {
                    super::shot_prepare::takes_brews_profile(run.doc(), shot)
                }
                _ => false,
            })
        });
        if takes_brews {
            de1_domain::NO_PROFILE_ISSUE
        } else {
            "This shot's profile wasn't saved with the recipe · Arm it again"
        }
    }

    /// Why a remote's Start on the current step isn't taken, where the hub's
    /// own might be ([`super::relayed`]).
    fn remote_start_refusal(&self) -> Result<(), String> {
        if !self.recipe_step_is_current() {
            let armed = self
                .user_session
                .recipe_run
                .as_ref()
                .is_some_and(|run| run.phase() == RunPhase::Armed);
            return Err(if armed {
                "Start the recipe first"
            } else {
                "Redo this step first"
            }
            .to_owned());
        }
        if self.start_policy() != de1_domain::StartPolicy::AppStart {
            return Err("Start this step at the DE1".to_owned());
        }
        if self.start_under_way() {
            return Err(ALREADY_STARTING.to_owned());
        }
        Ok(())
    }

    /// The run is going and its step is Current: not Unconfirmed, whose flow
    /// was lost and which the runner offers Redo for.
    fn recipe_step_is_current(&self) -> bool {
        self.user_session.recipe_run.as_ref().is_some_and(|run| {
            run.phase() == RunPhase::Running
                && run
                    .current_index()
                    .is_some_and(|i| run.step_status(i) == Some(de1_domain::StepStatus::Current))
        })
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
        binding: Option<&StartBinding>,
        kind: MachineSession,
    ) -> bool {
        let Some(binding) = binding else {
            return true;
        };
        let action = &binding.action;
        let remote_holds = binding.remote.is_none()
            || (!self.start_expired(Some(binding))
                && self.recipe_step_is_current()
                && self.start_policy() == de1_domain::StartPolicy::AppStart);
        remote_holds
            && !self.read_only
            && self.user_session.recipe_attribution
            && !self.recipe_close_waits()
            && self
                .user_session
                .recipe_run
                .as_ref()
                .is_some_and(|run| run.start_flow(action) == Ok(kind))
    }

    /// `binding` is a remote's and its tap is too old to go now.
    pub(crate) fn start_expired(&self, binding: Option<&StartBinding>) -> bool {
        binding
            .and_then(StartBinding::fresh_until)
            .is_some_and(|until| self.clock > until)
    }

    /// When a remote's waiting Start is to be dropped: just past its tap's
    /// last fresh moment. Only while that Start does wait.
    pub(crate) fn remote_start_deadline(&self) -> Option<Duration> {
        let shot = self
            .recipe_shot_binding
            .as_ref()
            .filter(|_| self.start_running());
        let pour = self
            .recipe_pour_binding
            .as_ref()
            .filter(|_| self.request_held());
        [shot, pour]
            .into_iter()
            .filter_map(|binding| binding?.fresh_until())
            .min()
            .map(|until| until + Duration::from_millis(1))
    }

    /// The bound shot Start's pre-shot flush went out: the tap was acted on.
    pub(crate) fn note_start_flush_sent(&mut self) {
        if let Some(remote) = self
            .recipe_shot_binding
            .as_mut()
            .and_then(|binding| binding.remote.as_mut())
        {
            remote.fresh_until = None;
        }
    }
}

#[cfg(test)]
#[path = "origins_tests.rs"]
pub(super) mod tests;
