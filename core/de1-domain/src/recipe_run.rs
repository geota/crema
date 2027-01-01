//! # recipe_run
//!
//! The one runner (recipes-unified §3.1): a recipe's run, sans-IO, with no
//! clock of its own. The caller feeds actions, role-tagged scale readings and
//! ticks, each with the time on both clocks ([`RunNow`]); the run answers
//! with [`RunEvent`]s and a [`RecipeRunView`] the shells draw as it is.
//!
//! **The hand-step engine is the first guided brew's, moved, not rewritten**:
//! the session clock, start on first pour, pause and resume, the
//! approach and boundary cues with the sensor-lag lead, expected durations,
//! the 4 Hz weight recording and the stage marks. A differential test runs
//! both on migrated recipes and asserts the same events, cues, marks and
//! series (`tests/recipe_run_oracle.rs`, which holds the old engine). What is
//! new for hand steps: this cup's targets ([`resolve_steps`]: ratio scaling,
//! the scale a target is weighed on) and Add targets measured from the weight
//! when the step began.
//!
//! **Machine steps** (Shot, Steam, Water) end with their machine flow,
//! whoever started it (§3.9): [`RecipeRun::flow_started`] claims the step a
//! flow counts for and returns its row's [`RunRef`], and
//! [`RecipeRun::flow_ended`] records it there (a kept shot, steam of at least
//! 5 s, any water). A discarded shot leaves its step to do until
//! [`RecipeRun::shot_kept`]. A link lost mid-flow leaves the step
//! Unconfirmed, never waited out. Nothing here writes to the machine or
//! decides when a flow stops; a weight target on a hand step is a cue to the
//! person.
//!
//! **Parking** (§3.12): an armed recipe that needs the DE1 parks when the DE1
//! sleeps, so a later flow is a plain shot. **Snapshot and resume** (§3.14)
//! carry the run across a reload or a restart on the wall clock: monotonic
//! clocks restart at 0, so resume rebases every deadline by the wall-clock
//! gap, then applies the stale bounds.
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

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use de1_protocol::MachineState;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use typeshare::typeshare;

use crate::brew::{BrewSample, BrewSeries, StageMark};
use crate::brew_dose::{BrewDose, brew_dose_view, recipe_brew_step};
use crate::container::{DeviceRole, TargetMode};
use crate::crema_profile::CremaProfile;
use crate::cup_lines::weight;
use crate::effective_profile::CupChanges;
use crate::ids::new_run_id;
use crate::recipe::{
    ProfileChoice, RecipeDoc, RecipeEntry, ShotStep, SteamStep, StepGroup, StepKind, StepKindName,
    WaterAmountKind, WaterStep,
};
use crate::recipe_pick::PickRefusal;
use crate::recipe_quick_save::SavedSteam;
use crate::recipe_relay::{RecipeLastRun, needs_de1, relayed_run_view};
use crate::recipe_rules::{
    CupDoseFrom, EndRule, MachineSession, ResolveCup, ResolvedRecipe, ResolvedStep, StepEnd,
    WeightRule, resolve_steps,
};
use crate::recipe_shot_cup::{MadeShot, one_shot_step};
use crate::recipe_view::{
    ClockCounts, DetachOffer, DoneCard, RecipeRunView, RunClock, RunHolds, RunLead, RunPhase,
    RunScaleNote, RunScaleNoteKind, StepClock, StepResult, StepStatus, ViewUnits, put_water,
    recipe_brew_dose_step, recipe_needs, recipe_page, recipe_weighs_on, run_lead, step_views,
};
use crate::run_record::{
    PartDetail, PartRecord, PartStatus, RunPart, RunRecord, RunRef, RunStatus, WaterSource,
};
use crate::start_policy::group_head_button;
use crate::steam_input::{SteamInput, SteamRan, SteamSetTo, SteamTimeSource, SteamWeigh};

/// Hard cap on recorded samples — ~18 minutes at the 4 Hz recording
/// rate, far beyond any guided brew; recording stops at the cap, the
/// session itself keeps running.
pub const MAX_BREW_SAMPLES: usize = 4_500;

/// Minimum spacing between recorded samples (~4 Hz from a ~10 Hz scale
/// stream).
pub const BREW_SAMPLE_MIN_INTERVAL: Duration = Duration::from_millis(200);

/// Net weight that counts as "the pour started" while armed.
pub const START_ON_POUR_THRESHOLD_G: f32 = 2.0;

/// How far ahead of a *timed* boundary the get-ready cue fires.
pub const APPROACH_LEAD: Duration = Duration::from_secs(3);

/// A cue the shell renders as sound/haptic.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BrewCue {
    /// A boundary is coming: ~3 s before a countdown ends, or a pour is
    /// within sensor-lag + reaction of its weight target. Once per step.
    Approach,
    /// The boundary itself: stop pouring / countdown hit zero on a step
    /// that holds for a tap. Steps that auto-advance signal the boundary
    /// via [`RunEvent::StepChanged`] instead. Once per step.
    Boundary,
}

/// 20 minutes with no progress ends an in-progress run as Partial (§3.10).
pub const RUN_TIMEOUT_MS: u64 = 20 * 60 * 1000;

/// The Done card fades after a minute (§3.12).
pub const DONE_FADE_MS: u64 = 60 * 1000;

/// The apps keep the Done card on screen past its fade, with "Back to …" and
/// Save on it. An app left open must not offer them the next day.
const DONE_CUP_MS: u64 = 4 * 60 * 60 * 1000;

/// A step timed this long or longer lets the screen sleep (§3.13, #636).
pub const SCREEN_LONG_STEP_S: u32 = 15 * 60;

/// An armed hand brew that starts on the first pour holds the screen this
/// long (Q1).
pub const ARMED_SCREEN_HOLD_MS: u64 = 15 * 60 * 1000;

/// A step's reached weight rising by this much is progress (§3.10): more
/// than scale noise on an abandoned cup.
pub const PROGRESS_STEP_G: f32 = 1.0;

/// "↺ Not part of this recipe" stays on a machine step this long after it is
/// done (§3.9).
pub const DETACH_WINDOW_MS: u64 = 60 * 1000;

/// The snapshot's shape ([`RecipeRun::snapshot`]).
const SNAPSHOT_V: u32 = 1;

/// Timed steps shorter than this skip the approach cue.
const APPROACH_MIN_STEP_MS: u64 = 5_000;

/// The human stop-reaction allowance added to the scale's sensor lag when
/// leading a weight target.
const REACTION_ALLOWANCE_S: f32 = 0.8;

/// The reason tags a closed run carries ([`RunRecord::end_reason`]).
pub mod end_reason {
    /// Every step done or skipped.
    pub const DONE: &str = "done";
    /// The End action.
    pub const ENDED: &str = "ended";
    /// 20 minutes with no progress.
    pub const TIMED_OUT: &str = "timedOut";
    /// 20 minutes with no progress, found at resume: "timed out while Crema
    /// was closed" (§3.14).
    pub const TIMED_OUT_CLOSED: &str = "timedOutWhileClosed";
    /// The DE1 was given another profile while a Shot step was prepared:
    /// "The DE1's profile was changed elsewhere". Nothing ends a run so any
    /// more (#1396); runs stored before may have it.
    pub const PROFILE_CHANGED: &str = "profileChanged";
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
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RunArm {
    /// This cup: its dose and the scales connected.
    pub cup: ResolveCup,
    pub units: ViewUnits,
    /// A hand brew starts its clock on the first pour on the cup scale. A
    /// recipe that weighs on the dose scale starts on a tap instead: beans
    /// are weighed there between cups, and would start it.
    pub start_on_pour: bool,
    /// The cup scale's settle lag, which leads weight-target cues.
    pub sensor_lag_ms: u64,
}

/// A pending Water step's values for the DE1 ([`RecipeRun::pending_water`]).
#[derive(Debug, Clone, PartialEq)]
pub struct PendingWater {
    pub step_id: String,
    /// Grams for this cup ([`ResolvedStep::water_g`](crate::ResolvedStep));
    /// `None` when × the shot has no shot to follow.
    pub water_g: Option<f32>,
    /// `None` = the machine's.
    pub temp_c: Option<f32>,
}

/// A pending Steam step's values for the DE1 ([`RecipeRun::pending_steam`]).
#[derive(Debug, Clone, PartialEq)]
pub struct PendingSteam {
    pub run_id: String,
    pub step_id: String,
    /// "By milk": the steam time comes from these grams (or the milk
    /// weighed) and the DE1's calibration. The person's for this cup, else
    /// the recipe's.
    pub milk_g: Option<f32>,
    /// What sets its time in this cup.
    pub input: SteamInput,
    /// "For a time", or by milk with no calibration; `None` = the machine's.
    pub steam_s: Option<f32>,
    /// The heater; `None` = the machine's.
    pub steam_temp_c: Option<f32>,
    /// The finish the milk is steamed to, °C: the step's, else its milk's.
    pub finish_c: f32,
    /// The jug the step names; `None` = any.
    pub vessel_id: Option<String>,
    /// The run has started and not ended. Only then does the step's heater
    /// temperature apply and eco stay off: an armed recipe is often just the
    /// machine's resting state (Decenza #1782).
    pub in_progress: bool,
}

/// The Shot step a shot would count for now ([`RecipeRun::pending_shot`]).
#[derive(Debug, Clone, PartialEq)]
pub struct PendingShot {
    pub step_id: String,
    pub step: ShotStep,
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
    /// Settle an Unconfirmed step as done with what was recorded.
    MarkDone,
    /// "↺ Not part of this recipe": take the flow of the machine step just
    /// done out of the run, within [`DETACH_WINDOW_MS`]. Names the offer's
    /// run, which may be the one that just closed.
    Detach,
    /// Start the named machine step on the DE1 (§3.7): espresso for a Shot
    /// step, hot water for a Water step, steam for a Steam step. Only the
    /// core's `recipe_action` sends it, on a machine that takes app starts;
    /// the run itself changes when the machine reports the flow.
    StartMachine,
}

/// The refusal of an action on a run or step that is no longer current.
pub const MOVED_ON: &str = "That has already moved on";

/// A run action (§3.10): a compare-and-set on the run and, for a step
/// action, on the step it names.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunAction {
    pub run_id: String,
    /// The step the action means: the current one for Next, Skip, Back and
    /// Mark done, the done (or Unconfirmed) step for Redo, the offer's step
    /// for Detach. Pause, Resume and End act on the run: they name the step
    /// shown when pressed, so one pressed on a step since left is refused,
    /// and none when no step was shown (a pick that ends the run). Start
    /// names none.
    pub step_id: Option<String>,
    pub action: RunActionKind,
}

/// What became of the dose scale under a run that weighs on it (#877), for
/// [`RecipeRun::dose_scale_note`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RunScaleState {
    /// Its link is gone, after it read `last_g`.
    Lost { last_g: Option<f32> },
    /// It reads on.
    Back,
    /// It came back reading `at_g`, when it had read `was_g`.
    Rezeroed { at_g: f32, was_g: f32 },
}

/// One scale reading, tagged with the scale's role (Ext E3).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RunReading {
    pub role: DeviceRole,
    /// Net weight, grams (spike-gated, tared).
    pub weight_g: f32,
    pub flow_g_s: Option<f32>,
}

/// A machine flow as it ended (§3.9), whoever started it: `ShotCompleted`,
/// `SteamSessionCompleted` or `WaterSessionCompleted`, or the last-shot record
/// after a reconnect.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FlowEnd {
    pub kind: MachineSession,
    /// The shot row's id for a shot; the session's id otherwise.
    pub id: String,
    /// A shot kept, not discarded behind an Undo. Steam and water: true.
    pub kept: bool,
    /// Seconds it ran: Steam counts from 5 s.
    pub ran_s: Option<f32>,
    /// What the cup scale weighed: a shot's yield (a Water step's × shot
    /// target follows it), the water poured, or the milk steamed.
    pub weighed_g: Option<f32>,
    /// What the milk probe read when steam stopped, °C (milk-probes P6).
    pub finish_measured_c: Option<f32>,
    /// What a steam ran to, as it began.
    #[serde(default)]
    pub steam_ran: Option<SteamRan>,
    /// A shot that ran on a profile other than the step's (an early press
    /// during the upload): recorded and tagged, and the run carries on.
    pub previous_profile: bool,
    /// Wall-clock ms the flow started. A flow whose start this run didn't
    /// claim counts only if it started after the run was armed, so a flow
    /// from before (a shot pulled while parked, steam from the cup that just
    /// closed, an old record) is never matched into it. Use the same wall
    /// clock as `RunNow.wall_ms`. An unknown start is 0 (refused for an
    /// unclaimed flow); never substitute the end time.
    pub started_ms: u64,
}

/// Opaque identity for a physical start claim, separate from the eventual
/// history row id. A later flow of the same kind (even on the same step)
/// has a different claim. App lifecycle code uses it to settle only the
/// actual start whose completion it captured.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlowClaim {
    run_ref: RunRef,
    claim_no: u64,
    started_ms: u64,
}

impl FlowClaim {
    #[must_use]
    pub fn run_ref(&self) -> &RunRef {
        &self.run_ref
    }

    /// The actual wall-clock start, 0 when it was unknown. Later clock
    /// synchronization cannot replace this fact with an invented start.
    #[must_use]
    pub fn started_ms(&self) -> u64 {
        self.started_ms
    }
}

/// What the core knows at resume (§3.14).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ResumeFacts {
    /// The DE1 is asleep, or slept since the snapshot was written.
    pub de1_slept: bool,
    /// The run is deactivated with its close waiting for the user (End or
    /// Mark done with the history's facts): no timeout closes it at resume.
    pub close_pending: bool,
}

/// Identity of the actual local history authority. The epoch is renewed
/// after rebuild or erase even if the numeric generation is reused.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureAuthority {
    pub generation: u32,
    pub epoch: String,
}

/// Local session identity and revision of its durable capture. Ordinary
/// preferences must match this stamp before recovering the checkpoint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureRevision {
    pub authority: CaptureAuthority,
    pub lineage: String,
    pub revision: u64,
}

/// Device-local compact cup and run checkpoint, never a portable record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureCheckpoint {
    pub stamp: CaptureRevision,
    pub open_run: Option<OpenRunProjection>,
    pub session_json: String,
}

/// Device-local projection of the active run's positive shot owners.
/// This is not a closed record or a portable history type.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenRunProjection {
    pub run_id: String,
    pub shots: Vec<OwnedShot>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OwnedShot {
    pub id: String,
    pub link: RunRef,
}

/// An exact prior positive owner removed without a replacement capture.
/// A lost redo preserves the older linked history; an explicit detach
/// patches only that row's attribution. Neither deletes the row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum OwnerRelease {
    Unconfirmed {
        owner: OwnedShot,
    },
    Detach {
        owner: OwnedShot,
        recipe_name: String,
    },
}

impl OwnerRelease {
    #[must_use]
    pub fn owner(&self) -> &OwnedShot {
        match self {
            Self::Unconfirmed { owner } | Self::Detach { owner, .. } => owner,
        }
    }
}

/// A closed run: what the core records (§4.3, wired with the history writes
/// in the app core).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RunClosed {
    pub record: RunRecord,
    /// The resolved brew before Complete rearms the next cup.
    pub resolved_brew: Option<crate::ResolvedBrew>,
    /// The weight series and stage marks across the hand steps.
    pub series: BrewSeries,
    /// Session time, pauses excluded.
    pub duration_ms: u64,
    /// The last net weight on the cup scale.
    pub final_weight_g: Option<f32>,
}

/// The actual local bag at the ordered live capture boundary. For a mixed
/// run's final shot this is AFTER that component shot's own effect plan.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrewDebitBag {
    pub bean_id: String,
    pub weight: crate::BagWeight,
}

impl BrewDebitBag {
    fn matches_bean(&self, bean_id: Option<&str>) -> bool {
        Some(self.bean_id.as_str()) == bean_id
            && !self.bean_id.trim().is_empty()
            && self.weight.remaining.is_finite()
            && self.weight.remaining >= 0.0
            && self.weight.bag_size.is_finite()
            && self.weight.bag_size >= 0.0
    }
}

fn selected_bean(row: &crate::StoredShot) -> Option<&str> {
    row.bean.as_ref().and_then(|bean| bean.bean_id.as_deref())
}

/// Fresh actual kept component's existing shot debit, before any closing
/// hand-brew effect. A recorded dose takes precedence over the shell's
/// ordinary profile-dose fallback. Undo never creates a new plan: its
/// physical completion already debited the ground coffee.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ComponentDebitPlan {
    pub row_id: String,
    pub bag: Option<BrewDebitBag>,
    pub dose_g: Option<f32>,
    pub debit: crate::ShotDebit,
}

impl ComponentDebitPlan {
    /// Exact plan for a fresh kept component. The caller supplies current
    /// local bag facts and the existing fallback dose if the row lacks it.
    #[must_use]
    pub fn for_row(
        row: &crate::StoredShot,
        bag: Option<&BrewDebitBag>,
        fallback_dose_g: Option<f32>,
    ) -> Option<Self> {
        row.run.as_ref()?;
        Self::physical_plan(row, bag, fallback_dose_g)
    }

    /// The same existing arithmetic for the actual unlinked aborted pull,
    /// at its physical end rather than when Undo later keeps it.
    #[must_use]
    pub fn for_aborted_row(
        row: &crate::StoredShot,
        bag: Option<&BrewDebitBag>,
        fallback_dose_g: Option<f32>,
    ) -> Option<Self> {
        if row.run.is_some() || row.recipe_name.is_some() || row.record.samples.is_empty() {
            return None;
        }
        Self::physical_plan(row, bag, fallback_dose_g)
    }

    fn physical_plan(
        row: &crate::StoredShot,
        bag: Option<&BrewDebitBag>,
        fallback_dose_g: Option<f32>,
    ) -> Option<Self> {
        let bean_id = selected_bean(row);
        let dose_g = row.metadata.dose.or(fallback_dose_g);
        if row.replay
            || row.mirror_copy
            || row.run_only
            || row.brew_method.is_some()
            || dose_g.is_some_and(|g| !g.is_finite())
            || bag.is_some_and(|b| !b.matches_bean(bean_id))
        {
            return None;
        }
        Some(Self {
            row_id: row.id.clone(),
            bag: bag.cloned(),
            dose_g,
            debit: crate::shot_debit(&crate::ShotDebitInput {
                has_bag: bean_id.is_some(),
                bag: bag.map(|b| b.weight),
                dose_g,
                debit: true,
            }),
        })
    }

    /// The actual captured row must already be stamped with this effect.
    #[must_use]
    pub fn matches(&self, row: &crate::StoredShot) -> bool {
        Self::for_row(row, self.bag.as_ref(), self.dose_g).as_ref() == Some(self)
            && row.bag_debit == self.debit.bag_debit
    }

    /// Exact stamped actual abort, before it acquires any RunRef on Undo.
    #[must_use]
    pub fn matches_aborted(&self, row: &crate::StoredShot) -> bool {
        Self::for_aborted_row(row, self.bag.as_ref(), self.dose_g).as_ref() == Some(self)
            && row.bag_debit == self.debit.bag_debit
    }

    /// Input to a later summary using the same bag in this transaction.
    #[must_use]
    pub fn post_bag(&self) -> Option<BrewDebitBag> {
        self.bag.clone().map(|mut bag| {
            bag.weight.remaining = self.debit.remaining.unwrap_or(bag.weight.remaining);
            bag
        })
    }
}

/// The journal-only effect of a real aborted pull. The captured row is not
/// inserted into history before Undo; only its debit and the active session
/// checkpoint are committed at physical completion.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AbortedGroundEffect {
    pub shot_json: String,
    pub plan: ComponentDebitPlan,
}

/// An immutable once-debit plan bound to the new actual summary ID. The
/// history receipt fingerprints this plan; it does not itself edit bags.
/// Shell journal/ack integration must apply it once, after the history write.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrewDebitPlan {
    pub row_id: String,
    pub bag: Option<BrewDebitBag>,
    pub debit: crate::ShotDebit,
}

impl BrewDebitPlan {
    fn for_row(row: &crate::StoredShot, bag: Option<&BrewDebitBag>) -> Option<Self> {
        let bean_id = selected_bean(row);
        if bag.is_some_and(|b| !b.matches_bean(bean_id)) {
            return None;
        }
        Some(Self {
            row_id: row.id.clone(),
            bag: bag.cloned(),
            debit: crate::shot_debit(&crate::ShotDebitInput {
                has_bag: bean_id.is_some(),
                bag: bag.map(|b| b.weight),
                dose_g: row.metadata.dose,
                debit: true,
            }),
        })
    }

    /// The actual row, exact bag identity/weight and existing debit arithmetic
    /// must agree. A replay cannot substitute a different plan or row ID.
    #[must_use]
    pub fn matches(&self, row: &crate::StoredShot) -> bool {
        Self::for_row(row, self.bag.as_ref()).as_ref() == Some(self)
            && row.bag_debit == self.debit.bag_debit
    }
}

/// The one actual row, allocated at live closure but not writable until the
/// caller supplies its ordered bag facts. A failed match leaves it intact;
/// successful completion consumes it. Never created by resume or import.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LiveBrewSummaryDraft {
    row: Option<crate::StoredShot>,
}

impl LiveBrewSummaryDraft {
    /// Frozen bag identity, if selected, for ordering a closing component.
    #[must_use]
    pub fn bean_id(&self) -> Option<&str> {
        self.row.as_ref()?.bean.as_ref()?.bean_id.as_deref()
    }

    /// Finish this capture once, without applying the bag change here.
    ///
    /// # Errors
    /// The draft was already consumed or the bag doesn't match the frozen row.
    pub fn finish(
        &mut self,
        bag: Option<&BrewDebitBag>,
    ) -> Result<(crate::StoredShot, BrewDebitPlan), String> {
        let row = self.row.as_ref().ok_or("Hand-brew summary already taken")?;
        let plan = BrewDebitPlan::for_row(row, bag).ok_or("Hand-brew debit bag changed")?;
        let mut row = self.row.take().ok_or("Hand-brew summary already taken")?;
        row.bag_debit = plan.debit.bag_debit;
        Ok((row, plan))
    }
}

impl RunClosed {
    /// Build the actual hand-brew row once after local resume closes the
    /// run. Recovery carries stage marks but no samples and never debits a
    /// bag again. The caller freezes the selected bag and grinder at arm.
    #[must_use]
    pub fn recovered_brew_row(
        &mut self,
        selections: &crate::ShotSelections,
    ) -> Option<crate::StoredShot> {
        if !self.series.samples.is_empty() {
            return None;
        }
        let mut row = self.brew_summary_row(selections)?;
        row.bag_debit = crate::shot_debit(&crate::ShotDebitInput {
            has_bag: row.bean.as_ref().and_then(|b| b.bean_id.as_ref()).is_some(),
            ..Default::default()
        })
        .bag_debit;
        self.record.matches_recovered_brew_row(&row).then_some(row)
    }

    /// Freeze a live summary at the actual closure, before the next run can
    /// replace the plan or samples. The bag change stays a separate ordered
    /// effect of this exact row, not a replay of a recovered RunClosed.
    #[must_use]
    pub fn live_brew_draft(
        &mut self,
        selections: &crate::ShotSelections,
    ) -> Option<LiveBrewSummaryDraft> {
        let row = self.brew_summary_row(selections)?;
        self.record.summary_brew_live = true;
        Some(LiveBrewSummaryDraft { row: Some(row) })
    }

    fn brew_summary_row(
        &mut self,
        selections: &crate::ShotSelections,
    ) -> Option<crate::StoredShot> {
        if self.record.summary_shot_id.is_some() {
            return None;
        }
        let brew = self.resolved_brew.as_ref()?;
        self.record.resolved_brew = Some(brew.clone());
        self.record.summary_shot_id = Some(crate::new_shot_id());
        let mut row = self
            .record
            .hand_brew_row_base(std::time::Duration::from_millis(self.duration_ms))?;
        let weight = self
            .final_weight_g
            .filter(|g| g.is_finite() && *g > 0.0)
            .unwrap_or(brew.water_g);
        if crate::is_espresso_method(row.brew_method.as_deref()) {
            row.metadata.yield_out = Some(weight);
        } else {
            row.metadata.water_g = Some(weight);
        }
        let nonblank = |s: &Option<String>| {
            s.as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        };
        row.grinder_id = nonblank(&selections.grinder_id);
        row.grinder_model = nonblank(&selections.grinder_name);
        row.metadata.grinder_setting = nonblank(&selections.grind);
        row.bean = selections.bean.clone().map(|bean| crate::ShotBean {
            grinder_setting: None,
            grinder: None,
            ..bean
        });
        // Only hand-step stage marks belong to a hand-brew summary. Indices
        // remain actual recipe indices, never renumbered around machine steps.
        let mut series = self.series.clone();
        series
            .stage_marks
            .retain(|mark| self.record.is_hand_brew_stage(mark.step_index));
        row.brew_series = Some(series);
        Some(row)
    }
}

/// Something the run did. Serialized only inside a durable capture inbox
/// entry, never as a portable format.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "data",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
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
    /// A flow counted for a step (§3.9). `run_ref` is its row's link; for a
    /// shot kept after a discard it can differ from the one its start got.
    FlowCounted { flow_id: String, run_ref: RunRef },
    /// "↺ Not part of this recipe": the flow is out of the run. `closed`: the
    /// run had already closed, so its stored record changes where history
    /// lives; otherwise the step is to do again.
    Detached {
        run_id: String,
        step_id: String,
        flow_id: Option<String>,
        closed: bool,
    },
    /// The DE1 slept with the recipe armed (§3.12): no flow counts for it
    /// until it is armed again.
    Parked,
}

/// One step's state in the run.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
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
    /// The flow that did it: a shot's row id, a session's id.
    flow_id: Option<String>,
    previous_profile: bool,
    /// Seconds its flow ran.
    ran_s: Option<f32>,
    /// What the cup scale weighed for its flow.
    weighed_g: Option<f32>,
    /// What the milk probe read when its steam stopped.
    finish_measured_c: Option<f32>,
    /// What its steam ran to.
    #[serde(skip_serializing_if = "Option::is_none")]
    steam_ran: Option<SteamRan>,
    /// What sets this Steam step's time in this cup.
    #[serde(skip_serializing_if = "SteamInput::unsaved")]
    steam_input: SteamInput,
    /// What Save made the recipe's on this Shot step.
    #[serde(skip_serializing_if = "Option::is_none")]
    saved_shot: Option<SavedShot>,
    /// What its shot was started with. It goes where the shot's result goes: a
    /// Back or Redo leaves it, and the next shot replaces it.
    #[serde(skip_serializing_if = "Option::is_none")]
    made: Option<Box<MadeShot>>,
    /// The grams the DE1 was asked for as its water began.
    #[serde(skip_serializing_if = "Option::is_none")]
    asked_g: Option<f32>,
    /// Redone: a Redo, or a new flow over a recorded one, replaced its
    /// result.
    redo: bool,
    /// A Back or Redo made this done step current again (§3.10): its result
    /// stands until the next one replaces it, so a run that closes first
    /// records it done with that result, at these times. Only read while
    /// the step is pending or current; a new result ends it.
    held: Option<Held>,
}

/// A done step's times while a Back or Redo holds its result.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Held {
    began_ms: Option<u64>,
    ended_ms: Option<u64>,
    /// A Redo: the next result marks the step Redone.
    redo: bool,
}

/// A machine flow running now.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RunningFlow {
    kind: MachineSession,
    /// The step it counts for, claimed at its start.
    step: usize,
    /// Its start already moved the run there. Steam's doesn't: a purge under
    /// 5 s must change nothing.
    applied: bool,
    #[serde(default)]
    claim_no: u64,
    #[serde(default)]
    started_ms: u64,
    #[serde(flatten)]
    ran: ShotRan,
}

/// What a shot runs.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct ShotRan {
    /// The grams the DE1 is told to stop at ([`RecipeRun::set_shot_target`]),
    /// 0 for none.
    #[serde(skip_serializing_if = "Option::is_none")]
    target_g: Option<f32>,
    /// The dose, when that is this cup's or the step's.
    #[serde(skip_serializing_if = "Option::is_none")]
    dose_g: Option<f32>,
    /// A recipe's one Shot: what it was started with.
    #[serde(skip_serializing_if = "Option::is_none")]
    made: Option<Box<MadeShot>>,
}

/// A shot discarded behind an Undo, with the target it ran to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DiscardedShot {
    #[serde(flatten)]
    flow: FlowEnd,
    #[serde(flatten)]
    ran: ShotRan,
}

/// The cup that is Done, of a recipe with one Shot, as it was made: all that
/// its Done card's Save reads. The next cup's changes are no part of it. It
/// outlasts the card's fade ([`RecipeRun::done_cup`]).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DoneCup {
    #[serde(with = "doc_json")]
    pub doc: RecipeDoc,
    /// Its shot; `None` when it was skipped.
    #[serde(default)]
    pub shot: Option<MadeShot>,
    /// The Steam steps set for it.
    #[serde(default)]
    pub steam: Vec<SavedSteam>,
    /// The dose typed for its hand brew.
    #[serde(default)]
    pub brew: Option<BrewDose>,
    /// Wall time it is offered until ([`DONE_CUP_MS`]).
    #[serde(default)]
    until_ms: u64,
    /// Saved, or a Save made since has the recipe's values; not once undone.
    #[serde(default)]
    saved: bool,
}

/// "↺ Not part of this recipe", while it lasts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Detach {
    offer: DetachOffer,
    until_mono: u64,
    flow_id: Option<String>,
}

/// A run's snapshot ([`RecipeRun::snapshot`]): the run with its times on
/// its own monotonic clock, and when it was written on both clocks.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Snapshot {
    v: u32,
    saved_mono_ms: u64,
    saved_wall_ms: u64,
    run: RecipeRun,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SnapshotOut<'a> {
    v: u32,
    saved_mono_ms: u64,
    saved_wall_ms: u64,
    run: &'a RecipeRun,
}

/// The recipe in a snapshot, as its stored JSON.
mod doc_json {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    use crate::recipe::RecipeDoc;

    pub(super) fn serialize<S: Serializer>(d: &RecipeDoc, s: S) -> Result<S::Ok, S::Error> {
        d.serialize(s)
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<RecipeDoc, D::Error> {
        let v = serde_json::Value::deserialize(d)?;
        RecipeDoc::from_value(v).map_err(serde::de::Error::custom)
    }
}

/// The recipe as Brew's Save, or its Undo, left it: the next cup's. This one
/// runs on with its frozen copy (§3.5).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SavedRecipe {
    #[serde(with = "doc_json")]
    next: RecipeDoc,
    /// Its Shot steps' profiles, by step id.
    #[serde(default)]
    shot_profiles: BTreeMap<String, CremaProfile>,
}

/// This cup's values that Save made the recipe's, on a Shot step: they lie
/// between the step's own and the one-offs (settings-layering §2.9), for the
/// rest of this cup.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SavedShot {
    pub changes: CupChanges,
    /// The dose's place in the cup's dose order: a newer weigh still wins.
    pub dose_seq: Option<u64>,
}

/// What the last Save found in the layer, for its Undo.
#[derive(Debug, Clone, Default)]
struct BeforeSave {
    shot: Option<(String, Option<SavedShot>)>,
    steam: Vec<(String, SteamInput)>,
}

fn no_steps() -> ResolvedRecipe {
    ResolvedRecipe {
        brew: None,
        steps: Vec::new(),
    }
}

/// Who armed a run (Q1, #940 F5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum ArmedBy {
    /// A pick, a tap on "Arm", or arming again after End or parking.
    #[default]
    Person,
    /// Done's automatic re-arm for the next cup (§3.12).
    Done,
}

impl ArmedBy {
    #[allow(clippy::trivially_copy_pass_by_ref)] // serde's skip_serializing_if
    fn is_person(&self) -> bool {
        *self == Self::Person
    }
}

/// A recipe's run: armed, in progress, done (and re-armed), ended or parked.
///
/// Every monotonic time it keeps is on its own clock: the caller's plus
/// `shift`, which is 0 until a resume rebases it.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecipeRun {
    #[serde(with = "doc_json")]
    doc: RecipeDoc,
    arm: RunArm,
    run_id: String,
    #[serde(skip, default = "no_steps")]
    resolved: ResolvedRecipe,
    /// Each step's label as the view shows it.
    #[serde(skip)]
    labels: Vec<String>,
    #[serde(skip)]
    needs_de1: bool,
    /// This run's monotonic clock minus the caller's.
    #[serde(skip)]
    shift: i64,
    phase: RunPhase,
    end_reason: Option<String>,
    armed_at: RunNow,
    /// Who armed this run: Q1's armed screen hold follows only a person's
    /// arm. A snapshot from before this field was a person's arm.
    #[serde(default, skip_serializing_if = "ArmedBy::is_person")]
    armed_by: ArmedBy,
    started: Option<RunNow>,
    paused_since: Option<u64>,
    paused_accum: u64,
    current: usize,
    approach_cued: bool,
    boundary_cued: bool,
    target_met: bool,
    steps: Vec<StepRun>,
    /// The live series; a snapshot carries none (§3.14).
    #[serde(skip)]
    samples: Vec<BrewSample>,
    stage_marks: Vec<StageMark>,
    last_sample_at: Option<u64>,
    weights: Vec<(DeviceRole, f32)>,
    /// The last weight for the record, from the scale the run weighs on
    /// ([`recipe_weighs_on`]): every reading but those waiting for the first
    /// pour.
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
    /// That cup, for a Save from its Done card ([`Self::done_cup`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    done_cup: Option<Box<DoneCup>>,
    /// Another recipe was picked before this one began, or that pick was
    /// undone, or it is only picked ([`RecipeRun::with_waiting_steam`]): its
    /// Steam steps' values wait for the pick or the next arm
    /// ([`RecipeRun::take_left_steam`]).
    #[serde(skip)]
    steam_left: bool,
    done_fades_mono: Option<u64>,
    flow: Option<RunningFlow>,
    /// Each physical start has a fresh identity, even if the same step is
    /// retried. It is never a history id.
    #[serde(default)]
    next_flow_claim: u64,
    /// Shots discarded behind an Undo: kept after all
    /// ([`RecipeRun::shot_kept`]), one is matched again.
    discarded: Vec<DiscardedShot>,
    detach: Option<Detach>,
    /// Brew's Save stored another version of the recipe since the run was
    /// armed ([`RecipeRun::set_next_recipe`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    saved: Option<Box<SavedRecipe>>,
    /// For the last Save's Undo. Not in a snapshot, as the cup's isn't.
    #[serde(skip)]
    before_save: Option<BeforeSave>,
    /// The Shot steps' profiles of a saved recipe the run has just taken, for
    /// the caller that keeps them ([`RecipeRun::take_shot_profiles`]).
    #[serde(skip)]
    taken_profiles: Option<BTreeMap<String, CremaProfile>>,
    /// The last run this recipe closed, for a remote (§7.1). Not in a
    /// snapshot: a restarted hub has none until the next close.
    #[serde(skip)]
    last_run: Option<Arc<RecipeLastRun>>,
}

fn ms_u64(d: std::time::Duration) -> u64 {
    u64::try_from(d.as_millis()).unwrap_or(u64::MAX)
}

impl RecipeRun {
    /// Arm `doc` for this cup with `run_id` (`run:<uuid-v7>`). Its targets
    /// are resolved now and frozen for the run (§3.5).
    #[must_use]
    pub fn arm(doc: RecipeDoc, arm: RunArm, run_id: String, now: RunNow) -> Self {
        Self::armed_by(doc, arm, run_id, now, ArmedBy::Person)
    }

    fn armed_by(doc: RecipeDoc, arm: RunArm, run_id: String, now: RunNow, by: ArmedBy) -> Self {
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
            shift: 0,
            phase: RunPhase::Armed,
            end_reason: None,
            armed_at: now,
            armed_by: by,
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
            saved: None,
            before_save: None,
            taken_profiles: None,
            reached_high: None,
            last_progress_mono: now.mono_ms,
            done: None,
            done_cup: None,
            steam_left: false,
            done_fades_mono: None,
            flow: None,
            next_flow_claim: 0,
            discarded: Vec::new(),
            detach: None,
            last_run: None,
        }
    }

    /// The caller's time on this run's clock.
    fn local(&self, now: RunNow) -> RunNow {
        let m = i128::from(now.mono_ms) + i128::from(self.shift);
        RunNow {
            mono_ms: u64::try_from(m.max(0)).unwrap_or(u64::MAX),
            wall_ms: now.wall_ms,
        }
    }

    /// This run's monotonic ms on the caller's clock.
    fn external(&self, mono_ms: u64) -> u64 {
        let m = i128::from(mono_ms) - i128::from(self.shift);
        u64::try_from(m.max(0)).unwrap_or(u64::MAX)
    }

    /// Resolves this cup's targets again (a shot poured changes × shot
    /// water).
    fn resolve(&mut self) {
        self.resolved = resolve_steps(&self.doc, &self.arm.cup);
        self.labels = step_views(&self.doc, &self.resolved, &[], &self.arm.units)
            .into_iter()
            .map(|v| v.label)
            .collect();
    }

    /// This cup's targets, with what each Shot step is to run to and its
    /// dose, by step id (`previews`, `doses`): for the steps still to do, and
    /// those whose shot left none. A running shot's own stand, and so do a
    /// done one's.
    #[must_use]
    pub fn resolved_with(
        &self,
        previews: &BTreeMap<String, f32>,
        doses: &BTreeMap<String, f32>,
    ) -> ResolvedRecipe {
        let mut cup = self.arm.cup.clone();
        for (i, step) in self.doc.steps.iter().enumerate() {
            let running = self
                .flow
                .as_ref()
                .filter(|f| f.step == i)
                .and_then(|f| f.ran.target_g);
            let open = matches!(
                self.steps[i].status,
                StepStatus::Pending | StepStatus::Current
            );
            let ran = cup.shot_targets.get(&step.id).copied().filter(|_| !open);
            match running.or(ran).or_else(|| previews.get(&step.id).copied()) {
                Some(g) => cup.shot_targets.insert(step.id.clone(), g),
                None => cup.shot_targets.remove(&step.id),
            };
            let flow = self.flow.as_ref().filter(|f| f.step == i);
            // A shot that ran says what it ran, a dose or none.
            let ran = running.is_some() || ran.is_some();
            let dose = match flow {
                Some(f) => f.ran.dose_g,
                None if ran => cup.shot_doses.get(&step.id).copied(),
                None => doses.get(&step.id).copied(),
            };
            match dose {
                Some(g) => cup.shot_doses.insert(step.id.clone(), g),
                None => cup.shot_doses.remove(&step.id),
            };
        }
        resolve_steps(&self.doc, &cup)
    }

    /// The running shot's target, as [`set_shot_target`](Self::set_shot_target)
    /// last gave it.
    #[must_use]
    pub fn shot_target_g(&self) -> Option<f32> {
        self.flow.as_ref().and_then(|f| f.ran.target_g)
    }

    /// The grams the DE1 is told to stop the running shot at, 0 for none.
    /// Its step keeps the last one given once the shot counts: the water ×
    /// the shot, the step, the record and the remotes all read it. A no-op
    /// with no shot running.
    pub fn set_shot_target(&mut self, g: f32) {
        if let Some(f) = &mut self.flow
            && f.kind == MachineSession::Shot
        {
            f.ran.target_g = Some(g);
        }
    }

    /// The dose the running shot was started with, and for a recipe's one Shot
    /// what the person made of it: kept with its target.
    pub fn set_shot_made(&mut self, dose_g: Option<f32>, made: Option<MadeShot>) {
        if let Some(f) = &mut self.flow
            && f.kind == MachineSession::Shot
        {
            f.ran.dose_g = dose_g;
            f.ran.made = made.map(Box::new);
        }
    }

    /// What Shot step `step_id`'s shot was started with: the one running, else
    /// the one made or lost. `None` while the step is still to do.
    #[must_use]
    pub fn made_shot(&self, step_id: &str) -> Option<&MadeShot> {
        let i = self.doc.steps.iter().position(|s| s.id == step_id)?;
        let to_do = matches!(
            self.steps[i].status,
            StepStatus::Pending | StepStatus::Current
        );
        match self.flow.as_ref().filter(|f| f.step == i) {
            Some(f) => f.ran.made.as_deref(),
            None => self.steps[i].made.as_deref().filter(|_| !to_do),
        }
    }

    /// The running water was asked for with what each Shot step still to do
    /// would run to (`previews`), as [`pending_water`](Self::pending_water)
    /// was before it began: the record keeps that.
    pub fn note_water_asked(&mut self, previews: impl FnOnce() -> BTreeMap<String, f32>) {
        let Some(i) = (self.flow.as_ref())
            .filter(|f| f.kind == MachineSession::Water)
            .map(|f| f.step)
        else {
            return;
        };
        let asked = (self.water_step(i, previews)).and_then(|(_, r)| r.water_pours());
        self.steps[i].asked_g = asked.map(|(g, _)| g);
    }

    /// Step `i`'s shot ran `ran`; empty = not known.
    fn keep_shot_target(&mut self, i: usize, ran: ShotRan) {
        let ShotRan {
            target_g,
            dose_g,
            made,
        } = ran;
        self.steps[i].made = made;
        let id = self.step_id(i);
        match dose_g {
            Some(g) => self.arm.cup.shot_doses.insert(id.clone(), g),
            None => self.arm.cup.shot_doses.remove(&id),
        };
        match target_g {
            Some(g) => self.arm.cup.shot_targets.insert(id, g),
            None => self.arm.cup.shot_targets.remove(&id),
        };
        self.resolve();
    }

    /// This cup's dose as the run holds it, grams; `None` = the recipe's.
    #[must_use]
    pub const fn cup_dose_g(&self) -> Option<f32> {
        self.arm.cup.dose_g
    }

    /// The hand brew's first step, when this cup's dose is the hand brew's:
    /// after a Shot step it was that shot's.
    #[must_use]
    pub fn brew_dose_step(&self) -> Option<usize> {
        recipe_brew_dose_step(&self.doc)
    }

    /// Whether this cup's dose still goes to the hand brew (dual-scale.md
    /// flow E): until its first hand step begins, by a tap or the first pour.
    #[must_use]
    pub fn brew_dose_open(&self) -> bool {
        self.brew_dose_step().is_some_and(|i| self.step_open(i))
    }

    /// Whether the hand brew's dose can still be typed: as
    /// [`Self::brew_dose_open`], and also behind a Shot step (#1215).
    #[must_use]
    pub fn brew_open(&self) -> bool {
        recipe_brew_step(&self.doc).is_some_and(|i| self.step_open(i))
    }

    /// Step `i` hasn't begun, on a run that can still reach it.
    fn step_open(&self, i: usize) -> bool {
        self.phase == RunPhase::Armed
            || (self.in_progress()
                && self.current < i
                && self.steps[i].status == StepStatus::Pending)
    }

    /// Where the dose this cup holds came from.
    #[must_use]
    pub const fn cup_dose_from(&self) -> CupDoseFrom {
        self.arm.cup.dose_from
    }

    /// Sets this cup's dose for the hand brew while [`Self::brew_open`];
    /// `None` = the recipe's. The targets still to come follow.
    pub fn set_brew_dose(&mut self, dose: Option<BrewDose>) {
        if !self.brew_open() {
            return;
        }
        BrewDose::put(dose, &mut self.arm.cup);
        self.resolve();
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

    /// The units its texts are in.
    #[must_use]
    pub const fn units(&self) -> &ViewUnits {
        &self.arm.units
    }

    /// The values Save made the recipe's on Shot step `step_id`, which this
    /// cup runs on with.
    #[must_use]
    pub fn saved_shot(&self, step_id: &str) -> Option<SavedShot> {
        let i = self.doc.steps.iter().position(|s| s.id == step_id)?;
        self.steps[i].saved_shot
    }

    /// Steam step `i` as this cup has it: the recipe's, with the value Save
    /// made the recipe's.
    fn steam_step(&self, i: usize) -> Option<SteamStep> {
        let StepKind::Steam(step) = &self.doc.steps[i].kind else {
            return None;
        };
        let mut step = step.clone();
        match self.steps[i].steam_input.saved_to() {
            Some(SteamSetTo::MilkG(g)) => step.milk_g = Some(g),
            Some(SteamSetTo::SteamS(s)) => step.steam_s = Some(s),
            None => {}
        }
        Some(step)
    }

    /// The recipe the next cup is armed with, and its Shot steps' profiles
    /// when they aren't this run's.
    fn next_recipe(&mut self) -> (RecipeDoc, Option<BTreeMap<String, CremaProfile>>) {
        match self.saved.take() {
            Some(s) => (s.next, Some(s.shot_profiles)),
            None => (self.doc.clone(), None),
        }
    }

    /// The profiles of a saved recipe the run took since the last call.
    pub fn take_shot_profiles(&mut self) -> Option<BTreeMap<String, CremaProfile>> {
        self.taken_profiles.take()
    }

    /// The stored recipe is now `next`, by Brew's Save or its Undo
    /// (settings-layering §2.9): the next cup is armed with it. This one runs
    /// on with its frozen copy.
    pub fn set_next_recipe(
        &mut self,
        next: RecipeDoc,
        shot_profiles: BTreeMap<String, CremaProfile>,
    ) {
        self.saved = Some(Box::new(SavedRecipe {
            next,
            shot_profiles,
        }));
    }

    /// The Shot steps in `to` name these profiles now, `(id, name)` by step
    /// id: a built-in drink's, before its run starts, follow the bag. A step
    /// on "the bean's profile" names none.
    pub fn name_shot_profiles(&mut self, to: &BTreeMap<String, (String, String)>) {
        for step in &mut self.doc.steps {
            if let Some((to_id, to_name)) = to.get(&step.id)
                && let StepKind::Shot(shot) = &mut step.kind
                && let ProfileChoice::Profile { id, name, .. } = &mut shot.profile
            {
                id.clone_from(to_id);
                name.clone_from(to_name);
            }
        }
    }

    /// Save made these the recipe's: `shot`, which were this cup's one-offs
    /// on that Shot step, and what `steam` were set to. They move under the
    /// one-offs, so this cup runs the same.
    pub fn values_saved(&mut self, shot: Option<(String, SavedShot)>, steam: &[SavedSteam]) {
        let mut before = BeforeSave::default();
        for (step, run) in self.doc.steps.iter().zip(&mut self.steps) {
            if let Some((_, saved)) = shot.as_ref().filter(|(id, _)| *id == step.id) {
                before.shot = Some((step.id.clone(), run.saved_shot));
                let under = run.saved_shot.unwrap_or_default();
                run.saved_shot = Some(SavedShot {
                    changes: saved.changes.over(&under.changes),
                    dose_seq: saved
                        .changes
                        .dose
                        .map_or(under.dose_seq, |_| saved.dose_seq),
                });
            }
            if let Some(s) = steam.iter().find(|s| s.step_id == step.id)
                && run.steam_input.set_to() == Some(s.set)
            {
                before
                    .steam
                    .push((step.id.clone(), run.steam_input.clone()));
                run.steam_input.saved();
            }
        }
        self.before_save = Some(before);
    }

    /// That Save was undone. A Steam step's value is the person's own again
    /// if nothing was set and no steam began since. The Shot step's is with
    /// `shot`, the caller's word for the same; its one-offs are the caller's
    /// to put back. What isn't stays under the one-offs, and this cup runs on
    /// as it is.
    pub fn values_unsaved(&mut self, shot: bool) {
        let Some(before) = self.before_save.take() else {
            return;
        };
        for i in 0..self.steps.len() {
            let id = &self.doc.steps[i].id;
            let steaming = self.flowing_on(i) || !self.is_open(i);
            let run = &mut self.steps[i];
            if let Some((_, was)) = before.shot.as_ref().filter(|(s, _)| shot && s == id) {
                run.saved_shot = *was;
            }
            if let Some((_, was)) = before.steam.iter().find(|(s, _)| s == id)
                && !steaming
            {
                run.steam_input.save_undone(was);
            }
        }
    }

    /// What the person set each Steam step to for this cup, by step id.
    pub fn steam_set(&self) -> impl Iterator<Item = (&str, SteamSetTo)> {
        (self.doc.steps.iter().zip(&self.steps))
            .filter_map(|(step, run)| Some((step.id.as_str(), run.steam_input.set_to()?)))
    }

    /// [`steam_set`](Self::steam_set), of the steps still to do.
    pub fn steam_open(&self) -> impl Iterator<Item = (&str, SteamSetTo)> {
        let open = |i: &usize| self.is_open(*i) && !self.flowing_on(*i);
        (0..self.steps.len()).filter(open).filter_map(|i| {
            let set = self.steps[i].steam_input.set_to()?;
            Some((self.doc.steps[i].id.as_str(), set))
        })
    }

    /// The cup that is Done, at wall time `now_ms` (0 = not known): past its
    /// card's fade, until the next cup starts, another recipe or profile is
    /// picked, or it is saved, and for [`DONE_CUP_MS`] at most. A restart
    /// keeps it only while the card shows. `None` for a recipe with no Shot
    /// step or several.
    #[must_use]
    pub fn done_cup(&self, now_ms: u64) -> Option<&DoneCup> {
        (self.done_cup.as_deref()).filter(|cup| !cup.saved && now_ms < cup.until_ms)
    }

    /// Another recipe or profile was picked: the cup that is Done has no Save.
    pub fn forget_done_cup(&mut self) {
        self.done_cup = None;
    }

    /// The recipe was saved from Brew, or that was undone.
    pub fn done_cup_saved(&mut self, saved: bool) {
        if let Some(cup) = &mut self.done_cup {
            cup.saved = saved;
        }
    }

    fn fade_done(&mut self) {
        self.done = None;
        self.done_fades_mono = None;
    }

    fn clear_done(&mut self) {
        self.fade_done();
        self.done_cup = None;
    }

    /// The Done card's Save, or its Undo, stored the recipe as `next`: the
    /// next cup, armed and not begun, is of that one. Whether it is: not once
    /// it began, or with other steps.
    pub fn take_recipe(
        &mut self,
        next: &RecipeDoc,
        shot_profiles: &BTreeMap<String, CremaProfile>,
    ) -> bool {
        let ids =
            |doc: &RecipeDoc| -> Vec<String> { doc.steps.iter().map(|s| s.id.clone()).collect() };
        if !matches!(self.phase, RunPhase::Armed | RunPhase::Parked)
            || next.id != self.doc.id
            || ids(next) != ids(&self.doc)
        {
            return false;
        }
        self.doc = next.clone();
        self.saved = None;
        self.taken_profiles = Some(shot_profiles.clone());
        self.resolve();
        true
    }

    /// Whether every one of the Steam steps `ids` can still be set.
    pub fn steam_takes<'a>(&self, mut ids: impl Iterator<Item = &'a str>) -> bool {
        ids.all(|id| {
            let i = self.doc.steps.iter().position(|s| s.id == id);
            i.is_some_and(|i| self.is_open(i) && !self.flowing_on(i))
        })
    }

    /// The Steam steps set for the cup of a run that another pick left before
    /// it began: the pick ends them, unless it is this recipe again.
    pub fn take_left_steam(&mut self) -> Vec<SavedSteam> {
        if !std::mem::take(&mut self.steam_left) {
            return Vec::new();
        }
        self.saved_steam()
    }

    /// Those, still to be ended or armed again.
    #[must_use]
    pub fn left_steam(&self) -> Vec<SavedSteam> {
        if self.steam_left {
            self.saved_steam()
        } else {
            Vec::new()
        }
    }

    /// That end was undone: the next arm of the recipe takes `steam` again.
    pub fn leave_steam(&mut self, steam: &[SavedSteam]) {
        self.steam_left = self.disarmed();
        for (step, run) in self.doc.steps.iter().zip(&mut self.steps) {
            if let Some(was) = steam.iter().find(|s| s.step_id == step.id)
                && run.steam_input.set_to() != Some(was.set)
            {
                run.steam_input.person_sets(Some(was.set), None);
            }
        }
    }

    /// `doc` is picked and not armed: a run of it left before it began, whose
    /// Steam step `step_id` is set to `to` for the next arm, as after the
    /// Undo of a pick. What waits in `old`, the run before it, stays. Milk that
    /// stands on the scale now, `standing_g`, is older than `to`.
    ///
    /// # Errors
    /// As [`set_steam_step`](Self::set_steam_step).
    pub fn with_waiting_steam(
        doc: RecipeDoc,
        run_id: String,
        old: Option<&Self>,
        step_id: &str,
        to: Option<SteamSetTo>,
        standing_g: Option<f32>,
        now: RunNow,
    ) -> Result<Self, String> {
        let mut run = Self::arm(doc, RunArm::default(), run_id.clone(), now);
        if let Some(old) = old {
            run.keep_steam_inputs(old);
        }
        run.set_steam_step(&run_id, step_id, to, standing_g, now)?;
        if to.is_none()
            && let Some(i) = run.doc.steps.iter().position(|s| s.id == step_id)
        {
            // No weigh is kept here to go back to: the arm takes the jug's.
            run.steps[i].steam_input.scale_holds(None);
        }
        run.disarm();
        run.steam_left = true;
        Ok(run)
    }

    /// It ended before anything was made.
    #[must_use]
    pub fn disarmed(&self) -> bool {
        self.phase == RunPhase::Ended && self.started.is_none()
    }

    fn saved_steam(&self) -> Vec<SavedSteam> {
        self.steam_set()
            .map(|(id, set)| SavedSteam {
                step_id: id.to_owned(),
                set,
            })
            .collect()
    }

    /// Exact current positive shot owners. A result held across Back or
    /// Redo still owns its row until the new result replaces it. Once the
    /// run closes its record, not the active projection, owns those rows.
    #[must_use]
    pub fn open_projection(&self) -> Option<OpenRunProjection> {
        if !matches!(
            self.phase,
            RunPhase::Armed | RunPhase::Running | RunPhase::Paused
        ) {
            return None;
        }
        let shots = self
            .steps
            .iter()
            .enumerate()
            .filter_map(|(i, step)| {
                if self.flow_kind(i) == Some(MachineSession::Shot)
                    && (matches!(step.status, StepStatus::Done | StepStatus::Redone)
                        || step.held.is_some())
                {
                    Some(OwnedShot {
                        id: step.flow_id.clone()?,
                        link: self.run_ref(i),
                    })
                } else {
                    None
                }
            })
            .collect();
        Some(OpenRunProjection {
            run_id: self.run_id.clone(),
            shots,
        })
    }

    /// The Water step a hot-water flow would count for now (§3.9), with
    /// what it pours for this cup: the values the core's `recipe_overlay`
    /// puts on the DE1 for that step (§3.6). `None` once no Water step is
    /// pending: done, skipped, ended, parked, or a Shot or Steam step comes
    /// first.
    ///
    /// × the shot follows the shot before it as the cup scale weighed it,
    /// else the target it ran to. A step no shot ran for (skipped, or done in
    /// a run saved before targets were kept) has none: only then is
    /// `previews` read, as [`view`](Self::view) reads it. Its grams are
    /// `None` only with no shot before it, or no target anywhere.
    #[must_use]
    pub fn pending_water(
        &self,
        previews: impl FnOnce() -> BTreeMap<String, f32>,
    ) -> Option<PendingWater> {
        let i = self.match_flow(MachineSession::Water)?;
        let (step, resolved) = self.water_step(i, previews)?;
        Some(PendingWater {
            step_id: self.step_id(i),
            water_g: resolved.water_g,
            temp_c: step.temp_c,
        })
    }

    /// Water step `i`, resolved for this cup as [`Self::pending_water`] says.
    fn water_step(
        &self,
        i: usize,
        previews: impl FnOnce() -> BTreeMap<String, f32>,
    ) -> Option<(&WaterStep, ResolvedStep)> {
        let StepKind::Water(step) = &self.doc.steps[i].kind else {
            return None;
        };
        let cup = &self.arm.cup;
        let ran = self.doc.steps[..i]
            .iter()
            .rfind(|s| matches!(s.kind, StepKind::Shot(_)))
            .is_none_or(|s| cup.poured.contains_key(&s.id) || cup.shot_targets.contains_key(&s.id));
        let resolved = match step.amount.amount {
            WaterAmountKind::TimesShot(_) if !ran => {
                let mut with = self.resolved_with(&previews(), &BTreeMap::new());
                with.steps.swap_remove(i)
            }
            _ => self.resolved.steps[i].clone(),
        };
        Some((step, resolved))
    }

    /// The Steam step a steam flow would count for now (§3.9): the first
    /// one still to do, even before the shot. The core's `recipe_overlay`
    /// puts its values on the DE1 (§3.6). `None` once no Steam step is
    /// pending: done, skipped, ended or parked.
    #[must_use]
    pub fn pending_steam(&self) -> Option<PendingSteam> {
        let i = self.match_flow(MachineSession::Steam)?;
        let step = self.steam_step(i)?;
        Some(PendingSteam {
            run_id: self.run_id.clone(),
            step_id: self.step_id(i),
            milk_g: self.steam_milk_g(i, &step),
            input: self.steps[i].steam_input.clone(),
            steam_s: step.steam_s,
            steam_temp_c: step.steam_temp_c,
            finish_c: step.finish_or_default_c(),
            vessel_id: step.vessel_id.clone(),
            in_progress: self.in_progress(),
        })
    }

    /// The Steam step an arm of `doc` now would have pending: with the milk or
    /// time that waits in `left`, the run before it, and with `standing`, the
    /// milk on the scale, which counts unless it stood there already when the
    /// step was set.
    #[must_use]
    pub fn ready_steam(
        doc: RecipeDoc,
        left: Option<&Self>,
        standing: Option<SteamWeigh>,
        now: RunNow,
    ) -> Option<PendingSteam> {
        let mut run = Self::arm(doc, RunArm::default(), String::new(), now);
        if let Some(left) = left {
            run.keep_steam_inputs(left);
        }
        if let Some(milk) = standing
            && !run.pending_steam()?.input.stands(milk.milk_g)
        {
            run.steam_weighed(milk);
        }
        run.pending_steam()
    }

    /// The grams Steam step `i` asks for in this cup: the person's, else the
    /// recipe's; `None` for a step "for a time".
    fn steam_milk_g(&self, i: usize, step: &SteamStep) -> Option<f32> {
        step.milk_g
            .map(|planned| match self.steps[i].steam_input.set_to() {
                Some(SteamSetTo::MilkG(g)) => g,
                _ => planned,
            })
    }

    /// Set Steam step `step_id` for this cup, or take that off again (`None`,
    /// the card's ↺), with `standing_g` of milk on the scale. It changes
    /// neither the recipe nor what the run does next.
    ///
    /// # Errors
    /// The message a refusal shows: the run or the step moved on, the step is
    /// steaming, or the value isn't one the step takes. Nothing changes then.
    pub fn set_steam_step(
        &mut self,
        run_id: &str,
        step_id: &str,
        to: Option<SteamSetTo>,
        standing_g: Option<f32>,
        now: RunNow,
    ) -> Result<(), String> {
        let live = self.in_progress() || matches!(self.phase, RunPhase::Armed | RunPhase::Parked);
        let i = self.doc.steps.iter().position(|s| s.id == step_id);
        let Some(i) = i.filter(|&i| run_id == self.run_id && live && self.is_open(i)) else {
            return Err(MOVED_ON.to_owned());
        };
        let StepKind::Steam(step) = &self.doc.steps[i].kind else {
            return Err("That step isn't a Steam step".to_owned());
        };
        if self.flowing_on(i) {
            return Err(PickRefusal::Steam.message().to_owned());
        }
        let to = to.map(|to| to.held_to_bounds(step)).transpose()?;
        self.steps[i].steam_input.person_sets(to, standing_g);
        self.last_progress_mono = self.local(now).mono_ms;
        Ok(())
    }

    /// `weigh` is the pending Steam step's, newer than all before it. Like
    /// the ones below, it answers whether what is saved changed.
    pub fn steam_weighed(&mut self, weigh: SteamWeigh) -> bool {
        self.change_pending_steam(|input| input.weighed(weigh))
    }

    /// The person typed the machine's steam time over the pending step's.
    pub fn steam_machine_typed(&mut self) -> bool {
        self.change_pending_steam(SteamInput::machine_typed)
    }

    /// The pending step's weigh gave it a time: the seconds the person set
    /// before it are over for good.
    pub fn steam_weigh_timed(&mut self) -> bool {
        self.change_pending_steam(SteamInput::weigh_timed)
    }

    /// Each step keeps its own: the others' stay as they are.
    fn change_pending_steam(&mut self, change: impl FnOnce(&mut SteamInput)) -> bool {
        self.match_flow(MachineSession::Steam)
            .is_some_and(|i| self.steps[i].steam_input.change(change))
    }

    /// The scale holds `milk_g` of milk, or its jug was lifted off (`None`).
    pub fn steam_scale_holds(&mut self, milk_g: Option<f32>) -> bool {
        let mut saved = false;
        for s in &mut self.steps {
            saved |= s.steam_input.change(|input| input.scale_holds(milk_g));
        }
        // What waits for an arm is in no snapshot.
        saved && !self.steam_left
    }

    /// What the pending Steam step's steam runs to, as it begins: on a DE1
    /// set to `set_s` from `source`, for `weighed_g` of milk.
    #[must_use]
    pub fn steam_begins(
        &self,
        set_s: Option<f32>,
        source: Option<SteamTimeSource>,
        weighed_g: Option<f32>,
    ) -> Option<SteamRan> {
        let i = self.match_flow(MachineSession::Steam)?;
        let step = self.steam_step(i)?;
        Some(SteamRan {
            target_g: self.steam_milk_g(i, &step),
            weighed_g,
            set_s,
            source,
            milk: step.milk.clone(),
            finish_c: step.milk_g.map(|_| step.finish_or_default_c()),
            vessel_id: step.vessel_id.clone(),
        })
    }

    /// This cup goes on from `old`, the same recipe armed or parked and armed
    /// again: what the person set its Steam steps to stays, with the milk
    /// weighed since, on each step that still takes it.
    pub fn keep_steam_inputs(&mut self, old: &Self) {
        let armed = matches!(old.phase, RunPhase::Armed | RunPhase::Parked);
        if old.doc.id != self.doc.id || !(armed || old.steam_left) {
            return;
        }
        for (step, run) in self.doc.steps.iter().zip(&mut self.steps) {
            let was = old.doc.steps.iter().position(|s| s.id == step.id);
            if let StepKind::Steam(s) = &step.kind
                && let Some(kept) = was.and_then(|i| old.steps[i].steam_input.armed_again(s))
            {
                run.steam_input = kept;
            }
        }
    }

    /// The Shot step the next shot would count for (§3.9): the step whose
    /// profile and stop target the core prepares on the DE1 (§3.6). `None`
    /// once no Shot step is open, or the run is not armed or in progress.
    #[must_use]
    pub fn pending_shot(&self) -> Option<PendingShot> {
        let i = self.match_flow(MachineSession::Shot)?;
        let StepKind::Shot(step) = &self.doc.steps[i].kind else {
            return None;
        };
        Some(PendingShot {
            step_id: self.step_id(i),
            step: step.clone(),
        })
    }

    /// A shot of this run began, and its end is unknown: it runs, or the DE1
    /// was lost during it and its step waits for Mark done, Redo or Skip.
    #[must_use]
    pub fn shot_unsettled(&self) -> bool {
        self.shot_runs()
            || self.doc.steps.iter().zip(&self.steps).any(|(step, s)| {
                matches!(step.kind, StepKind::Shot(_)) && s.status == StepStatus::Unconfirmed
            })
    }

    fn shot_runs(&self) -> bool {
        (self.flow.as_ref()).is_some_and(|f| f.kind == MachineSession::Shot)
    }

    /// No shot of this run can have a history row: no shot is running, and
    /// no Shot step was ever done, Unconfirmed, held or redone. Only then is
    /// its group known to be empty without reading the history.
    #[must_use]
    pub fn no_shot_ran(&self) -> bool {
        !self.shot_runs()
            && self.doc.steps.iter().zip(&self.steps).all(|(step, s)| {
                !matches!(step.kind, StepKind::Shot(_))
                    || (matches!(
                        s.status,
                        StepStatus::Pending
                            | StepStatus::Current
                            | StepStatus::Skipped
                            | StepStatus::NotRun
                    ) && s.flow_id.is_none()
                        && s.held.is_none()
                        && !s.redo)
            })
    }

    /// The current step's index, once the run has started.
    #[must_use]
    pub fn current_index(&self) -> Option<usize> {
        matches!(self.phase, RunPhase::Running | RunPhase::Paused).then_some(self.current)
    }

    /// Step `i`'s status.
    #[must_use]
    pub fn step_status(&self, i: usize) -> Option<StepStatus> {
        self.steps.get(i).map(|step| step.status)
    }

    /// Where the run is while it is open: the current step, or before it
    /// starts the first step that runs here (the one Start begins).
    #[must_use]
    pub fn active_index(&self) -> Option<usize> {
        matches!(
            self.phase,
            RunPhase::Armed | RunPhase::Running | RunPhase::Paused
        )
        .then(|| self.cursor())
    }

    /// Session time, pauses excluded; 0 before the clock starts.
    #[must_use]
    pub fn elapsed_ms(&self, mono_ms: u64) -> u64 {
        self.elapsed_at(
            self.local(RunNow {
                mono_ms,
                wall_ms: 0,
            })
            .mono_ms,
        )
    }

    /// Session time at this run's monotonic `mono_ms`.
    fn elapsed_at(&self, mono_ms: u64) -> u64 {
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
        self.elapsed_at(mono_ms).saturating_sub(self.step_began())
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

    /// Whether the first pour starts the clock: only a recipe that begins
    /// with one. Any other first step waits for Start: the machine's above
    /// all, and one where a weight is a cup put down or another shot. Never
    /// on the dose scale, where the next cup's beans are weighed.
    fn starts_on_pour(&self) -> bool {
        self.arm.start_on_pour
            && recipe_weighs_on(&self.doc) == DeviceRole::CupScale
            && (self.doc.steps.get(self.first_runnable())).is_some_and(|s| {
                matches!(
                    s.kind.name(),
                    Some(StepKindName::Bloom | StepKindName::Pour)
                )
            })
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
        let now = self.local(now);
        if action.action == RunActionKind::Detach {
            return self.detach(action, now);
        }
        if action.action == RunActionKind::StartMachine {
            // A Start goes to the machine (`start_flow`); its flow moves
            // the run, as any press does.
            return vec![RunEvent::Refused {
                message: "Start it on the machine".to_owned(),
            }];
        }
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
                self.unpause(now.mono_ms);
                Vec::new()
            }
            RunActionKind::Next => self.advance(now, StepStatus::Done),
            RunActionKind::Skip => self.advance(now, StepStatus::Skipped),
            RunActionKind::Back => self.back(now, false),
            RunActionKind::Redo if self.unconfirmed(self.current) => {
                // The lost flow is replaced by the next one.
                let s = &mut self.steps[self.current];
                s.status = StepStatus::Current;
                s.redo = true;
                self.keep_shot_target(self.current, ShotRan::default());
                Vec::new()
            }
            RunActionKind::Redo => self.back(now, true),
            RunActionKind::MarkDone => self.advance(now, StepStatus::Done),
            RunActionKind::End => self.close(now, RunStatus::Partial, end_reason::ENDED),
            RunActionKind::Detach | RunActionKind::StartMachine => Vec::new(),
        }
    }

    /// The flow a Start on `action`'s step begins (§3.7): the step must be
    /// the current one (the first, while armed), a machine step its flow
    /// would count for (§3.9), with nothing flowing, in an armed or running
    /// run (a steam only in a running one). A compare-and-set like every
    /// action: a stale Start is refused and starts nothing.
    ///
    /// # Errors
    /// The message a refused Start shows.
    pub fn start_flow(&self, action: &RunAction) -> Result<MachineSession, String> {
        if action.action != RunActionKind::StartMachine {
            return Err("Not a Start".to_owned());
        }
        self.check(action)?;
        let i = self
            .doc
            .steps
            .iter()
            .position(|s| action.step_id.as_deref() == Some(s.id.as_str()))
            .ok_or("That step is not in this recipe")?;
        let kind = self
            .flow_kind(i)
            .ok_or("This step isn't one the machine runs")?;
        // The step the card shows, and the one its flow would count for.
        if i != self.cursor() || self.match_flow(kind) != Some(i) {
            return Err(MOVED_ON.to_owned());
        }
        // Steam has a tap of its own (the wand must be in the milk): never
        // the one that starts the recipe.
        if kind == MachineSession::Steam && self.phase == RunPhase::Armed {
            return Err("Start the recipe first, then the steam".to_owned());
        }
        Ok(kind)
    }

    fn unconfirmed(&self, i: usize) -> bool {
        self.in_progress() && self.steps[i].status == StepStatus::Unconfirmed
    }

    /// A machine flow is running for step `i`: its start claimed it, steam
    /// included, so Skip, Back, Redo and Mark done wait for its end.
    ///
    /// A steam claim whose end is missed (not yet applied, so it may be a
    /// purge) keeps that wait until the next flow start, a lost link, the
    /// DE1 sleeping while armed, End, or the 20-minute timeout (§3.10, #940).
    /// End stays offered throughout, so the run is never stuck.
    fn flowing_on(&self, i: usize) -> bool {
        self.flow.as_ref().is_some_and(|f| f.step == i)
    }

    /// "↺ Not part of this recipe" (§3.9): within the window, the offer's
    /// flow leaves the run. In a live run its step is to do again; a closed
    /// run's record is the core's to change.
    fn detach(&mut self, a: &RunAction, now: RunNow) -> Vec<RunEvent> {
        let refuse = |m: &str| {
            vec![RunEvent::Refused {
                message: m.to_owned(),
            }]
        };
        let Some(d) = &self.detach else {
            return refuse("Nothing to take out of the recipe");
        };
        if a.run_id != d.offer.run_id || a.step_id.as_deref() != Some(d.offer.step_id.as_str()) {
            return refuse(MOVED_ON);
        }
        if now.mono_ms >= d.until_mono {
            self.detach = None;
            return refuse("Too late to take that out of the recipe");
        }
        let Some(d) = self.detach.take() else {
            return Vec::new();
        };
        let live = d.offer.run_id == self.run_id && self.in_progress();
        if !live
            && let Some(cup) = &mut self.done_cup
            && one_shot_step(&cup.doc).is_some_and(|s| s.id == d.offer.step_id)
        {
            // The shot is no part of the cup that is Done.
            cup.shot = None;
        }
        if live && let Some(j) = self.doc.steps.iter().position(|s| s.id == d.offer.step_id) {
            self.clear_result(j);
            let s = &mut self.steps[j];
            s.redo = false;
            s.held = None;
            if s.status == StepStatus::Done {
                s.status = StepStatus::Pending;
                s.began_ms = None;
                s.ended_ms = None;
            }
        }
        vec![RunEvent::Detached {
            run_id: d.offer.run_id,
            step_id: d.offer.step_id,
            flow_id: d.flow_id,
            closed: !live,
        }]
    }

    /// Clears what step `i`'s flow recorded, and the shot it poured for this
    /// cup's × shot targets.
    fn clear_result(&mut self, i: usize) {
        let s = &mut self.steps[i];
        s.reached_g = None;
        s.flow_id = None;
        s.previous_profile = false;
        s.ran_s = None;
        s.weighed_g = None;
        s.finish_measured_c = None;
        s.steam_ran = None;
        s.asked_g = None;
        self.arm.cup.poured.remove(&self.step_id(i));
        self.keep_shot_target(i, ShotRan::default());
    }

    /// The run or the step `a` was made on isn't the one it would land on now:
    /// another run, a run that has closed, or a step since left. Redo may
    /// name the step before instead (its own check says which).
    #[must_use]
    pub fn moved_on(&self, a: &RunAction) -> bool {
        a.run_id != self.run_id
            || !(self.in_progress() || matches!(self.phase, RunPhase::Armed | RunPhase::Parked))
            || self.in_progress()
                && !matches!(
                    a.action,
                    RunActionKind::Redo | RunActionKind::Detach | RunActionKind::StartMachine
                )
                && a.step_id
                    .as_deref()
                    .is_some_and(|id| id != self.doc.steps[self.current].id)
    }

    fn check(&self, a: &RunAction) -> Result<(), String> {
        if self.moved_on(a) {
            return Err(MOVED_ON.to_owned());
        }
        let refuse = |m: &str| Err(m.to_owned());
        match a.action {
            RunActionKind::Start => match self.phase {
                RunPhase::Armed => Ok(()),
                RunPhase::Parked => refuse("The DE1 slept \u{b7} Arm the recipe again"),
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
            RunActionKind::Next
            | RunActionKind::Skip
            | RunActionKind::Back
            | RunActionKind::MarkDone => {
                self.check_step(a, self.current)?;
                if self.flowing_on(self.current) {
                    return refuse("The machine is running this step");
                }
                match a.action {
                    RunActionKind::MarkDone if !self.unconfirmed(self.current) => {
                        refuse("Only a step the DE1 lost can be marked done")
                    }
                    RunActionKind::Next if self.unconfirmed(self.current) => {
                        refuse("Lost the DE1 here \u{b7} Mark done, Redo or Skip")
                    }
                    RunActionKind::Next if !self.is_hand(self.current) => {
                        Err(self.machine_step_next())
                    }
                    RunActionKind::Back if self.prev_runnable(self.current).is_none() => {
                        refuse("This is the first step")
                    }
                    _ => Ok(()),
                }
            }
            RunActionKind::Redo if self.unconfirmed(self.current) => {
                self.check_step(a, self.current)
            }
            RunActionKind::Redo => {
                if self.flowing_on(self.current) {
                    self.check_step(a, self.current)?;
                    return refuse("The machine is running this step");
                }
                let Some(prev) = self.prev_runnable(self.current) else {
                    return refuse("Nothing to redo");
                };
                self.check_step(a, prev)?;
                match self.steps[prev].status {
                    StepStatus::Done => Ok(()),
                    _ => refuse("Only a done step can be redone"),
                }
            }
            RunActionKind::Detach => Ok(()),
            RunActionKind::StartMachine => match self.phase {
                RunPhase::Armed | RunPhase::Running if self.flow.is_some() => {
                    refuse("The machine is already running a step")
                }
                RunPhase::Armed | RunPhase::Running => Ok(()),
                RunPhase::Paused => refuse("It's paused \u{b7} Resume first"),
                RunPhase::Parked => refuse("The DE1 slept \u{b7} Arm the recipe again"),
                _ => refuse("Nothing to start"),
            },
        }
    }

    /// Why a Next on the pending machine step that is current is refused
    /// (§3.11): it ends with its own flow, so a stray press never skips it.
    fn machine_step_next(&self) -> String {
        let button = match self.doc.steps[self.current].kind {
            StepKind::Shot(_) => Some(MachineState::Espresso),
            StepKind::Steam(_) => Some(MachineState::Steam),
            StepKind::Water(_) => Some(MachineState::HotWater),
            StepKind::Manual(_) | StepKind::Unknown(_) => None,
        }
        .and_then(group_head_button);
        button.map_or_else(
            || "This step ends with the machine \u{b7} Skip it on screen".to_owned(),
            |button| format!("Press {button} on the machine, or Skip on screen"),
        )
    }

    /// A Next on the current step, and why the run refuses it now, if it
    /// does: for a press that names no step, as the scale's (§3.11).
    #[must_use]
    pub fn next_here(&self) -> (RunAction, Option<String>) {
        let action = RunAction {
            run_id: self.run_id().to_owned(),
            step_id: self.doc.steps.get(self.current).map(|s| s.id.clone()),
            action: RunActionKind::Next,
        };
        let refusal = self.check(&action).err();
        (action, refusal)
    }

    fn check_step(&self, a: &RunAction, i: usize) -> Result<(), String> {
        if self.phase == RunPhase::Paused {
            return Err("It's paused \u{b7} Resume first".to_owned());
        }
        if self.phase != RunPhase::Running {
            return Err("Nothing has started".to_owned());
        }
        if a.step_id.as_deref() != Some(self.doc.steps[i].id.as_str()) {
            return Err(MOVED_ON.to_owned());
        }
        Ok(())
    }

    fn start(&mut self, now: RunNow) -> Vec<RunEvent> {
        self.started = Some(now);
        self.phase = RunPhase::Running;
        self.clear_done();
        let mut events = vec![RunEvent::Started];
        events.extend(self.enter_next(now));
        events
    }

    fn pause(&mut self, mono_ms: u64) {
        self.phase = RunPhase::Paused;
        self.paused_since = Some(mono_ms);
    }

    fn unpause(&mut self, mono_ms: u64) {
        if let Some(since) = self.paused_since.take() {
            self.paused_accum += mono_ms.saturating_sub(since);
        }
        self.phase = RunPhase::Running;
    }

    /// A step still to do: pending, current or Unconfirmed, and one that
    /// runs here.
    fn is_open(&self, i: usize) -> bool {
        self.end_of(i).rule != EndRule::Skipped
            && matches!(
                self.steps[i].status,
                StepStatus::Pending | StepStatus::Current | StepStatus::Unconfirmed
            )
    }

    /// Make the first step still to do current, marking any step before it
    /// that never runs here (an Unknown machine or device step) skipped. A
    /// step a flow took out of order (§3.9) or a detached one comes back
    /// here. With none left, the run is done.
    fn enter_next(&mut self, now: RunNow) -> Vec<RunEvent> {
        let mut next = None;
        for i in 0..self.steps.len() {
            if self.end_of(i).rule == EndRule::Skipped {
                if self.steps[i].status == StepStatus::Pending {
                    self.steps[i].status = StepStatus::Skipped;
                }
            } else if self.is_open(i) {
                next = Some(i);
                break;
            }
        }
        match next {
            Some(i) => self.enter(i, now),
            None => self.close(now, RunStatus::Complete, end_reason::DONE),
        }
    }

    /// Make step `i` current. An Unconfirmed step stays Unconfirmed.
    fn enter(&mut self, i: usize, now: RunNow) -> Vec<RunEvent> {
        let at = self.elapsed_at(now.mono_ms);
        self.current = i;
        self.approach_cued = false;
        self.boundary_cued = false;
        self.target_met = false;
        self.reached_high = None;
        let baseline = self.watched(i).and_then(|(_, on)| self.weight_on(on));
        let s = &mut self.steps[i];
        if s.status != StepStatus::Unconfirmed {
            s.status = StepStatus::Current;
        }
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
        let at = self.elapsed_at(now.mono_ms);
        let reached = self.reached(self.current);
        let s = &mut self.steps[self.current];
        s.status = status;
        s.ended_ms = Some(at);
        if let Some(h) = s.held.take() {
            if status == StepStatus::Skipped {
                // Skip the repeat, not the result of the earlier flow or step.
                s.status = StepStatus::Done;
                s.began_ms = h.began_ms;
                s.ended_ms = h.ended_ms;
            } else if status == StepStatus::Done {
                s.redo |= h.redo;
            }
        }
        if status == StepStatus::Done {
            s.reached_g = reached.or(s.reached_g);
        }
        self.enter_next(now)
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
    /// back to pending. The previous step's result stands until its next
    /// result replaces it (a run closed first records it done). A Back
    /// doesn't end it again on a weight it already reached; after a Redo the
    /// next weight over the target does, and the next result marks it
    /// Redone. The previous shot's measured yield still feeds × shot Water
    /// steps until a new result replaces it.
    fn back(&mut self, now: RunNow, redo: bool) -> Vec<RunEvent> {
        let Some(prev) = self.prev_runnable(self.current) else {
            return Vec::new();
        };
        let cur = &mut self.steps[self.current];
        if cur.status != StepStatus::Unconfirmed {
            cur.status = StepStatus::Pending;
        }
        cur.began_ms = None;
        cur.ended_ms = None;
        let p = &mut self.steps[prev];
        if p.status == StepStatus::Done {
            p.held = Some(Held {
                began_ms: p.began_ms,
                ended_ms: p.ended_ms,
                redo,
            });
        }
        let kept = p.reached_g;
        let events = self.enter(prev, now);
        if !redo {
            self.target_met = kept.is_some();
        }
        events
    }

    // ── Inputs ──

    /// Feed one scale reading.
    pub fn reading(&mut self, r: &RunReading, now: RunNow) -> Vec<RunEvent> {
        let now = self.local(now);
        match self.weights.iter_mut().find(|(role, _)| *role == r.role) {
            Some(slot) => slot.1 = r.weight_g,
            None => self.weights.push((r.role, r.weight_g)),
        }
        // The scale the run weighs on: the cup scale, or the dose scale.
        let ours = r.role == recipe_weighs_on(&self.doc);
        let mut events = Vec::new();
        match self.phase {
            RunPhase::Armed if self.starts_on_pour() && ours => {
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
                if ours {
                    self.final_weight = Some(r.weight_g);
                }
                if ours && let Some(sample) = self.record(now.mono_ms, r.weight_g, r.flow_g_s) {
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
                if ours {
                    self.final_weight = Some(r.weight_g);
                }
            }
        }
        events
    }

    /// A new high on the current step's reached weight, on the scale it is
    /// weighed on, is progress.
    /// Once the target is met, weight is no longer progress (#940): a pour
    /// that holds for a tap after its target, on a scale drifting up, would
    /// otherwise never time out.
    fn note_weight_progress(&mut self, role: DeviceRole, now: RunNow) {
        let i = self.current;
        if self.target_met || !self.watched(i).is_some_and(|(_, on)| on == role) {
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
        let now = self.local(now);
        self.tick_at(now, end_reason::TIMED_OUT)
    }

    /// Nothing has moved this run for [`RUN_TIMEOUT_MS`]: its next tick
    /// closes it. The tick is the runner's, so what a run holds on the
    /// machine (the steam heater) asks this and never outlasts it.
    #[must_use]
    pub fn timeout_due(&self, now: RunNow) -> bool {
        self.timeout_due_at(self.local(now))
    }

    fn timeout_due_at(&self, now: RunNow) -> bool {
        self.in_progress() && now.mono_ms >= self.progress_mono() + RUN_TIMEOUT_MS
    }

    fn tick_at(&mut self, now: RunNow, timeout: &str) -> Vec<RunEvent> {
        if self.done_fades_mono.is_some_and(|at| now.mono_ms >= at) {
            self.fade_done();
        }
        if self
            .detach
            .as_ref()
            .is_some_and(|d| now.mono_ms >= d.until_mono)
        {
            self.detach = None;
        }
        // A timer end that is already due comes first, stamped as progress at
        // the time it ended, so a late tick never turns it into a timeout.
        let mut events = self.timer_tick(now);
        if self.timeout_due_at(now) {
            events.extend(self.close(now, RunStatus::Partial, timeout));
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
        let elapsed = self.elapsed_at(mono_ms);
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

    // ── Machine flows (§3.9) ──

    /// The machine flow step `i` ends with.
    fn flow_kind(&self, i: usize) -> Option<MachineSession> {
        match self.end_of(i).rule {
            EndRule::MachineSession { session, .. } => Some(session),
            _ => None,
        }
    }

    /// Where the run is: the current step, or before it starts the first
    /// step that runs here.
    fn cursor(&self) -> usize {
        if self.phase == RunPhase::Armed {
            self.first_runnable()
        } else {
            self.current
        }
    }

    /// The step a flow of `kind` counts for (§3.9):
    /// - a shot: the next Shot step still to do, in order;
    /// - steam: the first Steam step still to do, even before the shot;
    /// - water: the current step, or the next machine step after only hand
    ///   steps, when it is a Water step.
    fn match_flow(&self, kind: MachineSession) -> Option<usize> {
        if !matches!(
            self.phase,
            RunPhase::Armed | RunPhase::Running | RunPhase::Paused
        ) {
            return None;
        }
        match kind {
            MachineSession::Shot | MachineSession::Steam => {
                (0..self.steps.len()).find(|&i| self.is_open(i) && self.flow_kind(i) == Some(kind))
            }
            MachineSession::Water => {
                for i in self.cursor()..self.steps.len() {
                    if !self.is_open(i) || self.is_hand(i) {
                        continue;
                    }
                    return (self.flow_kind(i) == Some(MachineSession::Water)).then_some(i);
                }
                None
            }
        }
    }

    /// A step of this run holds flow `id`.
    fn holds_flow(&self, id: &str) -> bool {
        self.steps.iter().any(|s| s.flow_id.as_deref() == Some(id))
    }

    /// The first Unconfirmed step a flow of `kind` would settle.
    fn unconfirmed_of(&self, kind: MachineSession) -> Option<usize> {
        if !self.in_progress() {
            return None;
        }
        (0..self.steps.len()).find(|&i| {
            self.steps[i].status == StepStatus::Unconfirmed && self.flow_kind(i) == Some(kind)
        })
    }

    fn run_ref(&self, i: usize) -> RunRef {
        RunRef {
            run_id: self.run_id.clone(),
            step_id: self.step_id(i),
            step_no: u32::try_from(i + 1).unwrap_or(u32::MAX),
            step_count: u32::try_from(self.steps.len()).unwrap_or(u32::MAX),
        }
    }

    /// A machine flow started (the core's own start event, whoever pressed):
    /// it claims the step it counts for and returns the `RunRef` the core
    /// stamps on its row. A shot or water press moves the run there now,
    /// starting an armed run and completing the hand steps before it (§2.6);
    /// steam waits for its end, since a purge under 5 s counts for nothing.
    /// `None`: it isn't part of this recipe.
    pub fn flow_started(
        &mut self,
        kind: MachineSession,
        now: RunNow,
    ) -> (Option<RunRef>, Vec<RunEvent>) {
        let (claim, events) = self.flow_started_claim(kind, now);
        (claim.map(|c| c.run_ref), events)
    }

    /// The same actual start, with its generation-tagged claim. Retain this
    /// identity beside the app's capture until that physical flow completes.
    pub fn flow_started_claim(
        &mut self,
        kind: MachineSession,
        now: RunNow,
    ) -> (Option<FlowClaim>, Vec<RunEvent>) {
        let now = self.local(now);
        // One still running had its end missed: as if the link was lost.
        self.lose_flow();
        let Some(j) = self.match_flow(kind) else {
            return (None, Vec::new());
        };
        let Some(claim_no) = self.next_flow_claim.checked_add(1) else {
            return (None, Vec::new());
        };
        self.next_flow_claim = claim_no;
        let applied = kind != MachineSession::Steam;
        let events = if applied {
            self.take_step(j, now)
        } else {
            Vec::new()
        };
        self.flow = Some(RunningFlow {
            kind,
            step: j,
            applied,
            claim_no,
            started_ms: now.wall_ms,
            ran: ShotRan::default(),
        });
        (
            Some(FlowClaim {
                run_ref: self.run_ref(j),
                claim_no,
                started_ms: now.wall_ms,
            }),
            events,
        )
    }

    fn owns_claim(&self, claim: &FlowClaim, kind: MachineSession) -> bool {
        self.flow.as_ref().is_some_and(|f| {
            f.kind == kind
                && f.claim_no == claim.claim_no
                && f.started_ms == claim.started_ms
                && self.run_ref(f.step) == claim.run_ref
        })
    }

    /// Finish only the physical start this caller retained. A stale end
    /// cannot consume a newer claim, even on a retry of the same step.
    /// The row's actual id is still supplied at completion.
    pub fn flow_ended_claimed(
        &mut self,
        claim: &FlowClaim,
        flow: &FlowEnd,
        now: RunNow,
    ) -> Vec<RunEvent> {
        if flow.id.is_empty()
            || flow.started_ms != claim.started_ms
            || !self.owns_claim(claim, flow.kind)
        {
            return Vec::new();
        }
        self.flow_ended(flow, now)
    }

    /// A claimed physical flow has no readable completion/capture.
    /// Clear exactly that start and mark its step Unconfirmed; never
    /// fabricate a successful row for a missing capture.
    pub fn flow_lost_claimed(&mut self, claim: &FlowClaim, kind: MachineSession) {
        if self.owns_claim(claim, kind) {
            self.lose_flow();
        }
    }

    /// Moves the run to step `j` for its flow: an armed run starts, a paused
    /// one resumes, and the hand steps from where the run was up to `j` are
    /// done. A machine step in between stays to do.
    fn take_step(&mut self, j: usize, now: RunNow) -> Vec<RunEvent> {
        self.last_progress_mono = now.mono_ms;
        let mut events = Vec::new();
        let from = self.cursor();
        match self.phase {
            RunPhase::Armed => {
                self.started = Some(now);
                self.phase = RunPhase::Running;
                self.clear_done();
                events.push(RunEvent::Started);
            }
            RunPhase::Paused => self.unpause(now.mono_ms),
            _ => {}
        }
        let at = self.elapsed_at(now.mono_ms);
        for i in from..j {
            if self.end_of(i).rule == EndRule::Skipped {
                if self.steps[i].status == StepStatus::Pending {
                    self.steps[i].status = StepStatus::Skipped;
                }
            } else if self.is_hand(i) && self.is_open(i) {
                let reached = (self.steps[i].status == StepStatus::Current)
                    .then(|| self.reached(i))
                    .flatten();
                let s = &mut self.steps[i];
                s.status = StepStatus::Done;
                s.ended_ms = Some(at);
                s.reached_g = reached.or(s.reached_g);
            }
        }
        if from != j && self.steps[from].status == StepStatus::Current {
            // A machine step the flow passed over, or a step after it (taken
            // out of order): to do again.
            let s = &mut self.steps[from];
            s.status = StepStatus::Pending;
            s.began_ms = None;
        }
        events.extend(self.enter(j, now));
        if self.steps[j].status == StepStatus::Unconfirmed {
            // A new flow on a step the DE1 lost replaces what was lost.
            self.steps[j].status = StepStatus::Current;
        }
        events
    }

    /// A machine flow ended. It counts for the step its start claimed. When
    /// its start wasn't claimed (the last-shot record after a reconnect, a
    /// group-head shot while Crema was closed), it counts only if it started
    /// after this run was armed: for an Unconfirmed step of its kind first,
    /// else the step it matches now. A flow a step already holds never
    /// counts again. A shot counts when kept, steam from 5 s, water always.
    /// A discarded shot leaves its step to do.
    pub fn flow_ended(&mut self, flow: &FlowEnd, now: RunNow) -> Vec<RunEvent> {
        let now = self.local(now);
        if self.holds_flow(&flow.id) {
            return Vec::new();
        }
        let claimed = match &self.flow {
            Some(f) if f.kind == flow.kind => self.flow.take(),
            _ => None,
        };
        let applied = claimed.as_ref().is_some_and(|f| f.applied);
        let ran = (claimed.as_ref()).map_or_else(ShotRan::default, |f| f.ran.clone());
        let j = match claimed {
            Some(f) => f.step,
            None if flow.started_ms == 0 || flow.started_ms < self.armed_at.wall_ms => {
                return Vec::new();
            }
            None => match self
                .unconfirmed_of(flow.kind)
                .or_else(|| self.match_flow(flow.kind))
            {
                Some(j) => j,
                None => return Vec::new(),
            },
        };
        if !self.is_open(j) {
            // Defensive: a claimed step can't close while its flow runs
            // (actions on it wait, End takes the claim).
            return Vec::new();
        }
        let counts = match flow.kind {
            MachineSession::Shot => flow.kept,
            MachineSession::Steam => {
                let min_s = match self.end_of(j).rule {
                    EndRule::MachineSession { min_s, .. } => min_s.unwrap_or(0),
                    _ => 0,
                };
                #[allow(clippy::cast_precision_loss)] // seconds
                let min = min_s as f32;
                flow.ran_s.is_some_and(|s| s >= min)
            }
            MachineSession::Water => true,
        };
        if !counts {
            if flow.kind == MachineSession::Shot {
                self.discarded.retain(|d| d.flow.id != flow.id);
                self.discarded.push(DiscardedShot {
                    flow: flow.clone(),
                    ran,
                });
            }
            return Vec::new();
        }
        let mut events = Vec::new();
        if !applied {
            events.extend(self.take_step(j, now));
        }
        events.extend(self.count_flow(j, flow, ran, now));
        events
    }

    /// Records `flow` on step `j` (the current step) and moves on. A shot ran
    /// `ran`.
    fn count_flow(&mut self, j: usize, flow: &FlowEnd, ran: ShotRan, now: RunNow) -> Vec<RunEvent> {
        let at = self.elapsed_at(now.mono_ms);
        let shot = flow.kind == MachineSession::Shot;
        let s = &mut self.steps[j];
        s.redo |= s.flow_id.is_some();
        s.status = StepStatus::Done;
        s.began_ms = s.began_ms.or(Some(at));
        s.ended_ms = Some(at);
        s.flow_id = Some(flow.id.clone());
        s.previous_profile = shot && flow.previous_profile;
        s.ran_s = flow.ran_s;
        s.weighed_g = flow.weighed_g;
        s.finish_measured_c = flow.finish_measured_c;
        s.steam_ran.clone_from(&flow.steam_ran);
        s.held = None;
        self.last_progress_mono = now.mono_ms;
        // A counted flow is no Undo target any more, even once its hold
        // ends (Detach, a Redo, a lost link): the discard's Undo must not
        // count it a second time (#940).
        self.discarded.retain(|d| d.flow.id != flow.id);
        if shot {
            let id = self.step_id(j);
            if let Some(g) = flow.weighed_g {
                self.arm.cup.poured.insert(id, g);
            } else {
                // A replacement without a measurement falls back to its target.
                self.arm.cup.poured.remove(&id);
            }
            self.keep_shot_target(j, ran);
        }
        self.detach = Some(Detach {
            offer: DetachOffer {
                run_id: self.run_id.clone(),
                step_id: self.step_id(j),
                until_ms: now.wall_ms + DETACH_WINDOW_MS,
            },
            until_mono: now.mono_ms + DETACH_WINDOW_MS,
            flow_id: Some(flow.id.clone()),
        });
        let mut events = vec![RunEvent::FlowCounted {
            flow_id: flow.id.clone(),
            run_ref: self.run_ref(j),
        }];
        events.extend(self.enter_next(now));
        events
    }

    /// A shot discarded behind an Undo was kept after all (the Undo): the
    /// run matches it again (§3.9), to the next Shot step still to do. Its
    /// `FlowCounted` carries the `RunRef` its row needs now.
    pub fn shot_kept(&mut self, shot_id: &str, now: RunNow) -> Vec<RunEvent> {
        let now = self.local(now);
        let Some(pos) = self.discarded.iter().position(|d| d.flow.id == shot_id) else {
            return Vec::new();
        };
        if self.holds_flow(shot_id) {
            // Counted since (its record came in kept): nothing to keep.
            self.discarded.remove(pos);
            return Vec::new();
        }
        if self.flow.is_some() {
            // Not while another flow is running.
            return Vec::new();
        }
        let Some(j) = self.match_flow(MachineSession::Shot) else {
            return Vec::new();
        };
        let DiscardedShot { mut flow, ran } = self.discarded.remove(pos);
        flow.kept = true;
        let mut events = self.take_step(j, now);
        events.extend(self.count_flow(j, &flow, ran, now));
        events
    }

    /// The link to the DE1 was lost (§3.9): the step a running flow was
    /// for is Unconfirmed, for the person or the flow's record to settle.
    pub fn link_lost(&mut self) -> Vec<RunEvent> {
        self.lose_flow();
        Vec::new()
    }

    fn lose_flow(&mut self) {
        let Some(f) = self.flow.take() else {
            return;
        };
        // Steam that never moved the run may have been a purge: it is
        // forgotten.
        if f.applied && self.in_progress() && self.is_open(f.step) {
            self.unconfirm(&f);
        }
    }

    /// `flow` was lost: its step is Unconfirmed, with nothing recorded but
    /// the target a shot ran to, for when it is marked done. A
    /// result it held from before a Redo or Back was being replaced, so the
    /// record never pairs the old flow with this one's loss.
    fn unconfirm(&mut self, flow: &RunningFlow) {
        let asked_g = self.steps[flow.step].asked_g;
        self.clear_result(flow.step);
        self.keep_shot_target(flow.step, flow.ran.clone());
        let s = &mut self.steps[flow.step];
        s.asked_g = asked_g;
        s.held = None;
        s.status = StepStatus::Unconfirmed;
    }

    // ── Parking, snapshot and resume (§3.12, §3.14) ──

    /// The DE1 went to sleep. An armed recipe that needs it parks, so no
    /// later flow counts for it; nothing else ends (O3).
    pub fn de1_slept(&mut self) -> Vec<RunEvent> {
        if self.phase == RunPhase::Armed && self.needs_de1 {
            self.phase = RunPhase::Parked;
            self.flow = None;
            vec![RunEvent::Parked]
        } else {
            Vec::new()
        }
    }

    /// Leave an armed run for another pick (X69). Nothing was made, so it
    /// ends with no close: no record, no History row and no debit. Whether
    /// it did: a run in any other phase is left as it is.
    pub fn disarm(&mut self) -> bool {
        if self.phase != RunPhase::Armed {
            return false;
        }
        self.phase = RunPhase::Ended;
        self.end_reason = Some(end_reason::ENDED.to_owned());
        self.flow = None;
        // Its cup ends with the pick, for one Undo.
        self.steam_left = one_shot_step(&self.doc).is_some();
        true
    }

    /// The run as JSON for the session blob (§3.14), written on every
    /// discrete change: no weight series, and its times on its own clock
    /// with when it was written on both.
    #[must_use]
    pub fn snapshot(&self, now: RunNow) -> Value {
        let local = self.local(now);
        serde_json::to_value(SnapshotOut {
            v: SNAPSHOT_V,
            saved_mono_ms: local.mono_ms,
            saved_wall_ms: now.wall_ms,
            run: self,
        })
        .unwrap_or(Value::Null)
    }

    /// The run back from [`Self::snapshot`] after a reload or a restart.
    ///
    /// The caller's monotonic clock may have restarted at 0 (web reload,
    /// Android reboot), so every deadline moves on by the wall-clock gap:
    /// a running clock counts the gap, a paused one doesn't. Then the stale
    /// bounds: a flow that was running is Unconfirmed (the link went with
    /// the process); a step timer that ended in the gap ends now, with no
    /// cue; 20 minutes with no progress ends the run as Partial, "timed out
    /// while Crema was closed"; an armed recipe that needs the DE1 parks if
    /// the DE1 slept. Nothing here starts a run or asks the machine for
    /// anything.
    ///
    /// # Errors
    /// The snapshot isn't one this build wrote: the caller drops the run.
    pub fn resume(
        snapshot: Value,
        now: RunNow,
        facts: ResumeFacts,
    ) -> Result<(Self, Vec<RunEvent>), String> {
        Self::resume_inner(snapshot, now, facts, None)
    }

    /// Restore a local attributed run against the durable positive owner
    /// projection *before* losing an interrupted flow or ticking a timeout.
    ///
    /// # Errors
    /// Invalid snapshot or a projection different from the local receipt.
    pub fn resume_checked(
        snapshot: Value,
        now: RunNow,
        facts: ResumeFacts,
        expected: Option<&OpenRunProjection>,
    ) -> Result<(Self, Vec<RunEvent>), String> {
        Self::resume_inner(snapshot, now, facts, Some(expected))
    }

    fn resume_inner(
        snapshot: Value,
        now: RunNow,
        facts: ResumeFacts,
        expected: Option<Option<&OpenRunProjection>>,
    ) -> Result<(Self, Vec<RunEvent>), String> {
        let snap: Snapshot = serde_json::from_value(snapshot).map_err(|e| e.to_string())?;
        if snap.v != SNAPSHOT_V {
            return Err(format!("snapshot v{}", snap.v));
        }
        let mut run = snap.run;
        run.resolve();
        run.needs_de1 = recipe_needs(&run.doc).contains(&DeviceRole::De1);
        let n = run.doc.steps.len();
        let fits = run.steps.len() == n
            && run.resolved.steps.len() == n
            && (n == 0 || run.current < n)
            && run.flow.as_ref().is_none_or(|f| f.step < n);
        if !fits {
            return Err("snapshot steps don't fit the recipe".to_owned());
        }
        if expected.is_some_and(|expected| run.open_projection().as_ref() != expected) {
            return Err("Snapshot ownership does not match the local receipt".into());
        }
        let gap = now.wall_ms.saturating_sub(snap.saved_wall_ms);
        let local = snap.saved_mono_ms.saturating_add(gap);
        let shift = i128::from(local) - i128::from(now.mono_ms);
        run.shift = i64::try_from(shift).map_err(|e| e.to_string())?;
        let now = run.local(now);
        if (run.done.as_ref()).is_none_or(|card| now.wall_ms >= card.fades_at_ms) {
            run.done_cup = None;
        }
        run.lose_flow();
        let mut events: Vec<RunEvent> = if facts.close_pending {
            Vec::new()
        } else {
            run.tick_at(now, end_reason::TIMED_OUT_CLOSED)
                .into_iter()
                .filter(|e| !matches!(e, RunEvent::Cue { .. }))
                .collect()
        };
        if facts.de1_slept {
            events.extend(run.de1_slept());
        }
        Ok((run, events))
    }

    // ── Closing ──

    fn close(&mut self, now: RunNow, status: RunStatus, reason: &str) -> Vec<RunEvent> {
        let at = self.elapsed_at(now.mono_ms);
        if status == RunStatus::Partial
            && self.in_progress()
            && self.steps[self.current].held.is_none()
        {
            let reached = self.reached(self.current);
            let s = &mut self.steps[self.current];
            s.reached_g = reached.or(s.reached_g);
            s.ended_ms = Some(at);
        }
        // A flow still running: its row is linked to its step, which can't
        // be confirmed now.
        if let Some(f) = self.flow.take()
            && f.applied
            && self.is_open(f.step)
        {
            self.unconfirm(&f);
        }
        for s in &mut self.steps {
            match s.held.take() {
                // Its result stands: nothing replaced it (§3.10).
                Some(h) if matches!(s.status, StepStatus::Pending | StepStatus::Current) => {
                    s.status = StepStatus::Done;
                    s.began_ms = h.began_ms;
                    s.ended_ms = h.ended_ms;
                }
                _ if matches!(s.status, StepStatus::Pending | StepStatus::Current) => {
                    s.status = StepStatus::NotRun;
                }
                _ => {}
            }
        }
        // Freeze the clock where it closed.
        if self.paused_since.is_none() {
            self.paused_since = Some(now.mono_ms);
        }
        let closed = RunClosed {
            record: self.record_of(now, status.clone(), reason),
            resolved_brew: self.resolved.brew.clone(),
            series: BrewSeries {
                samples: std::mem::take(&mut self.samples),
                stage_marks: std::mem::take(&mut self.stage_marks),
            },
            duration_ms: at,
            final_weight_g: self.final_weight,
        };
        let events = vec![RunEvent::Closed(Box::new(closed)), RunEvent::CupEnded];
        self.phase = if status == RunStatus::Complete {
            RunPhase::Done
        } else {
            RunPhase::Ended
        };
        // A remote shows only runs that use the DE1 (O1).
        let last_run = needs_de1(&self.doc).then(|| {
            Arc::new(RecipeLastRun {
                id: self.run_id.clone(),
                view: relayed_run_view(self.view_local(&self.resolved, now), None),
                ended_at_ms: (now.wall_ms > 0).then_some(now.wall_ms),
            })
        });
        if status == RunStatus::Complete {
            self.rearm(now, at);
        } else {
            self.phase = RunPhase::Ended;
            self.end_reason = Some(reason.to_owned());
        }
        self.last_run = last_run;
        events
    }

    /// Done (§3.12): the same recipe armed again for the next cup, with a new
    /// run id, the cup's one-offs ended (its dose and poured shots spent),
    /// and the Done card until it fades.
    fn rearm(&mut self, now: RunNow, duration_ms: u64) {
        let card = DoneCard {
            run_id: self.run_id.clone(),
            lines: self.done_lines(),
            duration_ms,
            reset_line: self.reset_line(),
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
        let detach = self.detach.take();
        let shift = self.shift;
        let cup = one_shot_step(&self.doc).map(|step| DoneCup {
            doc: self.doc.clone(),
            shot: (self.steps.iter().zip(&self.doc.steps))
                .find(|(run, s)| s.id == step.id && run.status == StepStatus::Done)
                .and_then(|(run, _)| run.made.as_deref().cloned()),
            steam: self.saved_steam(),
            brew: BrewDose::typed_in(&self.arm.cup),
            until_ms: now.wall_ms + DONE_CUP_MS,
            saved: false,
        });
        let (doc, profiles) = self.next_recipe();
        *self = Self::armed_by(doc, arm, new_run_id(), now, ArmedBy::Done);
        self.taken_profiles = profiles;
        self.shift = shift;
        self.carry_weights(weights);
        self.done = Some(card);
        self.done_cup = cup.map(Box::new);
        self.done_fades_mono = Some(now.mono_ms + DONE_FADE_MS);
        // The Done card keeps the last machine step's "Not part of this
        // recipe" for the rest of its minute.
        self.detach = detach;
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

    /// Arm the same recipe again with a new run id: a tap on an ended run,
    /// or on a parked one, whose cup (its one-offs and readings) stays
    /// (§3.12, O3).
    pub fn arm_again(&mut self, now: RunNow) {
        if matches!(self.phase, RunPhase::Ended | RunPhase::Parked) {
            // A fresh arm keeps no time from before, so it starts on the
            // caller's clock (no shift).
            let weights = std::mem::take(&mut self.weights);
            let mut arm = self.arm.clone();
            if self.phase == RunPhase::Ended {
                // That cup ended with the run (`CupEnded`): its shots are
                // spent, so the next pull's target is the recipe's again.
                // Its dose went with it too.
                arm.cup = ResolveCup {
                    scales: arm.cup.scales.take(),
                    ..ResolveCup::default()
                };
            }
            let last_run = self.last_run.take();
            // A parked run's cup goes on, on the copy it had.
            let parked = self.phase == RunPhase::Parked;
            let (doc, profiles) = if parked {
                (self.doc.clone(), None)
            } else {
                self.next_recipe()
            };
            let mut next = Self::arm(doc, arm, new_run_id(), now);
            next.taken_profiles = profiles;
            if parked {
                next.saved = self.saved.take();
                for (run, old) in next.steps.iter_mut().zip(&self.steps) {
                    run.saved_shot = old.saved_shot;
                    if !old.steam_input.unsaved() {
                        run.steam_input = old.steam_input.clone();
                    }
                }
            }
            *self = next;
            self.last_run = last_run;
            self.carry_weights(weights);
        }
    }

    fn label(&self, i: usize) -> String {
        self.labels[i].clone()
    }

    /// "Back to 130 g milk for next cup" (settings-layering §4.3): what the
    /// steps the person set for this cup go back to.
    fn reset_line(&self) -> Option<String> {
        let unit = self.arm.units.weight.as_str();
        // The next cup's recipe is the stored one.
        let next = self.saved.as_ref().map_or(&self.doc, |s| &s.next);
        let set: Vec<&str> = self.steam_set().map(|(id, _)| id).collect();
        let back: Vec<String> = (next.steps.iter())
            .filter(|step| set.contains(&step.id.as_str()))
            .filter_map(|step| match &step.kind {
                StepKind::Steam(s) => Some(match (s.milk_g, s.steam_s) {
                    (Some(g), _) => format!("{} milk", weight(g, unit)),
                    (None, Some(s)) => format!("{} s steam", s.round()),
                    (None, None) => "the machine\u{2019}s steam time".to_owned(),
                }),
                _ => None,
            })
            .collect();
        (!back.is_empty()).then(|| format!("Back to {} for next cup", back.join(" \u{b7} ")))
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
                        if let Some(g) = s.reached_g.or(s.weighed_g) {
                            // Milk is whole grams everywhere.
                            let steam = self.flow_kind(i) == Some(MachineSession::Steam);
                            parts.push(weight(if steam { g.round() } else { g }, unit));
                        }
                        // A machine flow's own time: a steam takes its step
                        // only as it ends.
                        let took = s
                            .ran_s
                            .and_then(|r| std::time::Duration::try_from_secs_f32(r).ok());
                        if let Some(t) = took {
                            parts.push(clock_text(u64::try_from(t.as_millis()).unwrap_or(0)));
                        } else if let (Some(a), Some(b)) = (s.began_ms, s.ended_ms) {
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
                    StepStatus::Done | StepStatus::Redone if run.redo => PartStatus::Redone,
                    StepStatus::Done | StepStatus::Redone => PartStatus::Done,
                    StepStatus::Skipped => PartStatus::Skipped,
                    StepStatus::Unconfirmed => PartStatus::Unconfirmed,
                    _ => PartStatus::NotRun,
                };
                let detail = match &step.kind {
                    StepKind::Shot(_) => PartDetail::Shot {
                        shot_id: run.flow_id.clone(),
                        previous_profile: run.previous_profile,
                    },
                    StepKind::Steam(_) => {
                        // As its steam began, whatever the step asks for now.
                        let steamed = run.steam_ran.clone().unwrap_or_default();
                        PartDetail::Steam {
                            target_g: steamed.target_g,
                            weighed_g: run.weighed_g,
                            set_s: steamed.set_s,
                            ran_s: run.ran_s,
                            time_source: steamed.source.map(|s| s.tag().to_owned()),
                            milk: steamed.milk,
                            finish_c: steamed.finish_c,
                            finish_measured_c: run.finish_measured_c,
                            vessel_id: steamed.vessel_id,
                        }
                    }
                    StepKind::Water(_) => PartDetail::Water {
                        asked_g: (run.asked_g).or_else(|| resolved.water_pours().map(|(g, _)| g)),
                        basis: None,
                        measured_g: run.weighed_g,
                        source: run.weighed_g.map(|_| WaterSource::Scale),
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
            summary_shot_id: None,
            resolved_brew: None,
            summary_brew_live: false,
            measured: Vec::new(),
            mirror: false,
            updated_at: wall(now),
            extra: Map::new(),
        }
    }

    // ── The view ──

    /// The last run this recipe closed, Done or partial, as it closed.
    #[must_use]
    pub fn last_run(&self) -> Option<Arc<RecipeLastRun>> {
        self.last_run.clone()
    }

    /// When the run wants its next tick, on the monotonic clock: a step
    /// timer's approach or end, the timeout, or the Done card's fade.
    #[must_use]
    pub fn next_wake_ms(&self) -> Option<u64> {
        self.wake().map(|at| self.external(at))
    }

    fn wake(&self) -> Option<u64> {
        let mut wake: Vec<u64> = Vec::new();
        if let Some(at) = self.done_fades_mono {
            wake.push(at);
        }
        if let Some(d) = &self.detach {
            wake.push(d.until_mono);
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
        // Q1: holds end at Done, so only a person's arm starts the armed
        // hold; Done's re-arm for the next cup holds nothing (#940 F5).
        let screen_until_ms = (self.phase == RunPhase::Armed
            && self.armed_by == ArmedBy::Person
            && self.starts_on_pour()
            && self.doc.brew.is_some())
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
        self.view_local(&self.resolved, self.local(now))
    }

    /// [`view`](Self::view), with what each Shot step still to do is to run
    /// to, by step id, where the caller knows its profile.
    #[must_use]
    pub fn view_with_previews(
        &self,
        now: RunNow,
        previews: &BTreeMap<String, f32>,
        doses: &BTreeMap<String, f32>,
    ) -> RecipeRunView {
        self.view_local(&self.resolved_with(previews, doses), self.local(now))
    }

    /// The grams Shot step `step_id` poured.
    #[must_use]
    pub fn poured_g(&self, step_id: &str) -> Option<f32> {
        self.arm.cup.poured.get(step_id).copied()
    }

    /// Fill in `view`, this run's, with what the current step shows large and
    /// how it goes on. `reads`: whether a scale's reading can be shown now;
    /// the run keeps the last one, however old. `flow`: what runs on the DE1,
    /// which leads whatever step is current, and an armed run.
    ///
    /// Display alone, by the runner's own rules ([`Self::check_target`],
    /// [`Self::timer_tick`]).
    pub fn put_lead(
        &self,
        view: &mut RecipeRunView,
        reads: impl Fn(DeviceRole) -> bool,
        flow: Option<MachineSession>,
        now: RunNow,
    ) {
        if self.phase == RunPhase::Armed {
            view.lead = flow.map(RunLead::of_flow);
        }
        if !self.in_progress() {
            return;
        }
        let i = self.current;
        let end = self.end_of(i);
        let lost = self.unconfirmed(i);
        let on = self.watched(i).filter(|(_, on)| reads(*on));
        let from = on.and_then(|(rule, on)| {
            self.weight_on(on)?;
            match rule.mode {
                TargetMode::Total => Some(0.0),
                TargetMode::Add => self.steps[i].baseline_g,
            }
        });
        let time_up = self
            .countdown_ms(i)
            .is_some_and(|len| self.step_elapsed_ms(self.local(now).mono_ms) >= len);
        // A Back to a step ended early keeps a weight under the target: the
        // step won't end on it again, but it was never reached.
        let met = self.target_met
            && self
                .watched(i)
                .zip(self.steps[i].reached_g)
                .is_some_and(|((rule, _), g)| g >= rule.g);
        view.lead = Some(flow.map_or_else(
            || run_lead(end, lost, from.is_some(), met),
            RunLead::of_flow,
        ));
        let Some(step) = view.steps.get_mut(i) else {
            return;
        };
        step.weighs_from_g = from;
        step.target_met = met;
        view.waits_for_next = step.actions.next
            && match end.rule {
                EndRule::Tap => true,
                EndRule::Timer { .. } => time_up && end.holds_for_tap,
                // A weight already reached doesn't end the step again.
                EndRule::Weight { .. } => self.target_met || from.is_none(),
                EndRule::MachineSession { .. } | EndRule::Skipped => false,
            };
    }

    /// What step `i` recorded, once it is done.
    fn step_result(&self, i: usize) -> Option<StepResult> {
        let run = &self.steps[i];
        if run.status != StepStatus::Done {
            return None;
        }
        let result = if self.is_hand(i) {
            StepResult {
                weight_g: run.reached_g,
                seconds: took_s(run),
            }
        } else {
            StepResult {
                weight_g: run.weighed_g,
                seconds: run.ran_s,
            }
        };
        (result != StepResult::default()).then_some(result)
    }

    fn view_local(&self, resolved: &ResolvedRecipe, now: RunNow) -> RecipeRunView {
        let live = self.in_progress();
        let mut doc = std::borrow::Cow::Borrowed(&self.doc);
        for (i, run) in self.steps.iter().enumerate() {
            if run.steam_input.saved_to().is_some()
                && let Some(step) = self.steam_step(i)
            {
                doc.to_mut().steps[i].kind = StepKind::Steam(step);
            }
        }
        let mut steps = step_views(&doc, resolved, &[], &self.arm.units);
        put_water(&mut steps, resolved);
        for (i, v) in steps.iter_mut().enumerate() {
            let run = &self.steps[i];
            // What the person set a Steam step to for this cup.
            match run.steam_input.set_to() {
                Some(SteamSetTo::MilkG(g)) => {
                    v.primary = Some(format!("{} milk", weight(g, &self.arm.units.weight)));
                }
                Some(SteamSetTo::SteamS(s)) => v.primary = Some(format!("{} s", s.round())),
                None => {}
            }
            v.status = if self.phase == RunPhase::Armed {
                if i == self.first_runnable() {
                    StepStatus::Current
                } else {
                    StepStatus::Pending
                }
            } else if run.status == StepStatus::Done && run.redo {
                StepStatus::Redone
            } else {
                run.status
            };
            let running = self.phase == RunPhase::Running;
            let current = live && i == self.current;
            let free = running && !self.flowing_on(self.current);
            let lost = current && run.status == StepStatus::Unconfirmed;
            v.actions.next = current && free && self.is_hand(i) && !lost;
            v.actions.skip = current && free;
            v.actions.back = current && free && self.prev_runnable(i).is_some();
            v.actions.redo = free
                && ((self.prev_runnable(self.current) == Some(i)
                    && run.status == StepStatus::Done
                    && !self.unconfirmed(self.current))
                    || lost);
            v.actions.mark_done = lost && free;
            v.progress = current.then(|| self.progress(now.mono_ms)).flatten();
            v.result = self.step_result(i);
            v.note = if run.status == StepStatus::Unconfirmed {
                Some(format!(
                    "Lost the DE1 during the {}",
                    flow_word(&self.end_of(i).rule)
                ))
            } else if run.previous_profile {
                Some("Ran on the previous profile".to_owned())
            } else {
                None
            };
        }
        let elapsed = self.elapsed_at(now.mono_ms);
        let running = self.phase == RunPhase::Running;
        RecipeRunView {
            run_id: Some(self.run_id.clone()),
            recipe_id: self.doc.id.clone(),
            recipe_name: self.doc.name.trim().to_owned(),
            phase: self.phase,
            page: recipe_page(&self.doc),
            weighs_on: recipe_weighs_on(&self.doc),
            scale_note: None,
            brew: self.resolved.brew.clone(),
            brew_dose: brew_dose_view(
                &self.doc,
                &self.resolved,
                &self.arm.cup,
                self.brew_open(),
                &self.arm.units,
            ),
            current: match self.phase {
                RunPhase::Armed => steps.get(self.first_runnable()).map(|s| s.id.clone()),
                RunPhase::Running | RunPhase::Paused => Some(self.step_id(self.current)),
                RunPhase::Done | RunPhase::Ended | RunPhase::Parked | RunPhase::Unknown => None,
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
            detach_offer: self.detach.as_ref().map(|d| d.offer.clone()),
            starts_on_pour: self.phase == RunPhase::Armed && self.starts_on_pour(),
            start_note: if self.phase != RunPhase::Armed || !self.arm.start_on_pour {
                None
            } else if recipe_weighs_on(&self.doc) == DeviceRole::DoseScale {
                Some("Tap Start when you pour".to_owned())
            } else {
                (self.starts_on_pour() && self.await_low)
                    .then(|| "Lift the cup or tare to start on the pour".to_owned())
            },
            armed_by: None,
            flow_running: false,
            starting: None,
            shot: None,
            steam: None,
            water_follow: None,
            lead: None,
            waits_for_next: false,
        }
    }

    /// The runner's note on the dose scale, as `state` has it (#877).
    #[must_use]
    pub fn dose_scale_note(&self, state: RunScaleState) -> RunScaleNote {
        // Just under zero is 0 g: rounded it is -0.0, and whether `max` then
        // drops the sign depends on the platform.
        let whole = |g: f32| {
            weight(
                if g < 0.5 { 0.0 } else { g.round() },
                &self.arm.units.weight,
            )
        };
        match state {
            RunScaleState::Lost { last_g } => {
                let end = &self.end_of(self.current).rule;
                let wait = match end {
                    EndRule::Weight { weight } if weight.mode == TargetMode::Total => {
                        format!(" If it isn\u{2019}t back by {}, tap Next.", whole(weight.g))
                    }
                    EndRule::Weight { .. } => {
                        " If it isn\u{2019}t back when you\u{2019}ve poured enough, tap Next."
                            .to_owned()
                    }
                    _ => String::new(),
                };
                RunScaleNote {
                    kind: RunScaleNoteKind::Lost,
                    title: last_g.map_or_else(
                        || "Dose scale lost.".to_owned(),
                        |g| format!("Dose scale lost at {}.", whole(g)),
                    ),
                    body: Some(format!(
                        "The brew goes on, and Crema keeps trying to reconnect.{wait}"
                    )),
                }
            }
            RunScaleState::Back => RunScaleNote {
                kind: RunScaleNoteKind::Back,
                title: "The dose scale is back.".to_owned(),
                body: None,
            },
            RunScaleState::Rezeroed { at_g, was_g } => RunScaleNote {
                kind: RunScaleNoteKind::Rezeroed,
                title: format!("The dose scale came back at {}.", whole(at_g)),
                body: Some(format!(
                    "It read {} before, so its weights are off for this brew. \
                     Tap Next yourself at each step.",
                    whole(was_g)
                )),
            },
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

/// What a machine step's flow is called: "the shot".
fn flow_word(rule: &EndRule) -> &'static str {
    match rule {
        EndRule::MachineSession {
            session: MachineSession::Steam,
            ..
        } => "steam",
        EndRule::MachineSession {
            session: MachineSession::Water,
            ..
        } => "water",
        _ => "shot",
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
