//! The old guided-brew shell API is a facade over the unified runner. It
//! emits the same legacy summary for a hand brew, not a second session state
//! machine. The old shell consumes that summary and logs the brew itself.
use std::collections::BTreeMap;
use std::time::Duration;

mod brew_save;
mod capture_wire;
mod cup_dose;
pub(crate) use cup_dose::PickedBrew;
#[cfg(test)]
mod cup_dose_tests;
mod origins;
mod relayed;
mod rowless_flow;
mod run_slot;
#[cfg(test)]
mod scale_next_tests;
mod shot_prepare;
mod steam_one_off;
#[cfg(test)]
mod water_follow_tests;
#[cfg(test)]
mod water_limit_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod write_behind_tests;

pub use capture_wire::{
    RecipeShotHandoff, recipe_entry_session_capture_json, recipe_entry_unowned_json,
};
pub(crate) use origins::ArmedBy;
pub(crate) use origins::StartBinding;
pub use origins::{ActionOrigin, HeadlessArm, RelayToken};
pub(crate) use run_slot::RunSlot;
pub(crate) use shot_prepare::PreparedShot;

use de1_domain::{
    AbortedGroundEffect, BrewDebitBag, BrewDebitPlan, BrewRecipe, BrewSessionSummary,
    CaptureAuthority, CaptureCheckpoint, CaptureRevision, ComponentDebitPlan, CupChanges, CupEvent,
    CupState, DeviceRole, FlowEnd, IssueTier, LiveBrewSummaryDraft, MachineSession, MigrateCtx,
    OpenRunProjection, OwnedShot, OwnerRelease, PickLock, PickLockReason, ProfileChoice, RecipeDoc,
    RecipeEntry, RecipeFacts, RecipeRun, RecipeRunView, ResumeFacts, RunAction, RunActionKind,
    RunArm, RunEvent, RunHolds, RunNow, RunPhase, RunReading, ShotCaptureContext, ShotDisposition,
    StepGroup, StepKind, StoredShot, migrate_recipe, new_run_id, validate_recipe,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use de1_domain::session::ActiveMode;

use crate::{CaptureOwner, CoreOutput, CremaCore, Event, duration_to_ms, ms_to_duration};

/// The refusal of a terminal recipe transition that needs the exact durable
/// linked-group evidence of its cut; the shell fetches it and retries. Not
/// on the write-behind route, where a close sends its run-only row for the
/// store to decide (X66).
pub const GROUP_EVIDENCE_REQUIRED: &str = "Exact durable linked group evidence is required";

/// A run whose close waits for Mark done or End takes nothing else.
pub(crate) const RECIPE_HAS_ENDED: &str = "This recipe has ended \u{b7} End it to record it";

/// A change that must follow what is still being saved, refused rather than
/// kept waiting (X62, X66).
pub const STILL_SAVING: &str = "Still saving what just finished \u{b7} Try again in a moment";

/// The one line both shells show while entries wait to be saved (X66): `n`
/// is the core's queue ([`CremaCore::recipe_waiting`]) plus the shell's
/// inbox entries not yet written. `None` when nothing waits.
#[must_use]
pub fn recipe_waiting_line(n: u32) -> Option<String> {
    (n > 0).then(|| format!("{n} waiting to be saved"))
}

/// What [`CremaCore::recipe_refused_line`] said last: the recipe's run, and
/// whether it said that something made isn't in History.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RefusedSaid {
    run_id: String,
    lost: bool,
}

/// The write-behind route (X66). Every durable change is queued as an entry
/// numbered here, in the store's order; the shell writes them afterwards.
/// Nothing of it is persisted: the store and the shell's inbox are the
/// record, and the route opens only once the inbox is written, from the
/// store's last checkpoint.
#[derive(Debug, Clone)]
pub(crate) struct WriteBehind {
    authority: CaptureAuthority,
    /// The last number given, starting from the store's own.
    last: Option<CaptureRevision>,
    /// While the shell's writes keep failing, how many wait to be saved.
    failing: Option<u32>,
}

/// A finalized attributed shot and its transition at that physical end.
/// This Rust-only handoff is not yet bound to either shell. Consumers must
/// persist the row, affected run and checkpoint together, not as a plain shot.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RecipeCapturedShot {
    /// Actual eventual history row, or the same row held for discard Undo.
    pub shot: StoredShot,
    /// The physical completion's existing classification.
    pub disposition: ShotDisposition,
    /// Attribution and any closure at the old physical end.
    pub events: Vec<RunEvent>,
    /// Compact post-transition checkpoint, before the next start.
    pub session_json: String,
    /// Exact positive ownership at the same boundary as the checkpoint.
    pub open_run: Option<OpenRunProjection>,
    /// Held positive owner(s) replaced by this exact new actual capture.
    pub replaced_shots: Vec<OwnedShot>,
    /// The whole-run row paired with this actual closing component shot.
    pub summary_row: Option<Box<StoredShot>>,
    pub brew_debit: Option<BrewDebitPlan>,
    pub component_debit: Option<ComponentDebitPlan>,
    pending_brew_summary: Option<LiveBrewSummaryDraft>,
    // A discarded pull's coffee was already ground at physical completion.
    // Keeping it later must never mint another component debit.
    was_discarded: bool,
    ground_planned: bool,
    // Only the actual discarded payload can be kept through this Rust-only
    // handoff. Preserve its old cup facts until the Undo is consumed.
    discard_at_stop: Option<DiscardedRecipeShot>,
}

impl RecipeCapturedShot {
    /// The actual closing component owns a frozen brew summary, but the
    /// caller must first plan that component's own shot effects.
    #[must_use]
    pub fn needs_brew_summary(&self) -> bool {
        self.pending_brew_summary.is_some()
    }

    /// Plan a newly kept physical component using its existing shot debit
    /// rule. No actual library write occurs here. An already stamped row or
    /// a discarded pull kept by Undo must not debit again.
    ///
    /// # Errors
    /// Not a fresh kept capture, mismatched bag or invalid dose.
    pub fn plan_component_debit(
        &mut self,
        bag: Option<&BrewDebitBag>,
        fallback_dose_g: Option<f32>,
    ) -> Result<(), String> {
        if self.disposition != ShotDisposition::Record
            || self.was_discarded
            || self.component_debit.is_some()
            || self.shot.bag_debit.is_some()
            || self.summary_row.is_some()
        {
            return Err("Component debit was already planned or is not a fresh kept shot".into());
        }
        let plan = ComponentDebitPlan::for_row(&self.shot, bag, fallback_dose_g)
            .ok_or("Invalid component shot debit facts")?;
        self.shot.bag_debit = plan.debit.bag_debit;
        self.component_debit = Some(plan);
        Ok(())
    }

    /// Plan the already-ground dose at the physical abort. The eventual
    /// Undo row retains this exact stamp, not a newly computed debit.
    ///
    /// # Errors
    /// Not the original local discard, already planned, or invalid facts.
    pub fn plan_aborted_ground(
        &mut self,
        bag: Option<&BrewDebitBag>,
        fallback_dose_g: Option<f32>,
    ) -> Result<AbortedGroundEffect, String> {
        if self.disposition != ShotDisposition::DiscardAborted
            || !self.was_discarded
            || self.ground_planned
            || self.shot.bag_debit.is_some()
            || self
                .discard_at_stop
                .as_ref()
                .is_none_or(|d| d.id != self.shot.id)
        {
            return Err("Not the original unplanned aborted pull".into());
        }
        let plan = ComponentDebitPlan::for_aborted_row(&self.shot, bag, fallback_dose_g)
            .ok_or("Invalid aborted shot debit facts")?;
        let mut shot = self.shot.clone();
        shot.bag_debit = plan.debit.bag_debit;
        let shot_json = shot.to_json().map_err(|e| e.to_string())?;
        self.shot.bag_debit = shot.bag_debit;
        self.ground_planned = true;
        Ok(AbortedGroundEffect { shot_json, plan })
    }

    /// Plan the summary's debit exactly once using the bag AFTER any
    /// component-shot effect in this same ordered capture. The caller
    /// persists both rows, both ordered effects and the checkpoint before
    /// acknowledging this transition. No bag writes happen here.
    ///
    /// # Errors
    /// No pending summary, or the wrong bag at the ordered boundary.
    pub fn finish_brew_summary(&mut self, bag: Option<&BrewDebitBag>) -> Result<(), String> {
        let draft = self
            .pending_brew_summary
            .as_mut()
            .ok_or("No pending hand-brew summary")?;
        if let Some(bean_id) = draft.bean_id()
            && self
                .shot
                .bean
                .as_ref()
                .and_then(|bean| bean.bean_id.as_deref())
                == Some(bean_id)
            && !self
                .shot
                .bag_debit
                .is_some_and(|g| g.is_finite() && g >= 0.0)
        {
            return Err("Plan the component shot's existing bag effect first".into());
        }
        if let Some(component) = &self.component_debit
            && draft.bean_id().is_some()
            && draft.bean_id()
                == self
                    .shot
                    .bean
                    .as_ref()
                    .and_then(|bean| bean.bean_id.as_deref())
            && component.post_bag().as_ref() != bag
        {
            return Err("Summary bag is not the ordered post-component balance".into());
        }
        let (row, plan) = draft.finish(bag)?;
        self.summary_row = Some(Box::new(row));
        self.brew_debit = Some(plan);
        self.pending_brew_summary = None;
        Ok(())
    }
}

#[derive(Debug)]
pub(crate) struct PendingRecipeShot {
    /// The completion identity its `ShotCompleted` carried.
    capture_id: u32,
    /// Own the exact completed payload, never read the later legacy slot.
    pub(crate) completed: de1_domain::CompletedShot,
    flow_cal_draft: Option<(u32, de1_domain::flow_calibration::LedgerRow)>,
    id: String,
    recipe_name: String,
    disposition: ShotDisposition,
    events: Vec<RunEvent>,
    session_json: String,
    open_run: Option<OpenRunProjection>,
    replaced_shots: Vec<OwnedShot>,
    brew_summary: Option<LiveBrewSummaryDraft>,
    discard_at_stop: Option<DiscardedRecipeShot>,
    /// Its number in the store's order (X66).
    revision: Option<CaptureRevision>,
}

/// A run ownership change or a whole-run summary close. It shares the same
/// ordered capture handoff and must be committed with its exact checkpoint.
/// No portable or general session journal is involved.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RecipeSessionChange {
    pub run_id: String,
    pub events: Vec<RunEvent>,
    pub open_run: Option<OpenRunProjection>,
    pub session_json: String,
    pub released_shots: Vec<OwnerRelease>,
    /// The actual new whole-run summary, allocated once at closure.
    pub summary_row: Option<Box<StoredShot>>,
    /// The exact live summary effect, absent on recovery.
    pub brew_debit: Option<BrewDebitPlan>,
    /// A discrete checkpoint without a new row, close, or owner release.
    pub session_only: bool,
    /// A hand brew's summary, frozen at the close and finished against the
    /// bag when the entry is delivered (X66): then `summary_row` and
    /// `brew_debit` stay empty until delivery.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brew_draft: Option<LiveBrewSummaryDraft>,
    /// `summary_row` is a run-only row the store adds only if the run has
    /// no row in History by then (X66).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub run_only_if_no_rows: bool,
    /// What the shell logs about this change, never stored.
    #[serde(skip)]
    pub note: Option<String>,
}

/// Dormant hand-side inputs to the same attributed runner. Machine flow
/// starts and actions continue through their existing physical path.
#[derive(Debug)]
pub enum RecipeHandInput {
    Action(RunAction),
    Reading(RunReading),
    Tick,
}

/// Sampling/cues are not durable writes. Discrete changes carry the exact
/// checkpoint the trusted caller must acknowledge before more input.
#[derive(Debug)]
pub enum RecipeHandChange {
    Observed(Vec<RunEvent>),
    Checkpoint {
        change: Box<RecipeSessionChange>,
        output: CoreOutput,
    },
    /// A Start sent to the machine (§3.7): the run changes when the
    /// machine reports the flow.
    Machine(CoreOutput),
}

/// Why a run action didn't go. Only the run's or the machine's expected
/// refusal is [`Self::Refused`]: it changed nothing, and the shell shows its
/// message. Everything else, a plain `String` error included, is
/// [`Self::Failed`]: building, proving or encoding the capture went wrong,
/// and the shell halts recipe input as for any uncertain change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecipeActionError {
    Refused(String),
    Failed(String),
}

/// What `mode` refuses a pick for.
pub(crate) fn mode_lock(mode: ActiveMode) -> PickLockReason {
    match mode {
        ActiveMode::Espresso => PickLockReason::Shot,
        ActiveMode::Steam | ActiveMode::SteamRinse => PickLockReason::Steam,
        ActiveMode::HotWater => PickLockReason::Water,
        ActiveMode::Flush => PickLockReason::Flush,
    }
}

impl RecipeActionError {
    pub(crate) fn refused(message: impl Into<String>) -> Self {
        Self::Refused(message.into())
    }

    #[must_use]
    pub fn message(&self) -> &str {
        match self {
            Self::Refused(m) | Self::Failed(m) => m,
        }
    }
}

impl std::fmt::Display for RecipeActionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message())
    }
}

impl From<String> for RecipeActionError {
    fn from(message: String) -> Self {
        Self::Failed(message)
    }
}

impl From<&str> for RecipeActionError {
    fn from(message: &str) -> Self {
        Self::Failed(message.to_owned())
    }
}

impl From<RecipeActionError> for String {
    fn from(error: RecipeActionError) -> Self {
        match error {
            RecipeActionError::Refused(m) | RecipeActionError::Failed(m) => m,
        }
    }
}

impl PartialEq<&str> for RecipeActionError {
    fn eq(&self, other: &&str) -> bool {
        self.message() == *other
    }
}

/// A claimless physical completion (began unseen, no run, or a run that
/// refused the flow claim) finalized while earlier handoffs were pending.
/// It belongs to no run: the shell records it on its ordinary row path once
/// it reaches the head, never with a recipe context or checkpoint.
#[derive(Debug)]
pub(crate) struct PendingUnownedShot {
    capture_id: u32,
    completed: de1_domain::CompletedShot,
    flow_cal_draft: Option<(u32, de1_domain::flow_calibration::LedgerRow)>,
    id: String,
    /// The id of the checkpoint head queued and sealed right behind it, if
    /// any: the shell stores the two in one durable write (#1047 R4).
    checkpoint: Option<String>,
}

#[derive(Debug)]
pub(crate) enum PendingRecipeHandoff {
    Shot(Box<PendingRecipeShot>),
    Unowned(Box<PendingUnownedShot>),
    /// A rowless change, its native identity and its number (X66).
    Session(Box<RecipeSessionChange>, String, Option<CaptureRevision>),
}

/// Version of [`RecipeCaptureEntry`]'s stored form. Version 3 adds the
/// entry's number (X66); version 2 entries, with none, still read.
pub const CAPTURE_ENTRY_VERSION: u32 = 3;

/// One completion exactly as the shell's durable capture inbox stores it
/// before the native FIFO lets it go. Delivery prepares it later, in inbox
/// order, against that moment's library cut; nothing in it depends on the
/// library at completion. Stored only on this device, never portable.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum RecipeCaptureEntry {
    /// An attributed physical shot and its transition.
    Shot {
        v: u32,
        /// The native identity: the shot's id. The inbox keys the entry by
        /// it, so storing the same head again is a no-op.
        id: String,
        capture_id: u32,
        ctx: ShotCaptureContext,
        capture: Box<RecipeCapturedShot>,
        /// Its number in the store's order, given when it was queued
        /// (X66); none on the route that numbers at delivery.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        revision: Option<CaptureRevision>,
    },
    /// A claimless recordable shot for the ordinary row path.
    Unowned {
        v: u32,
        /// The shot's id.
        id: String,
        capture_id: u32,
        ctx: ShotCaptureContext,
        shot: Box<StoredShot>,
    },
    /// A rowless ownership release, summary close or checkpoint.
    Session {
        v: u32,
        /// Minted when the change was queued.
        id: String,
        change: Box<RecipeSessionChange>,
        /// As for a shot.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        revision: Option<CaptureRevision>,
    },
}

impl RecipeCaptureEntry {
    /// The head's native identity, which the shell's inbox keys it by.
    #[must_use]
    pub fn id(&self) -> &str {
        match self {
            Self::Shot { id, .. } | Self::Unowned { id, .. } | Self::Session { id, .. } => id,
        }
    }

    /// Its number in the store's order (X66), if it was given one.
    #[must_use]
    pub fn revision(&self) -> Option<&CaptureRevision> {
        match self {
            Self::Shot { revision, .. } | Self::Session { revision, .. } => revision.as_ref(),
            Self::Unowned { .. } => None,
        }
    }

    fn key(&self) -> (Option<u32>, Option<&ShotCaptureContext>) {
        match self {
            Self::Shot {
                capture_id, ctx, ..
            }
            | Self::Unowned {
                capture_id, ctx, ..
            } => (Some(*capture_id), Some(ctx)),
            Self::Session { .. } => (None, None),
        }
    }

    /// Parse a stored entry of this version.
    ///
    /// # Errors
    /// Not an entry, or another version.
    pub fn from_json(text: &str) -> Result<Self, String> {
        let entry: Self = serde_json::from_str(text).map_err(|e| e.to_string())?;
        let v = match &entry {
            Self::Shot { v, .. } | Self::Unowned { v, .. } | Self::Session { v, .. } => *v,
        };
        if v != CAPTURE_ENTRY_VERSION && v != 2 {
            return Err(format!("Unsupported capture entry version {v}"));
        }
        Ok(entry)
    }
}

impl PendingRecipeHandoff {
    pub(crate) fn completed(&self) -> Option<&de1_domain::CompletedShot> {
        match self {
            Self::Shot(shot) => Some(&shot.completed),
            Self::Unowned(shot) => Some(&shot.completed),
            Self::Session(..) => None,
        }
    }

    /// The native identity the shell's inbox keys this head's entry by.
    pub(crate) fn id(&self) -> &str {
        match self {
            Self::Shot(shot) => &shot.id,
            Self::Unowned(shot) => &shot.id,
            Self::Session(_, id, _) => id,
        }
    }

    /// The completion identity of a physical head, never of a release.
    pub(crate) fn capture_id(&self) -> Option<u32> {
        match self {
            Self::Shot(shot) => Some(shot.capture_id),
            Self::Unowned(shot) => Some(shot.capture_id),
            Self::Session(..) => None,
        }
    }

    /// An unowned shot carries no checkpoint, so it is sealed on arrival.
    pub(crate) fn sealed(&self) -> bool {
        match self {
            Self::Shot(shot) => !shot.session_json.is_empty(),
            Self::Unowned(_) => true,
            Self::Session(change, ..) => !change.session_json.is_empty(),
        }
    }

    fn seal(&mut self, session_json: String, open_run: Option<OpenRunProjection>) {
        match self {
            Self::Shot(shot) => {
                shot.session_json = session_json;
                shot.open_run = open_run;
            }
            Self::Unowned(_) => {}
            Self::Session(change, ..) => {
                change.session_json = session_json;
                change.open_run = open_run;
            }
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct DiscardedRecipeShot {
    id: String,
    run_id: String,
    at_stop: CupChanges,
    /// The weigh the shot began with: keeping the shot uses it up.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reading_seq: Option<u64>,
}

/// The run-only row of a run closing with no shot owned (X66), with the
/// record naming it. The store adds it only if the run has no row by then.
/// When the recipe doesn't allow one, the run closes without it, and the
/// reason is the note the shell logs.
fn run_only_close(
    record: &mut de1_domain::RunRecord,
    duration_ms: u64,
) -> (Option<StoredShot>, Option<String>) {
    record.summary_shot_id = Some(de1_domain::new_shot_id());
    let row = record.run_only_row_for_empty_group(Duration::from_millis(duration_ms));
    if row.is_none() {
        record.summary_shot_id = None;
        return (
            None,
            Some("No proven run-only summary: the run closed without one".into()),
        );
    }
    (row, None)
}

const SESSION_VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SessionSnapshot {
    v: u32,
    cup: CupState,
    run: Option<Value>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    attributed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    recipe_reading_seq: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    recipe_brew_selections: Option<de1_domain::ShotSelections>,
    /// The run's frozen Shot-step profiles (§3.5).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    recipe_shot_profiles: BTreeMap<String, de1_domain::CremaProfile>,
    /// The headless source that armed the run (§3.8).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    recipe_armed_by: Option<ArmedBy>,
    /// The recipe step layer's owner record (`shot_prepare`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    recipe_prepared: Option<shot_prepare::PreparedShot>,
    /// The run deactivated with its close waiting for End or Mark done.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    recipe_close_pending: Option<String>,
}

fn replaced_shots(
    before: Option<OpenRunProjection>,
    events: &[RunEvent],
    id: &str,
) -> Vec<OwnedShot> {
    before
        .into_iter()
        .flat_map(|open| open.shots)
        .filter(|old| {
            events.iter().any(|event| {
                matches!(event, RunEvent::FlowCounted { flow_id, run_ref }
            if flow_id == id && old.id != id && &old.link == run_ref)
            })
        })
        .collect()
}

fn live_brew_summary(
    events: &mut [RunEvent],
    selections: Option<&de1_domain::ShotSelections>,
) -> Option<LiveBrewSummaryDraft> {
    let closed = events.iter_mut().find_map(|event| match event {
        RunEvent::Closed(closed) => Some(closed),
        _ => None,
    })?;
    closed.live_brew_draft(selections?)
}

impl CremaCore {
    /// Armed is not yet a running cup. A new shell selection replaces its
    /// provisional bag/grinder only at that boundary. The trusted local
    /// caller must checkpoint/acknowledge the change before accepting input.
    /// On recovery an unseeded shell cannot erase a durable choice; an
    /// explicit empty selection can. Running and paused cups stay frozen.
    pub(crate) fn refresh_armed_recipe_brew_selections(&mut self) {
        if self.read_only
            || !self.user_session.recipe_attribution
            || !self.user_session.shot_selections_seeded
        {
            return;
        }
        if let Some(run) = self.user_session.recipe_run.as_ref()
            && run.phase() == RunPhase::Armed
        {
            self.user_session.recipe_brew_selections = run
                .doc()
                .brew
                .as_ref()
                .map(|_| self.user_session.shot_selections.clone());
        }
    }

    pub(crate) fn recipe_now(&self, now: Duration) -> RunNow {
        RunNow {
            mono_ms: duration_to_ms(now),
            wall_ms: self.wall_ms_at(now),
        }
    }

    /// The current physical start, not the later shell's history event.
    /// Called before the shot's dose is locked, so a hand brew it passes over
    /// keeps its beans.
    pub(crate) fn recipe_shot_started(&mut self, now: Duration, out: &mut CoreOutput) {
        self.recipe_shot_lost(now);
        if !self.user_session.recipe_attribution
            || self.read_only
            || self.shot_began_unseen
            || self.active_beverage_type == de1_domain::BeverageType::Cleaning
        {
            return;
        }
        self.recipe_shot_claim = self.recipe_flow_claim(MachineSession::Shot, now, out);
    }

    /// A physical start of a `kind` flow claims the step it counts for
    /// (§3.9). A start that begins an armed run takes the cup's dose
    /// reading as the run's. Shot, hot-water and steam starts all come here.
    pub(crate) fn recipe_flow_claim(
        &mut self,
        kind: MachineSession,
        now: Duration,
        out: &mut CoreOutput,
    ) -> Option<de1_domain::FlowClaim> {
        if self.recipe_close_waits() {
            // A deactivated run whose close waits counts no flow.
            return None;
        }
        let at = self.recipe_now(now);
        let (claim, began) = self.change_recipe_run(|run| {
            let was_armed = run.phase() == RunPhase::Armed;
            let (claim, _) = run.flow_started_claim(kind, at);
            (claim, was_armed && run.phase() != RunPhase::Armed)
        })?;
        // A steam that may be a purge hasn't begun the run yet.
        if claim.is_some() && began {
            self.recipe_take_dose_reading();
        }
        self.recipe_brew_began(out);
        claim
    }

    /// The run begins: the cup's unspent dose reading is its own.
    pub(crate) fn recipe_take_dose_reading(&mut self) {
        self.user_session.recipe_reading_seq = self.run_reading_seq();
        self.drop_replaced_brew_dose();
    }

    pub(crate) fn recipe_shot_lost(&mut self, now: Duration) {
        if let Some(claim) = self.recipe_shot_claim.take() {
            self.recipe_lose_claim(&claim);
            self.seal_recipe_handoff(now);
        }
    }

    fn recipe_lose_claim(&mut self, claim: &de1_domain::FlowClaim) {
        let Some((previous, open)) = self.change_recipe_run(|run| {
            let previous = run.open_projection().and_then(|open| {
                open.shots
                    .into_iter()
                    .find(|owner| &owner.link == claim.run_ref())
            });
            run.flow_lost_claimed(claim, MachineSession::Shot);
            (previous, run.open_projection())
        }) else {
            return;
        };
        // Losing a first shot has no previous row to reconcile. Losing a
        // redo clears that step's positive result, but the old physical row
        // still exists and stays linked to this run.
        if !self.read_only
            && let Some(owner) = previous
            && let Some(open) = open
            && !open.shots.contains(&owner)
        {
            let change = RecipeSessionChange {
                run_id: open.run_id,
                events: Vec::new(),
                open_run: None,
                session_json: String::new(),
                released_shots: vec![OwnerRelease::Unconfirmed { owner }],
                summary_row: None,
                brew_debit: None,
                session_only: false,
                brew_draft: None,
                run_only_if_no_rows: false,
                note: None,
            };
            self.queue_session_handoff(change);
        }
    }

    /// Apply the old physical completion before accepting a new start. The
    /// same eventual row ID is used for attribution and later assembly.
    /// Return whether the recipe owns the cup (not a per-shot CupEnded).
    pub(crate) fn recipe_shot_finalized(
        &mut self,
        disposition: ShotDisposition,
        now: Duration,
        out: &mut CoreOutput,
    ) -> bool {
        #[cfg(test)]
        let mint = self.recipe_shot_mint;
        #[cfg(not(test))]
        let mint = de1_domain::new_shot_id;
        self.recipe_shot_finalized_with(disposition, now, out, mint)
    }

    fn recipe_shot_finalized_with(
        &mut self,
        disposition: ShotDisposition,
        now: Duration,
        out: &mut CoreOutput,
        mint: impl FnOnce() -> String,
    ) -> bool {
        if self.read_only {
            self.recipe_shot_lost(now);
            return false;
        }
        let Some(claim) = self.recipe_shot_claim.take() else {
            let owns_cup = self.user_session.recipe_attribution
                && !self.read_only
                && !self.recipe_close_waits()
                && self.user_session.recipe_run.as_ref().is_some_and(|r| {
                    matches!(
                        r.phase(),
                        RunPhase::Armed | RunPhase::Running | RunPhase::Paused
                    )
                });
            if owns_cup {
                self.cup_recipe_shot_completed(false, None, now, out);
            }
            return owns_cup;
        };
        let Some(shot) = self.pending_shot.as_ref() else {
            self.recipe_lose_claim(&claim);
            self.cup_recipe_shot_completed(false, None, now, out);
            return true;
        };
        let at = self.recipe_now(now);
        let Some(run) = self.user_session.recipe_run.as_ref() else {
            return false;
        };
        if shot.record.samples.is_empty() || disposition == ShotDisposition::SkipCleaning {
            self.recipe_lose_claim(&claim);
            self.cup_recipe_shot_completed(false, None, now, out);
            return true;
        }
        let Some(shot) = self.pending_shot.take() else {
            return false;
        };
        let id = mint();
        let recipe_name = run.doc().name.clone();
        let previous_profile = run.doc().steps.iter().any(|step| {
            step.id == claim.run_ref().step_id
                && matches!(&step.kind, StepKind::Shot(settings)
                    if matches!(&settings.profile, ProfileChoice::Profile { id, .. }
                        if shot.as_run.as_ref().is_some_and(|ran| ran.profile.id != *id)))
        });
        let before = run.open_projection();
        let end = FlowEnd {
            kind: MachineSession::Shot,
            id: id.clone(),
            kept: disposition == ShotDisposition::Record,
            ran_s: Some(shot.record.duration.as_secs_f32()),
            weighed_g: shot.final_weight,
            finish_measured_c: None,
            steam_ran: None,
            previous_profile,
            started_ms: claim.started_ms(),
        };
        let mut events = self
            .change_recipe_run(|run| run.flow_ended_claimed(&claim, &end, at))
            .unwrap_or_default();
        let counted = events
            .iter()
            .any(|e| matches!(e, RunEvent::FlowCounted { flow_id, .. } if *flow_id == id));
        self.follow_shot_recorded(&claim, &id, counted);
        let replaced_shots = replaced_shots(before, &events, &id);
        let brew_summary = live_brew_summary(
            &mut events,
            self.user_session.recipe_brew_selections.as_ref(),
        );
        let reading_seq = self.recipe_shot_reading();
        let discard_at_stop =
            (disposition == ShotDisposition::DiscardAborted).then(|| DiscardedRecipeShot {
                id: id.clone(),
                run_id: claim.run_ref().run_id.clone(),
                at_stop: self.recipe_cup_at_stop(),
                reading_seq,
            });
        let ended = events
            .iter()
            .any(|event| matches!(event, RunEvent::CupEnded));
        // Claim provenance now, before a next physical start can see/reuse
        // this grind or make a different dose claim. Legacy taking remains
        // unchanged. An aborted pull releases the exact old claim.
        if let Some(at) = self.pending_grind_ended_at.take() {
            self.claim_taken_grind(&id, at);
        }
        self.dose_shot_taken(&id);
        if disposition == ShotDisposition::DiscardAborted {
            self.release_shot_grind(&id);
            let release = self.release_shot_dose(&id, duration_to_ms(now));
            out.events.extend(release.events);
            out.commands.extend(release.commands);
        }
        let spent = reading_seq.filter(|_| disposition == ShotDisposition::Record);
        self.cup_recipe_shot_completed(ended, spent, now, out);
        self.refresh_armed_recipe_brew_selections();
        let flow_cal_draft = self.take_flow_cal_shot_draft();
        let capture_id = self.next_recipe_capture_id();
        let revision = self.recipe_number_next(&claim.run_ref().run_id);
        self.pending_recipe_handoffs
            .push_back(PendingRecipeHandoff::Shot(Box::new(PendingRecipeShot {
                capture_id,
                completed: shot,
                flow_cal_draft,
                id,
                recipe_name,
                disposition,
                events,
                session_json: String::new(),
                open_run: None,
                replaced_shots,
                brew_summary,
                discard_at_stop,
                revision,
            })));
        true
    }

    /// Queue a rowless change under a fresh native identity, and on the
    /// write-behind route its number (X66).
    pub(crate) fn queue_session_handoff(&mut self, change: RecipeSessionChange) {
        let revision = self.recipe_number_next(&change.run_id);
        self.pending_recipe_handoffs
            .push_back(PendingRecipeHandoff::Session(
                Box::new(change),
                de1_domain::new_handoff_id(),
                revision,
            ));
    }

    /// The next number in the store's order, on the write-behind route: the
    /// same lineage as the last, or a new one named after `run_id` when the
    /// store has none yet, as the store numbers them.
    pub(crate) fn recipe_number_next(&mut self, run_id: &str) -> Option<CaptureRevision> {
        let route = self.recipe_write_behind.as_mut()?;
        let next = route.last.as_ref().map_or_else(
            || CaptureRevision {
                authority: route.authority.clone(),
                lineage: run_id.to_owned(),
                revision: 1,
            },
            |last| CaptureRevision {
                revision: last.revision + 1,
                ..last.clone()
            },
        );
        route.last = Some(next.clone());
        Some(next)
    }

    /// Whether the write-behind route is open (X66).
    #[must_use]
    pub fn recipe_write_behind(&self) -> bool {
        self.recipe_write_behind.is_some()
    }

    /// The shell hasn't stored shot `id` yet.
    pub(crate) fn recipe_shot_waits(&self, id: &str) -> bool {
        self.pending_recipe_handoffs
            .iter()
            .any(|p| matches!(p, PendingRecipeHandoff::Shot(shot) if shot.id == id))
    }

    /// How many entries wait in the core's queue (X66). The shell adds its
    /// inbox entries not yet written: an entry leaves this queue when the
    /// shell has stored it, so it is never counted twice.
    #[must_use]
    pub fn recipe_waiting(&self) -> u32 {
        u32::try_from(self.pending_recipe_handoffs.len()).unwrap_or(u32::MAX)
    }

    /// The shell's word after each round of writes (X66): whether they keep
    /// failing, and how many wait. While they fail no recipe arms and no
    /// recipe Start goes to the machine, each refused with the waiting line.
    /// Back to "ok" when the route opens again.
    pub fn recipe_set_saves_failing(&mut self, failing: bool, waiting: u32) {
        if let Some(route) = self.recipe_write_behind.as_mut() {
            route.failing = failing.then_some(waiting.max(1));
        }
    }

    /// The refusal while saves keep failing (X66), if they do.
    #[must_use]
    pub(crate) fn recipe_saves_refusal(&self) -> Option<String> {
        let waiting = self.recipe_write_behind.as_ref()?.failing?;
        recipe_waiting_line(waiting)
    }

    /// A change that edits stored rows (detach, keep) goes straight to the
    /// store under the shell's cut, so nothing may wait ahead of it there
    /// (X66): refused, not kept waiting.
    pub(crate) fn recipe_nothing_waiting(&self) -> Result<(), RecipeActionError> {
        if self.pending_recipe_handoffs.is_empty() {
            Ok(())
        } else {
            Err(RecipeActionError::refused(STILL_SAVING))
        }
    }

    /// Open the write-behind route (X66) from the store's identity and its
    /// last checkpoint, once the shell's inbox is fully written: the next
    /// number follows the store's, and the run comes back as the store has
    /// it. A checkpoint with no attributed run opens the route with none.
    /// What the resumed run's close changes is queued as the first entry.
    ///
    /// # Errors
    /// Not a fresh local session, a checkpoint of another identity, or a run
    /// that can't be resumed (nothing changes: the route stays closed).
    pub fn recipe_open_route(
        &mut self,
        authority: CaptureAuthority,
        checkpoint: Option<&CaptureCheckpoint>,
        at: RunNow,
    ) -> Result<(), String> {
        if self.read_only
            || self.user_session.recipe_attribution
            || self.user_session.recipe_run.is_some()
            || !self.pending_recipe_handoffs.is_empty()
            || authority.epoch.trim().is_empty()
        {
            return Err("The route opens on a fresh local session".into());
        }
        if checkpoint.is_some_and(|c| {
            c.stamp.authority != authority
                || c.stamp.lineage.trim().is_empty()
                || c.stamp.revision == 0
        }) {
            return Err("Local recipe checkpoint authority or revision changed".into());
        }
        let resumable = checkpoint.filter(|c| {
            serde_json::from_str::<Value>(&c.session_json).is_ok_and(|v| {
                v.get("attributed").and_then(Value::as_bool) == Some(true)
                    && v.get("run").is_some_and(|r| !r.is_null())
            })
        });
        self.recipe_write_behind = Some(WriteBehind {
            authority,
            last: checkpoint.map(|c| c.stamp.clone()),
            failing: None,
        });
        let resumed = match resumable {
            Some(c) => self.recipe_resume_local(c, &c.stamp, at),
            None => Ok(None),
        };
        match resumed {
            Ok(change) => {
                self.capture_owner = CaptureOwner::Local;
                if let Some(change) = change {
                    self.queue_session_handoff(change);
                }
                Ok(())
            }
            Err(e) => {
                self.recipe_write_behind = None;
                Err(e)
            }
        }
    }

    fn next_recipe_capture_id(&mut self) -> u32 {
        self.recipe_capture_seq = self.recipe_capture_seq.wrapping_add(1).max(1);
        self.recipe_capture_seq
    }

    /// Attribution belongs to the local route: set together, so a retired
    /// route never leaves an attributed core behind.
    fn attribute_locally(&mut self) {
        self.capture_owner = CaptureOwner::Local;
        self.user_session.recipe_attribution = true;
    }

    /// The identity `ShotCompleted` carries: the attributed shot this
    /// completion just queued, else, under local capture, the claimless
    /// recordable shot it queues as unowned, whatever the FIFO holds. The
    /// shell's consumer may be blocked on an earlier head; the one-shot
    /// ordinary slot would let the next completion replace this one. Its
    /// grind and dose claims are made now, before a later start can reuse
    /// them, as the ordinary take would. `None` (no local capture, a
    /// cleaning run, or no telemetry) leaves the ordinary
    /// `take_stored_shot` path unchanged.
    pub(crate) fn recipe_completion_capture(
        &mut self,
        capture_before: u32,
        disposition: ShotDisposition,
        now: Duration,
    ) -> Option<u32> {
        if self.recipe_capture_seq != capture_before {
            return Some(self.recipe_capture_seq);
        }
        if !self.recipe_local_capture_active()
            || disposition == ShotDisposition::SkipCleaning
            || self
                .pending_shot
                .as_ref()
                .is_none_or(|shot| shot.record.samples.is_empty())
        {
            return None;
        }
        let completed = self.pending_shot.take()?;
        #[cfg(test)]
        let id = (self.recipe_shot_mint)();
        #[cfg(not(test))]
        let id = de1_domain::new_shot_id();
        if let Some(at) = self.pending_grind_ended_at.take() {
            self.claim_taken_grind(&id, at);
        }
        self.dose_shot_taken(&id);
        let flow_cal_draft = self.take_flow_cal_shot_draft();
        let capture_id = self.next_recipe_capture_id();
        self.pending_recipe_handoffs
            .push_back(PendingRecipeHandoff::Unowned(Box::new(
                PendingUnownedShot {
                    capture_id,
                    completed,
                    flow_cal_draft,
                    id,
                    checkpoint: None,
                },
            )));
        // An unowned shot carries no session. Under an attributed run its
        // completion's cup change is checkpointed by a native head right
        // behind it, sealed now: in the FIFO, never stored by the shell
        // after the fact (#1040 review 4).
        if !self.read_only
            && self.user_session.recipe_attribution
            && let Some(run) = self.user_session.recipe_run.as_ref()
        {
            let change = RecipeSessionChange {
                run_id: run.run_id().to_owned(),
                events: vec![],
                open_run: None,
                session_json: String::new(),
                released_shots: vec![],
                summary_row: None,
                brew_debit: None,
                session_only: true,
                brew_draft: None,
                run_only_if_no_rows: false,
                note: None,
            };
            self.queue_session_handoff(change);
            self.seal_recipe_handoff(now);
            let checkpoint = self
                .pending_recipe_handoffs
                .back()
                .map(|p| p.id().to_owned());
            if let Some(PendingRecipeHandoff::Unowned(shot)) =
                self.pending_recipe_handoffs.iter_mut().rev().nth(1)
            {
                shot.checkpoint = checkpoint;
            }
        }
        Some(capture_id)
    }

    /// Freeze the checkpoint after the cup and any held dose reading have
    /// transitioned, still before a next physical start in this output.
    pub(crate) fn seal_recipe_handoff(&mut self, now: Duration) {
        if self
            .pending_recipe_handoffs
            .back()
            .is_some_and(|p| !p.sealed())
        {
            let at = self.recipe_now(now);
            let checkpoint = self.session_state_json(at.mono_ms, at.wall_ms);
            let open_run = self
                .user_session
                .recipe_run
                .as_ref()
                .and_then(RecipeRun::open_projection);
            if let Some(pending) = self.pending_recipe_handoffs.back_mut() {
                pending.seal(checkpoint, open_run);
            }
        }
    }

    /// The sealed FIFO head as one durable inbox entry, without taking it.
    /// A physical head needs the context kept for its own completion
    /// (`capture_id`); a session head takes none. Replay and mirror
    /// contexts never consume a live completion. Nothing here changes the
    /// core: the head leaves the FIFO only through [`Self::recipe_ack_entry`],
    /// after the shell has stored this exact entry durably.
    #[must_use]
    pub fn recipe_head_entry(
        &self,
        capture_id: Option<u32>,
        ctx: Option<&ShotCaptureContext>,
    ) -> Option<RecipeCaptureEntry> {
        let head = self
            .pending_recipe_handoffs
            .front()
            .filter(|p| p.sealed())?;
        if head.capture_id() != capture_id || ctx.is_some_and(|c| c.replay || c.mirror_copy) {
            return None;
        }
        match (head, ctx) {
            (PendingRecipeHandoff::Shot(pending), Some(ctx)) => {
                let mut assemble = ctx.clone();
                assemble.id = Some(pending.id.clone());
                let mut shot =
                    de1_domain::assemble_stored_shot(pending.completed.clone(), assemble)?;
                if let Some(run_ref) = pending.events.iter().find_map(|event| match event {
                    RunEvent::FlowCounted { flow_id, run_ref } if flow_id == &shot.id => {
                        Some(run_ref)
                    }
                    _ => None,
                }) {
                    shot.run = Some(run_ref.clone());
                    shot.recipe_name = Some(pending.recipe_name.clone());
                }
                Some(RecipeCaptureEntry::Shot {
                    v: CAPTURE_ENTRY_VERSION,
                    id: pending.id.clone(),
                    capture_id: pending.capture_id,
                    ctx: ctx.clone(),
                    capture: Box::new(RecipeCapturedShot {
                        shot,
                        disposition: pending.disposition,
                        events: pending.events.clone(),
                        session_json: pending.session_json.clone(),
                        open_run: pending.open_run.clone(),
                        replaced_shots: pending.replaced_shots.clone(),
                        summary_row: None,
                        brew_debit: None,
                        component_debit: None,
                        pending_brew_summary: pending.brew_summary.clone(),
                        was_discarded: pending.disposition == ShotDisposition::DiscardAborted,
                        ground_planned: false,
                        discard_at_stop: pending.discard_at_stop.clone(),
                    }),
                    revision: pending.revision.clone(),
                })
            }
            (PendingRecipeHandoff::Unowned(pending), Some(ctx)) => {
                let mut assemble = ctx.clone();
                assemble.id = Some(pending.id.clone());
                let shot = de1_domain::assemble_stored_shot(pending.completed.clone(), assemble)?;
                Some(RecipeCaptureEntry::Unowned {
                    v: CAPTURE_ENTRY_VERSION,
                    id: pending.id.clone(),
                    capture_id: pending.capture_id,
                    ctx: ctx.clone(),
                    shot: Box::new(shot),
                })
            }
            (PendingRecipeHandoff::Session(change, id, revision), None) => {
                Some(RecipeCaptureEntry::Session {
                    v: CAPTURE_ENTRY_VERSION,
                    id: id.clone(),
                    change: change.clone(),
                    revision: revision.clone(),
                })
            }
            _ => None,
        }
    }

    /// The checkpoint head queued with the unowned shot at the front, as its
    /// entry, once sealed: the shell stores the shot and this entry in one
    /// durable write and releases both together (#1047 R4), so a kill can
    /// never keep the shot and lose its checkpoint.
    #[must_use]
    pub fn recipe_head_companion(&self) -> Option<RecipeCaptureEntry> {
        let mut queued = self.pending_recipe_handoffs.iter();
        let Some(PendingRecipeHandoff::Unowned(shot)) = queued.next() else {
            return None;
        };
        let want = shot.checkpoint.as_deref()?;
        match queued.next()? {
            PendingRecipeHandoff::Session(change, id, revision)
                if id == want && !change.session_json.is_empty() =>
            {
                Some(RecipeCaptureEntry::Session {
                    v: CAPTURE_ENTRY_VERSION,
                    id: id.clone(),
                    change: change.clone(),
                    revision: revision.clone(),
                })
            }
            _ => None,
        }
    }

    /// Release the head and its companion checkpoint together, once the
    /// shell holds both durably. Nothing is released unless both are exactly
    /// the entries the core gives now.
    ///
    /// # Errors
    /// No companion is queued, or either entry differs.
    pub fn recipe_ack_pair(
        &mut self,
        entry: &RecipeCaptureEntry,
        companion: &RecipeCaptureEntry,
    ) -> Result<(), String> {
        let value = |e: &RecipeCaptureEntry| serde_json::to_value(e).map_err(|e| e.to_string());
        let want = self
            .recipe_head_companion()
            .ok_or("No checkpoint is queued with the recipe head")?;
        let (capture_id, ctx) = entry.key();
        let head = self
            .recipe_head_entry(capture_id, ctx)
            .ok_or("The recipe head is not that entry's completion")?;
        if value(&want)? != value(companion)? || value(&head)? != value(entry)? {
            return Err("The stored entries do not match the recipe head".into());
        }
        self.recipe_ack_entry(entry)?;
        self.recipe_ack_entry(companion)
    }

    /// Let the head go once the shell holds `entry` durably: it must be
    /// exactly the entry [`Self::recipe_head_entry`] gives for that head
    /// now. Its flow-calibration draft is stored with the same row here,
    /// once, as the take did.
    ///
    /// # Errors
    /// The head changed, or `entry` is not this head's entry.
    pub fn recipe_ack_entry(&mut self, entry: &RecipeCaptureEntry) -> Result<(), String> {
        let (capture_id, ctx) = entry.key();
        let head = self
            .recipe_head_entry(capture_id, ctx)
            .ok_or("The recipe head is not that entry's completion")?;
        let same = serde_json::to_value(&head).map_err(|e| e.to_string())?
            == serde_json::to_value(entry).map_err(|e| e.to_string())?;
        if !same {
            return Err("The stored entry does not match the recipe head".into());
        }
        let draft = match self.pending_recipe_handoffs.pop_front() {
            Some(PendingRecipeHandoff::Shot(p)) => p.flow_cal_draft,
            Some(PendingRecipeHandoff::Unowned(p)) => p.flow_cal_draft,
            Some(PendingRecipeHandoff::Session(..)) | None => None,
        };
        match entry {
            RecipeCaptureEntry::Shot { ctx, capture, .. } => {
                self.flow_cal_shot_stored_with_draft(&capture.shot, ctx, draft);
            }
            RecipeCaptureEntry::Unowned { ctx, shot, .. } => {
                self.flow_cal_shot_stored_with_draft(shot, ctx, draft);
            }
            RecipeCaptureEntry::Session { .. } => {}
        }
        Ok(())
    }

    /// Take the oldest attributed capture on its completion event: its
    /// inbox entry, acknowledged at once. A later completion cannot
    /// replace or relabel a captured payload that hasn't been taken, a
    /// legacy row-only take cannot consume it, and replay/mirror contexts
    /// cannot consume a live attribution.
    pub fn take_recipe_captured_shot(
        &mut self,
        ctx: ShotCaptureContext,
    ) -> Option<RecipeCapturedShot> {
        // A numbered entry goes only through the inbox's take, which keeps
        // its number (X66).
        if self.recipe_write_behind.is_some() {
            return None;
        }
        let capture_id = match self.pending_recipe_handoffs.front()? {
            PendingRecipeHandoff::Shot(p) => p.capture_id,
            _ => return None,
        };
        let entry = self.recipe_head_entry(Some(capture_id), Some(&ctx))?;
        self.recipe_ack_entry(&entry).ok()?;
        match entry {
            RecipeCaptureEntry::Shot { capture, .. } => Some(*capture),
            _ => None,
        }
    }

    /// Drain a rowless ownership release in the same chronological queue
    /// as shot captures. Neither take can skip a different kind at its head.
    /// Callers must commit and acknowledge each handoff in order.
    pub fn take_recipe_session_change(&mut self) -> Option<RecipeSessionChange> {
        if self.recipe_write_behind.is_some() {
            return None;
        }
        let entry = self.recipe_head_entry(None, None)?;
        self.recipe_ack_entry(&entry).ok()?;
        match entry {
            RecipeCaptureEntry::Session { change, .. } => Some(*change),
            _ => None,
        }
    }

    /// Take the unowned head named by its completion identity, assembled
    /// as the ordinary take would (the native id, not the shell's). The
    /// shell records it on its ordinary row path; it changes no run.
    pub fn take_recipe_unowned_shot(
        &mut self,
        capture_id: u32,
        ctx: ShotCaptureContext,
    ) -> Option<StoredShot> {
        if !matches!(
            self.pending_recipe_handoffs.front(),
            Some(PendingRecipeHandoff::Unowned(_))
        ) {
            return None;
        }
        let entry = self.recipe_head_entry(Some(capture_id), Some(&ctx))?;
        self.recipe_ack_entry(&entry).ok()?;
        match entry {
            RecipeCaptureEntry::Unowned { shot, .. } => Some(*shot),
            _ => None,
        }
    }

    /// Exact live detach of a positively owned shot. A stale, closed or
    /// non-shot offer is not this contract (closed history has its existing
    /// detach API). No machine commands or new row are generated.
    ///
    /// # Errors
    /// Not a current active shot offer, physical flow busy, or pending
    /// captures still waiting to be drained.
    pub fn recipe_detach_active_shot(
        &mut self,
        action: &RunAction,
        shot_id: &str,
        now_ms: u64,
    ) -> Result<RecipeSessionChange, RecipeActionError> {
        if !self.user_session.recipe_attribution
            || self.read_only
            || action.action != RunActionKind::Detach
        {
            return Err("Not a live recipe detach".into());
        }
        if self.recipe_write_behind.is_some() {
            self.recipe_nothing_waiting()?;
        } else if !self.pending_recipe_handoffs.is_empty() {
            return Err(RecipeActionError::refused(
                "Drain the earlier recipe capture first",
            ));
        }
        // A flow on the DE1 says which ("Finish steaming first").
        if let Some(lock) = self
            .pick_lock()
            .filter(|lock| lock.reason != PickLockReason::Brew)
        {
            return Err(RecipeActionError::refused(lock.note));
        }
        let run = self
            .user_session
            .recipe_run
            .as_ref()
            .ok_or_else(|| RecipeActionError::refused("No active recipe"))?;
        let open = run
            .open_projection()
            .filter(|open| open.run_id == action.run_id)
            .ok_or_else(|| RecipeActionError::refused("That run has ended"))?;
        let owner = open
            .shots
            .into_iter()
            .find(|owner| {
                owner.id == shot_id
                    && Some(owner.link.step_id.as_str()) == action.step_id.as_deref()
            })
            .ok_or_else(|| {
                RecipeActionError::refused("No matching positive shot owner at that step")
            })?;
        let now = self.clock.max(ms_to_duration(now_ms));
        let at = self.recipe_now(now);
        let recipe_name = run.doc().name.clone();
        let mut candidate = run.clone();
        let events = candidate.action(action, at);
        if !events.iter().any(|event| {
            matches!(event, RunEvent::Detached { run_id, step_id, flow_id: Some(id), closed: false }
            if run_id == &owner.link.run_id && step_id == &owner.link.step_id && id == &owner.id)
        }) {
            let message = events
                .iter()
                .find_map(|event| match event {
                    RunEvent::Refused { message } => Some(message.as_str()),
                    _ => None,
                })
                .unwrap_or("That shot is no longer detachable");
            return Err(RecipeActionError::refused(message));
        }
        let open_run = candidate.open_projection();
        self.set_recipe_run(Some(candidate));
        self.clock = now;
        Ok(RecipeSessionChange {
            run_id: owner.link.run_id.clone(),
            events,
            open_run,
            session_json: self.session_state_json(at.mono_ms, at.wall_ms),
            released_shots: vec![OwnerRelease::Detach { owner, recipe_name }],
            summary_row: None,
            brew_debit: None,
            session_only: false,
            brew_draft: None,
            run_only_if_no_rows: false,
            note: None,
        })
    }

    /// Keep the exact discarded capture after all. Re-match it in the same
    /// live run; the actual ID and telemetry never change. If that run has
    /// moved on or another physical flow owns the boundary, the already
    /// captured row is a plain kept shot, not a new recipe owner. A linked
    /// result must be committed with its checkpoint; ordinary fallback is
    /// allowed only when this transition has no link.
    /// Not yet bound to either shell.
    ///
    /// # Errors
    /// The capture is not this live discard, or earlier handoffs need draining.
    pub fn recipe_shot_kept(
        &mut self,
        capture: &mut RecipeCapturedShot,
        now_ms: u64,
    ) -> Result<CoreOutput, String> {
        let discard = capture
            .discard_at_stop
            .as_ref()
            .ok_or("No discarded recipe capture")?;
        if capture.disposition != ShotDisposition::DiscardAborted
            || !capture.ground_planned
            || capture.shot.id != discard.id
            || capture.shot.run.is_some()
            || capture.shot.replay
            || capture.shot.mirror_copy
            || self.read_only
        {
            return Err("Not the original live discarded shot".into());
        }
        if self.recipe_write_behind.is_some() && !self.pending_recipe_handoffs.is_empty() {
            return Err(STILL_SAVING.into());
        }
        if !self.pending_recipe_handoffs.is_empty() {
            return Err("Drain the earlier recipe capture first".into());
        }
        let physical_busy = self
            .pick_lock()
            .is_some_and(|lock| lock.reason != PickLockReason::Brew);
        let now = self.clock.max(ms_to_duration(now_ms));
        let at = self.recipe_now(now);
        let mut out = CoreOutput::default();
        let mut events = Vec::new();
        let mut before = None;
        let mut recipe_name = None;
        if !physical_busy
            && self.user_session.recipe_attribution
            && let Some(run) = self.user_session.recipe_run.as_ref()
            && run.run_id() == discard.run_id
        {
            before = run.open_projection();
            recipe_name = Some(run.doc().name.clone());
            events = self
                .change_recipe_run(|run| run.shot_kept(&capture.shot.id, at))
                .unwrap_or_default();
            self.report_left_start(&mut out);
        }
        let link = events.iter().find_map(|event| match event {
            RunEvent::FlowCounted { flow_id, run_ref } if flow_id == &capture.shot.id => {
                Some(run_ref.clone())
            }
            _ => None,
        });
        let (at_stop, reading_seq) = (discard.at_stop, discard.reading_seq);
        capture.pending_brew_summary = live_brew_summary(
            &mut events,
            self.user_session.recipe_brew_selections.as_ref(),
        );
        capture.disposition = ShotDisposition::Record;
        capture.discard_at_stop = None;
        capture.events = events;
        capture.replaced_shots = replaced_shots(before, &capture.events, &capture.shot.id);
        if let Some(link) = link {
            capture.shot.run = Some(link);
            capture.shot.recipe_name = recipe_name;
            self.clock = now;
            if let Some(seq) = reading_seq {
                let o = self.cup_spend_reading(seq, now);
                out.events.extend(o.events);
                out.commands.extend(o.commands);
            }
            if capture
                .events
                .iter()
                .any(|event| matches!(event, RunEvent::CupEnded))
            {
                self.cup_recipe_end_at(at_stop, now, &mut out);
            }
            self.refresh_armed_recipe_brew_selections();
            capture.open_run = self
                .user_session
                .recipe_run
                .as_ref()
                .and_then(RecipeRun::open_projection);
            capture.session_json = self.session_state_json(at.mono_ms, at.wall_ms);
        } else {
            // No attribution changed. The shell may keep this ordinary row,
            // but must not commit a stale physical-end recipe checkpoint.
            capture.open_run = None;
            capture.session_json.clear();
        }
        Ok(out)
    }

    /// Why a recipe can't arm now, if it can't: a flow on the DE1 (its
    /// note, "Finish steaming first"), or a recipe already running. An
    /// expected refusal: it changes nothing, and the shell shows it.
    #[must_use]
    pub fn recipe_arm_refusal(&self) -> Option<String> {
        match self.pick_lock() {
            Some(lock) if lock.reason != PickLockReason::Brew => Some(lock.note),
            Some(_) => Some("Finish the current recipe first".to_owned()),
            None if self
                .user_session
                .recipe_run
                .as_ref()
                .is_some_and(|run| matches!(run.phase(), RunPhase::Running | RunPhase::Paused)) =>
            {
                Some("Finish the current recipe first".to_owned())
            }
            None => self.recipe_saves_refusal(),
        }
    }

    /// What runs on the DE1, a shot still settling its result included: the
    /// run takes no input until it is over. A start only asked for, and a
    /// hand clock, are none.
    pub(crate) fn flow_lock(&self) -> Option<PickLock> {
        self.pick_lock()
            .filter(|lock| lock.reason != PickLockReason::Brew)
    }

    /// Whether any selection may change right now. A hand clock locks only
    /// once started; an armed or parked recipe does not. Physical machine
    /// activity always wins, including a shot still settling its result.
    #[must_use]
    pub fn pick_lock(&self) -> Option<PickLock> {
        let machine_mode = self
            .last_state
            .and_then(|state| ActiveMode::of(state.state));
        let reason = match machine_mode {
            Some(mode) => mode_lock(mode),
            None if self.shot_started.is_some() || self.post_shot_settle.is_some() => {
                PickLockReason::Shot
            }
            None if !self.recipe_close_waits()
                && self.user_session.recipe_run.as_ref().is_some_and(|run| {
                    run.current_index()
                        .and_then(|i| run.doc().steps.get(i))
                        .is_some_and(|step| step.group() == StepGroup::Hand)
                }) =>
            {
                PickLockReason::Brew
            }
            None => return None,
        };
        Some(PickLock {
            reason,
            note: reason.message().to_owned(),
        })
    }

    /// The runner's view, without a shell-side clock or step state machine.
    #[must_use]
    pub fn recipe_run_view(&self) -> Option<RecipeRunView> {
        self.user_session.recipe_run.as_ref().map(|r| {
            let view = RecipeRunView {
                armed_by: self.recipe_armed_by(r.run_id()),
                scale_note: self.run_scale_state().map(|s| r.dose_scale_note(s)),
                flow_running: self.flow_lock().is_some(),
                ..r.view_with_previews(self.recipe_now(self.clock), self.recipe_shot_previews())
            };
            if !self.recipe_close_waits() {
                return RecipeRunView {
                    water_follow: self.water_follow_view(&view, r.doc(), r.units()),
                    ..view
                };
            }
            // Deactivated, only its close waiting for End or Mark done: it
            // holds nothing and is no longer in progress.
            RecipeRunView {
                phase: RunPhase::Ended,
                holds: RunHolds::default(),
                next_wake_ms: None,
                ..view
            }
        })
    }

    /// What the recipe currently holds. The compatibility facade still has
    /// its legacy idle-sleep policy until unified attribution is wired.
    #[must_use]
    pub fn run_holds(&self) -> RunHolds {
        if self.recipe_close_waits() {
            return RunHolds::default();
        }
        self.user_session
            .recipe_run
            .as_ref()
            .map_or_else(RunHolds::default, RecipeRun::holds)
    }

    /// Persist the cup and the run together. The run snapshot deliberately
    /// excludes series; neither a timer tick nor a sample is a storage write.
    pub fn session_state_json(&self, now_mono_ms: u64, now_wall_ms: u64) -> String {
        let at = RunNow {
            mono_ms: now_mono_ms,
            wall_ms: now_wall_ms,
        };
        let mut cup = self.user_session.cup.clone();
        cup.last_ended = None;
        let snapshot = SessionSnapshot {
            v: SESSION_VERSION,
            cup,
            run: self
                .user_session
                .recipe_run
                .as_ref()
                .map(|r| r.snapshot(at)),
            attributed: self.user_session.recipe_attribution,
            recipe_reading_seq: self.user_session.recipe_reading_seq,
            recipe_brew_selections: self.user_session.recipe_brew_selections.clone(),
            recipe_shot_profiles: self.user_session.recipe_shot_profiles.clone(),
            recipe_armed_by: self.user_session.recipe_armed_by.clone(),
            recipe_prepared: self.recipe_prepared_record(),
            recipe_close_pending: self.user_session.recipe_close_pending.clone(),
        };
        serde_json::to_string(&snapshot).unwrap_or_else(|_| "null".to_owned())
    }

    /// Arm the runner locally, after preparing the actual writable history
    /// authority. It sends no grinder settings or physical machine
    /// commands, and with no frozen profiles prepares no Shot step (see
    /// [`recipe_attributed_arm_with_profiles`](Self::recipe_attributed_arm_with_profiles)).
    /// The trusted caller must coordinate the returned checkpoint with the
    /// exact current receipt before exposing the run to live input.
    ///
    /// # Errors
    /// Remote/read-only core, malformed authority, recipe blocked from
    /// running, physical or running session lock, or earlier handoffs.
    pub fn recipe_attributed_arm(
        &mut self,
        doc: RecipeDoc,
        arm: RunArm,
        facts: &RecipeFacts,
        authority: &CaptureAuthority,
        at: RunNow,
    ) -> Result<RecipeSessionChange, String> {
        self.recipe_attributed_arm_with_profiles(doc, arm, BTreeMap::new(), facts, authority, at)
    }

    /// [`recipe_attributed_arm`](Self::recipe_attributed_arm), with the
    /// profile each Shot step runs, resolved by the caller and frozen for
    /// the run (§3.5): step id → body. From the next drive the core prepares
    /// each Shot step itself (§3.6, `shot_prepare`). A step without a body is
    /// not prepared.
    ///
    /// # Errors
    /// As [`recipe_attributed_arm`](Self::recipe_attributed_arm), and a
    /// body for no Shot step of `doc`, or for another profile than the one
    /// the step names.
    pub fn recipe_attributed_arm_with_profiles(
        &mut self,
        doc: RecipeDoc,
        arm: RunArm,
        shot_profiles: BTreeMap<String, de1_domain::CremaProfile>,
        facts: &RecipeFacts,
        authority: &CaptureAuthority,
        at: RunNow,
    ) -> Result<RecipeSessionChange, String> {
        self.recipe_arm_from(doc, arm, shot_profiles, facts, authority, at, None)
    }

    /// The arm, local or headless (`source`, §3.8).
    #[allow(clippy::too_many_arguments)]
    fn recipe_arm_from(
        &mut self,
        doc: RecipeDoc,
        mut arm: RunArm,
        shot_profiles: BTreeMap<String, de1_domain::CremaProfile>,
        facts: &RecipeFacts,
        authority: &CaptureAuthority,
        at: RunNow,
        source: Option<de1_domain::HeadlessSource>,
    ) -> Result<RecipeSessionChange, String> {
        shot_prepare::check_shot_profiles(&doc, &shot_profiles)?;
        // On the write-behind route the arm queues behind what waits (X66).
        if self.read_only
            || authority.epoch.trim().is_empty()
            || (self.recipe_write_behind.is_none() && !self.pending_recipe_handoffs.is_empty())
            || self
                .recipe_write_behind
                .as_ref()
                .is_some_and(|route| &route.authority != authority)
        {
            return Err("Recipe arm requires the local history authority".into());
        }
        if let Some(refusal) = self.recipe_arm_refusal() {
            return Err(refusal);
        }
        if let Some(issue) = validate_recipe(&doc, facts)
            .into_iter()
            .find(|issue| issue.tier != IssueTier::Info)
        {
            return Err(issue.text);
        }
        // A new arm has no component results to carry from the old cup.
        arm.cup.poured.clear();
        let now = self.clock.max(ms_to_duration(at.mono_ms));
        self.note_wall_clock(now, at.wall_ms);
        self.clock = now;
        self.attribute_locally();
        self.user_session.recipe_reading_seq = None;
        self.user_session.recipe_brew_selections = doc
            .brew
            .as_ref()
            .map(|_| self.user_session.shot_selections.clone());
        let mut run = RecipeRun::arm(doc, arm, new_run_id(), self.recipe_now(now));
        if let Some(old) = self.user_session.recipe_run.as_ref() {
            run.keep_steam_inputs(old);
        }
        self.set_recipe_run(Some(run));
        // The last run's step layer comes off through its record first, a
        // recipe with no Shot step included.
        self.recipe_unprepare();
        self.user_session.recipe_shot_profiles = shot_profiles;
        self.note_armed_by(source);
        self.recipe_local_checkpoint(self.recipe_now(now))
    }

    /// Feed an actual hand-side action, reading or tick to the attributed
    /// runner, never a machine-start action. Not yet exposed to either shell.
    /// The local authority caller must drain and acknowledge every previous
    /// handoff and keep the current bag facts ordered before this input.
    ///
    /// # Errors
    /// Not an active local hand step, stale input, physical activity, an
    /// invalid action or a summary/debit that cannot be captured exactly.
    pub fn recipe_live_hand_input(
        &mut self,
        input: RecipeHandInput,
        at: RunNow,
        bag: Option<&BrewDebitBag>,
    ) -> Result<RecipeHandChange, RecipeActionError> {
        self.recipe_live_hand_input_with_evidence(input, at, bag, None)
    }

    /// [`Self::recipe_live_hand_input`] with the exact durable group
    /// evidence of this cut. A hand step that closes a recipe with shot
    /// steps and no positive owner (e.g. after a Redo whose replacement
    /// was lost) refuses with [`GROUP_EVIDENCE_REQUIRED`] until the shell
    /// supplies it; nothing changes on that refusal.
    ///
    /// # Errors
    /// As [`Self::recipe_live_hand_input`], or evidence for another run.
    pub fn recipe_live_hand_input_with_evidence(
        &mut self,
        input: RecipeHandInput,
        at: RunNow,
        bag: Option<&BrewDebitBag>,
        group_evidence: Option<&de1_history::capture::RecipeCaptureGroupEvidence>,
    ) -> Result<RecipeHandChange, RecipeActionError> {
        if matches!(input, RecipeHandInput::Action(_)) {
            self.withdraw_water_follow(None);
        }
        if group_evidence.is_some_and(|g| {
            self.user_session
                .recipe_run
                .as_ref()
                .is_none_or(|run| run.run_id() != g.run_id)
        }) {
            return Err("Linked group evidence addresses another run".into());
        }
        self.recipe_live_input(
            input,
            at,
            bag,
            true,
            group_evidence.map(|g| g.has_linked_rows),
        )
    }

    /// Skip, End, Pause or Resume on a machine step (Shot, Water, Steam):
    /// the runner's, with the runner's contract (a close needs the group's
    /// evidence). Also a remote's Start, which begins the recipe and nothing
    /// else.
    pub(crate) fn recipe_live_machine_step_action(
        &mut self,
        action: RunAction,
        at: RunNow,
        bag: Option<&BrewDebitBag>,
        group_evidence: Option<&de1_history::capture::RecipeCaptureGroupEvidence>,
    ) -> Result<RecipeHandChange, RecipeActionError> {
        if !matches!(
            action.action,
            RunActionKind::Start
                | RunActionKind::Skip
                | RunActionKind::End
                | RunActionKind::Pause
                | RunActionKind::Resume
        ) {
            return Err("Not a machine step's Start, Skip, End, Pause or Resume".into());
        }
        self.recipe_action_is_current(&action)?;
        if group_evidence.is_some_and(|g| g.run_id != action.run_id) {
            return Err("Linked group evidence addresses another run".into());
        }
        self.recipe_live_input(
            RecipeHandInput::Action(action),
            at,
            bag,
            false,
            group_evidence.map(|g| g.has_linked_rows),
        )
    }

    /// Back, Redo and Mark done concern the actual runner, including its
    /// machine steps, rather than a hand-side sample or physical command.
    /// The existing runner validates the addressed run, step and phase.
    /// Positive shot owners stay held until a new physical result or loss.
    pub fn recipe_live_runner_action(
        &mut self,
        action: RunAction,
        at: RunNow,
        bag: Option<&BrewDebitBag>,
        group_evidence: Option<&de1_history::capture::RecipeCaptureGroupEvidence>,
    ) -> Result<RecipeHandChange, RecipeActionError> {
        if !matches!(
            action.action,
            RunActionKind::Back | RunActionKind::Redo | RunActionKind::MarkDone
        ) {
            return Err("Not a recipe runner navigation or recovery action".into());
        }
        self.withdraw_water_follow(None);
        self.recipe_action_is_current(&action)?;
        if group_evidence.is_some_and(|g| g.run_id != action.run_id) {
            return Err("Linked group evidence addresses another run".into());
        }
        self.recipe_live_input(
            RecipeHandInput::Action(action),
            at,
            bag,
            false,
            group_evidence.map(|g| g.has_linked_rows),
        )
    }

    /// A tap acts on the run and step it was made on. One that waited for the
    /// store while those moved on by themselves (a timed step ended) is
    /// refused, never taken by what came after.
    fn recipe_action_is_current(&self, action: &RunAction) -> Result<(), RecipeActionError> {
        self.recipe_input_is_local()?;
        match self.user_session.recipe_run.as_ref() {
            Some(run) if !run.moved_on(action) => Ok(()),
            _ => Err(RecipeActionError::refused(de1_domain::MOVED_ON)),
        }
    }

    /// Only the device that runs the recipe takes its input.
    fn recipe_input_is_local(&self) -> Result<(), RecipeActionError> {
        if self.read_only || !self.user_session.recipe_attribution {
            return Err(RecipeActionError::refused(
                "Do this on the device running the recipe",
            ));
        }
        Ok(())
    }

    fn recipe_live_input(
        &mut self,
        input: RecipeHandInput,
        at: RunNow,
        bag: Option<&BrewDebitBag>,
        hand_only: bool,
        has_linked_rows: Option<bool>,
    ) -> Result<RecipeHandChange, RecipeActionError> {
        let clock_ms = duration_to_ms(self.clock);
        let late_ms = clock_ms.saturating_sub(at.mono_ms);
        let at = if let RecipeHandInput::Action(action) = &input {
            self.recipe_action_is_current(action)?;
            // A tap is stamped before it waits for the store, and a tick or a
            // notification can move the clock on meanwhile: it counts as now.
            RunNow {
                mono_ms: at.mono_ms + late_ms,
                // 0 is "unknown" ([`Self::wall_ms_at`]) and stays so.
                wall_ms: if at.wall_ms == 0 {
                    0
                } else {
                    at.wall_ms + late_ms
                },
            }
        } else {
            at
        };
        // A flow on the DE1 says which ("Finish steaming first").
        if let Some(lock) = self.flow_lock() {
            return Err(RecipeActionError::refused(lock.note));
        }
        self.recipe_input_is_local()?;
        // On the write-behind route a change queues behind what waits (X66).
        if self.recipe_write_behind.is_none() && !self.pending_recipe_handoffs.is_empty() {
            return Err(RecipeActionError::refused(STILL_SAVING));
        }
        // A reading or a tick keeps its place: one from before the clock
        // would feed the run out of order.
        if at.mono_ms < clock_ms {
            return Err(RecipeActionError::refused("That reading came too late"));
        }
        let run = self
            .user_session
            .recipe_run
            .as_ref()
            .ok_or_else(|| RecipeActionError::refused("No local recipe run"))?;
        // Armed: the first step that runs here, which Start begins (an
        // unsupported machine step before it is skipped).
        let index = run.active_index();
        // A tick drives the run's clocks on any step: the timeout, the Done
        // card's fade, the Detach offer's end. Only a hand step's timers move.
        let step = index.and_then(|i| run.doc().steps.get(i));
        // A recipe that begins with steam starts like one with a hand step:
        // its steam has a tap of its own (#856).
        let starts_before_steam = matches!(
            &input,
            RecipeHandInput::Action(a) if a.action == RunActionKind::Start
        ) && step.is_some_and(|s| matches!(s.kind, StepKind::Steam(_)));
        if hand_only
            && !matches!(input, RecipeHandInput::Tick)
            && !starts_before_steam
            && !step.is_some_and(|s| s.group() == StepGroup::Hand)
        {
            return Err(RecipeActionError::refused(
                "This is not an active hand step",
            ));
        }
        let before = run.open_projection();
        let mut candidate = run.clone();
        let discrete = matches!(input, RecipeHandInput::Action(_));
        let mut events = match input {
            RecipeHandInput::Action(action) => {
                if hand_only
                    && !matches!(
                        action.action,
                        RunActionKind::Start
                            | RunActionKind::Pause
                            | RunActionKind::Resume
                            | RunActionKind::Next
                            | RunActionKind::Skip
                            | RunActionKind::End
                    )
                {
                    return Err("This action needs its own ownership contract".into());
                }
                candidate.action(&action, at)
            }
            RecipeHandInput::Reading(reading) => {
                if !reading.weight_g.is_finite() || reading.flow_g_s.is_some_and(|f| !f.is_finite())
                {
                    return Err("Invalid hand reading".into());
                }
                candidate.reading(&reading, at)
            }
            RecipeHandInput::Tick => candidate.tick(at),
        };
        if let Some(message) = events.iter().find_map(|event| match event {
            RunEvent::Refused { message } => Some(message),
            _ => None,
        }) {
            return Err(RecipeActionError::refused(message.clone()));
        }
        let next = candidate.open_projection();
        let mut summary_row = None;
        let mut brew_debit = None;
        let mut brew_draft = None;
        let mut run_only_if_no_rows = false;
        let mut note = None;
        let closed = events.iter_mut().find_map(|event| match event {
            RunEvent::Closed(closed) => Some(closed),
            _ => None,
        });
        let (run_id, session_only) = if let Some(closed) = closed {
            if run.doc().brew.is_some() {
                let selections = self
                    .user_session
                    .recipe_brew_selections
                    .as_ref()
                    .ok_or("Missing frozen hand-brew selections")?;
                let mut draft = closed
                    .live_brew_draft(selections)
                    .ok_or("Cannot capture the actual hand brew")?;
                if self.recipe_write_behind.is_some() {
                    // Its debit is planned when the entry is written, against
                    // the bag then (X66).
                    brew_draft = Some(draft);
                } else {
                    let (row, plan) = draft.finish(bag)?;
                    if !closed.record.matches_live_brew_row(&row, &plan) {
                        return Err("Invalid live hand-brew summary".into());
                    }
                    summary_row = Some(Box::new(row));
                    brew_debit = Some(plan);
                }
            } else if before.as_ref().is_none_or(|old| old.shots.is_empty())
                && self.recipe_write_behind.is_some()
            {
                // No shot is owned: the run gets its light run-only row if it
                // has no row in History when this lands, which only the store
                // knows then, rows written just before included (X66). A
                // redo whose row stays linked keeps the run out of it.
                let (row, why) = run_only_close(&mut closed.record, closed.duration_ms);
                run_only_if_no_rows = row.is_some();
                summary_row = row.map(Box::new);
                note = why;
            } else if before.as_ref().is_none_or(|old| old.shots.is_empty()) {
                // MarkDone can close an interrupted redo whose old row still
                // represents the durable group but no longer owns a part.
                // Without exact history evidence do not advance the candidate.
                // Every terminal transition, hand-side included: a recipe
                // with shot steps never gets a run-only row by inference.
                let has_shot_steps = run
                    .doc()
                    .steps
                    .iter()
                    .any(|step| matches!(step.kind, StepKind::Shot(_)));
                if has_linked_rows.is_none() && (!hand_only || has_shot_steps) {
                    return Err(GROUP_EVIDENCE_REQUIRED.into());
                }
                if has_linked_rows != Some(true) {
                    closed.record.summary_shot_id = Some(de1_domain::new_shot_id());
                    let duration = Duration::from_millis(closed.duration_ms);
                    let row = if has_linked_rows == Some(false) {
                        closed.record.run_only_row_for_empty_group(duration)
                    } else {
                        closed.record.run_only_row(duration)
                    };
                    summary_row = Some(Box::new(row.ok_or("No proven run-only summary")?));
                }
            }
            (closed.record.id.clone(), false)
        } else {
            if before != next {
                return Err("Recipe input changed physical shot ownership".into());
            }
            (candidate.run_id().to_owned(), true)
        };
        let checkpoint = discrete
            || !session_only
            || events
                .iter()
                .any(|event| matches!(event, RunEvent::Started | RunEvent::StepChanged { .. }));
        let now = self.clock.max(ms_to_duration(at.mono_ms));
        self.note_wall_clock(now, at.wall_ms);
        self.clock = now;
        if events
            .iter()
            .any(|event| matches!(event, RunEvent::Started))
        {
            self.recipe_take_dose_reading();
        }
        self.set_recipe_run(Some(candidate));
        if !session_only {
            // Closed: a close that was waiting has been made.
            self.user_session.recipe_close_pending = None;
        }
        self.refresh_armed_recipe_brew_selections();
        let mut output = CoreOutput::default();
        self.recipe_brew_began(&mut output);
        if events
            .iter()
            .any(|event| matches!(event, RunEvent::CupEnded))
        {
            // The existing M8 cup transition, not a new machine/tare path.
            self.cup_recipe_end_at(self.user_session.cup.changes, now, &mut output);
        }
        if !checkpoint {
            // No output goes with it: a start's end not told yet stays for
            // the next one.
            return Ok(RecipeHandChange::Observed(events));
        }
        self.report_left_start(&mut output);
        Ok(RecipeHandChange::Checkpoint {
            change: Box::new(RecipeSessionChange {
                run_id,
                events,
                open_run: next,
                session_json: self.session_state_json(at.mono_ms, at.wall_ms),
                released_shots: vec![],
                summary_row,
                brew_debit,
                session_only,
                brew_draft,
                run_only_if_no_rows,
                note,
            }),
            output,
        })
    }

    /// Capture a discrete change at the current local boundary (not on
    /// every reading/tick). The store verifies unchanged positive owners.
    /// A later transition can only use the new durable stamp after ack.
    ///
    /// # Errors
    /// Not a live attributed session or earlier handoffs still pending.
    pub fn recipe_local_checkpoint(&self, at: RunNow) -> Result<RecipeSessionChange, String> {
        if self.read_only
            || !self.user_session.recipe_attribution
            || (self.recipe_write_behind.is_none() && !self.pending_recipe_handoffs.is_empty())
        {
            return Err("No ordered local recipe checkpoint available".into());
        }
        let run = self
            .user_session
            .recipe_run
            .as_ref()
            .ok_or("No active recipe")?;
        Ok(RecipeSessionChange {
            run_id: run.run_id().to_owned(),
            events: vec![],
            open_run: run.open_projection(),
            session_json: self.session_state_json(at.mono_ms, at.wall_ms),
            released_shots: vec![],
            summary_row: None,
            brew_debit: None,
            session_only: true,
            brew_draft: None,
            run_only_if_no_rows: false,
            note: None,
        })
    }

    /// Restore the exact durable local checkpoint after the caller drains
    /// its pending journal. Neither a portable import nor an unstamped
    /// preference blob can enter this path. Validate the original positive
    /// owners before resume loses a flow, never against the post-loss run.
    /// The trusted history caller supplies the checkpoint read from its
    /// authority and the local preference stamp. No physical writes or
    /// live side effects/debits are replayed.
    ///
    /// # Errors
    /// Stale authority/revision, wrong owner projection, live core, invalid
    /// run, or closure needing the deferred run-only/hand-brew contract.
    pub fn recipe_resume_local(
        &mut self,
        checkpoint: &CaptureCheckpoint,
        expected: &CaptureRevision,
        at: RunNow,
    ) -> Result<Option<RecipeSessionChange>, String> {
        if &checkpoint.stamp != expected
            || expected.authority.epoch.trim().is_empty()
            || expected.lineage.trim().is_empty()
            || expected.revision == 0
        {
            return Err("Local recipe checkpoint authority or revision changed".into());
        }
        if self.read_only
            || self.user_session.recipe_attribution
            || self.user_session.recipe_run.is_some()
            || !self.pending_recipe_handoffs.is_empty()
            || self.pick_lock().is_some()
        {
            return Err("Restore requires a fresh local session".into());
        }
        let mut snapshot: SessionSnapshot =
            serde_json::from_str(&checkpoint.session_json).map_err(|e| e.to_string())?;
        if snapshot.v != SESSION_VERSION || !snapshot.attributed {
            return Err("Not an attributed local session checkpoint".into());
        }
        let saved = snapshot.run.take().ok_or("Missing local recipe run")?;
        // A deactivated run comes back as it was: its close waits for the
        // user, so no timeout closes it at resume.
        let close_pending = snapshot.recipe_close_pending.as_deref().is_some_and(|id| {
            saved
                .pointer("/run/runId")
                .and_then(serde_json::Value::as_str)
                == Some(id)
        });
        let facts = ResumeFacts {
            de1_slept: self.last_state.is_some_and(|s| {
                matches!(
                    s.state,
                    de1_protocol::MachineState::Sleep | de1_protocol::MachineState::GoingToSleep
                )
            }),
            close_pending,
        };
        let (run, mut events) =
            RecipeRun::resume_checked(saved, at, facts, checkpoint.open_run.as_ref())?;
        let next = run.open_projection();
        let mut releases = Vec::new();
        let mut summary_row = None;
        let mut run_only_if_no_rows = false;
        let mut note = None;
        let mut closed = events.iter_mut().find_map(|e| match e {
            RunEvent::Closed(closed) => Some(closed),
            _ => None,
        });
        if let Some(closed) = closed.as_deref_mut() {
            // A real prior linked machine row already represents the
            // group even if its interrupted redo lost positive ownership.
            // A genuine rowless or hand-only brew close instead gets its
            // own summary, never a fabricated machine result.
            let old = checkpoint
                .open_run
                .as_ref()
                .ok_or("Resume close has no active group")?;
            if run.doc().brew.is_some() {
                let selections = snapshot
                    .recipe_brew_selections
                    .as_ref()
                    .ok_or("Missing frozen hand-brew selections")?;
                let row = closed
                    .recovered_brew_row(selections)
                    .ok_or("Resume close has no proven hand-brew summary")?;
                summary_row = Some(Box::new(row));
            } else if old.shots.is_empty() && self.recipe_write_behind.is_some() {
                // As a live close: the store decides (X66).
                let (row, why) = run_only_close(&mut closed.record, closed.duration_ms);
                run_only_if_no_rows = row.is_some();
                summary_row = row.map(Box::new);
                note = why;
            } else if old.shots.is_empty() {
                closed.record.summary_shot_id = Some(de1_domain::new_shot_id());
                let row = closed
                    .record
                    .run_only_row(Duration::from_millis(closed.duration_ms))
                    .ok_or("Resume close has no proven summary row contract")?;
                summary_row = Some(Box::new(row));
            }
            for owner in &old.shots {
                let part = closed.record.parts.get(
                    usize::try_from(owner.link.step_no.saturating_sub(1)).unwrap_or(usize::MAX),
                );
                let Some(de1_domain::RunPart::Known(part)) = part else {
                    return Err("Resume close lost the owning part".into());
                };
                if part.step_id != owner.link.step_id {
                    return Err("Resume close changed the owning step".into());
                }
                match (&part.detail, &part.status) {
                    (
                        de1_domain::PartDetail::Shot {
                            shot_id: Some(id), ..
                        },
                        de1_domain::PartStatus::Done | de1_domain::PartStatus::Redone,
                    ) if id == &owner.id => {}
                    (
                        de1_domain::PartDetail::Shot { shot_id: None, .. },
                        de1_domain::PartStatus::Unconfirmed,
                    ) => releases.push(OwnerRelease::Unconfirmed {
                        owner: owner.clone(),
                    }),
                    _ => return Err("Resume close changed prior shot ownership".into()),
                }
            }
        } else if let Some(old) = &checkpoint.open_run {
            for owner in &old.shots {
                if !next
                    .as_ref()
                    .is_some_and(|next| next.run_id == old.run_id && next.shots.contains(owner))
                {
                    releases.push(OwnerRelease::Unconfirmed {
                        owner: owner.clone(),
                    });
                }
            }
        }
        if summary_row.is_some() && !releases.is_empty() {
            return Err("Summary and interrupted owner release need a coordinated close".into());
        }
        let already_closed = closed.is_none()
            && next.is_none()
            && matches!(run.phase(), RunPhase::Done | RunPhase::Ended);
        let session_only = closed.is_none() && releases.is_empty();
        let run_id = closed.map_or_else(
            || run.run_id().to_owned(),
            |closed| closed.record.id.clone(),
        );
        if events.iter().any(|e| matches!(e, RunEvent::CupEnded)) {
            let at_end = snapshot.cup.changes;
            snapshot.cup.apply(&CupEvent::RecipeEnded {
                at_end,
                reading_seq: snapshot.recipe_reading_seq.take(),
            });
        }
        self.seed_session_cup(snapshot.cup);
        let now = ms_to_duration(at.mono_ms);
        self.note_wall_clock(now, at.wall_ms);
        self.clock = self.clock.max(now);
        self.attribute_locally();
        self.user_session.recipe_reading_seq = snapshot.recipe_reading_seq;
        self.user_session.recipe_brew_selections = snapshot.recipe_brew_selections;
        self.user_session.recipe_shot_profiles = snapshot.recipe_shot_profiles;
        self.user_session.recipe_armed_by = snapshot.recipe_armed_by;
        self.user_session.recipe_close_pending = snapshot.recipe_close_pending;
        self.set_recipe_run(Some(run));
        // M10: a resume prepares nothing, so it uploads nothing with nobody
        // there; the step stays as it was prepared before (§3.14).
        self.recipe_resumed_prepared(snapshot.recipe_prepared);
        self.refresh_armed_recipe_brew_selections();
        Ok((!already_closed).then(|| RecipeSessionChange {
            run_id,
            events,
            open_run: next,
            session_json: self.session_state_json(at.mono_ms, at.wall_ms),
            released_shots: releases,
            summary_row,
            brew_debit: None,
            session_only,
            brew_draft: None,
            run_only_if_no_rows,
            note,
        }))
    }

    /// Resume local session state at a possibly new monotonic origin. Accept
    /// the old cup-only blob as well; an invalid run cannot discard a valid
    /// cup. Do not synchronize machine settings as a side effect of loading.
    ///
    /// # Errors
    /// A malformed or unsupported session envelope (nothing is changed).
    pub fn session_resume(
        &mut self,
        json: &str,
        now_mono_ms: u64,
        now_wall_ms: u64,
    ) -> Result<CoreOutput, String> {
        if self.user_session.recipe_attribution || !self.pending_recipe_handoffs.is_empty() {
            return Err("Attributed session recovery requires history authority".into());
        }
        let value: Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
        let snapshot = if value.get("v").is_some() {
            let snap: SessionSnapshot = serde_json::from_value(value).map_err(|e| e.to_string())?;
            if snap.v != SESSION_VERSION {
                return Err(format!("unsupported session version {}", snap.v));
            }
            if snap.attributed {
                return Err("Attributed session recovery requires history authority".into());
            }
            snap
        } else {
            SessionSnapshot {
                v: SESSION_VERSION,
                cup: serde_json::from_value(value).map_err(|e| e.to_string())?,
                run: None,
                attributed: false,
                recipe_reading_seq: None,
                recipe_brew_selections: None,
                recipe_shot_profiles: BTreeMap::new(),
                recipe_armed_by: None,
                recipe_prepared: None,
                recipe_close_pending: None,
            }
        };
        let now = ms_to_duration(now_mono_ms);
        let at = RunNow {
            mono_ms: now_mono_ms,
            wall_ms: now_wall_ms,
        };
        let facts = ResumeFacts {
            de1_slept: self.last_state.is_some_and(|s| {
                matches!(
                    s.state,
                    de1_protocol::MachineState::Sleep | de1_protocol::MachineState::GoingToSleep
                )
            }),
            close_pending: false,
        };
        self.seed_session_cup(snapshot.cup);
        self.note_wall_clock(now, now_wall_ms);
        self.clock = self.clock.max(now);
        self.set_recipe_run(None);
        let mut out = CoreOutput::default();
        if let Some(saved) = snapshot.run {
            match RecipeRun::resume(saved, at, facts) {
                Ok((run, events)) => {
                    self.set_recipe_run(Some(run));
                    self.map_legacy_run_events(events, now, &mut out);
                }
                Err(message) => out.events.push(Event::DecodeError {
                    message: format!("session_resume: {message}"),
                }),
            }
        }
        Ok(out)
    }

    /// Arm a guided brew session for `recipe_json` (a [`BrewRecipe`]).
    /// Replaces a previously armed session; a running or paused one is refused
    /// so a stray double-tap cannot discard its recording. The legacy shell
    /// still receives only its normal guided-brew events.
    pub fn brew_session_arm(&mut self, recipe_json: &str, start_on_pour: bool) -> CoreOutput {
        let mut out = CoreOutput::default();
        if self.user_session.recipe_attribution
            || self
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
                let run = RecipeRun::arm(doc, arm, new_run_id(), self.recipe_now(self.clock));
                self.set_recipe_run(Some(run));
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
        if !self.user_session.recipe_attribution {
            self.set_recipe_run(None);
        }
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
        if self.user_session.recipe_attribution {
            return out;
        }
        let Some(run) = self.user_session.recipe_run.as_ref() else {
            return out;
        };
        if !allowed(run.phase()) {
            return out;
        }
        self.clock = self.clock.max(now);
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
        let events = self.change_recipe_run(|run| run.action(&action, at));
        self.map_legacy_run_events(events.unwrap_or_default(), now, &mut out);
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
                    if let Some(run) = self.user_session.recipe_run.as_ref()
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
                    self.set_recipe_run(None);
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
        // This is the compatibility-only path until unified readings and
        // closes have the same coordinated persistence consumer.
        if self.user_session.recipe_attribution {
            return;
        }
        let at = self.recipe_now(now);
        let reading = RunReading {
            role: DeviceRole::CupScale,
            weight_g: weight,
            flow_g_s: Some(flow),
        };
        if let Some(events) = self.change_recipe_run(|run| run.reading(&reading, at)) {
            self.map_legacy_run_events(events, now, out);
        }
    }

    pub(crate) fn tick_recipe_run(&mut self, now: Duration, out: &mut CoreOutput) {
        if self.user_session.recipe_attribution {
            return;
        }
        let at = self.recipe_now(now);
        if let Some(events) = self.change_recipe_run(|run| run.tick_legacy_brew(at)) {
            self.map_legacy_run_events(events, now, out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RECIPE: &str = r#"{
        "id": "recipe:test", "name": "Test Pour", "method": "pourover",
        "doseG": 15, "waterG": 250,
        "steps": [{"kind": "pour", "targetWaterG": 250, "advance": "auto"}],
        "favourite": false, "createdAt": 0, "updatedAt": 0
    }"#;

    // Exercise real notification/settle/reset paths while the unified arm
    // and persistence APIs remain unbound. This fixture opts in explicitly;
    // neither the legacy facade nor any shell can set this mode.
    fn attributed_core(shots: usize) -> CremaCore {
        let mut core = CremaCore::new();
        core.on_notification(crate::Source::De1State, &[2, 0], 0);
        core.set_wall_clock(0, 100_000);
        let steps = (0..shots)
            .map(|i| {
                serde_json::json!({
                    "id": format!("s_shot{i:04}"), "kind": "shot",
                    "profile": {"type":"profile", "id":"profile:example", "name":"Example"},
                    "doseG":18, "yieldTarget":{"mode":"grams", "value":36}
                })
            })
            .collect::<Vec<_>>();
        let doc = de1_domain::RecipeDoc::from_value(serde_json::json!({
            "v":1, "id":"recipe:example", "name":"Example drink", "steps":steps,
            "createdAt":1, "updatedAt":1
        }))
        .unwrap();
        *core.user_session.recipe_run.for_test() = Some(RecipeRun::arm(
            doc,
            RunArm::default(),
            "run:example".into(),
            core.recipe_now(Duration::ZERO),
        ));
        core.attribute_locally();
        core.user_session.cup.changes.yield_g = Some(40.0);
        core.set_cup_dose_reading(18.0, Duration::from_millis(1), 100_001);
        core
    }

    const SHOT_SAMPLE: [u8; 19] = [
        0x12, 0x34, 0x90, 0x00, 0x28, 0x00, 0x5C, 0x80, 0x00, 0x58, 0x00, 0x5A, 0x00, 0x5D, 0x00,
        0x60, 0x40, 0x03, 0x96,
    ];

    fn start_shot(core: &mut CremaCore, at: u64, sample: bool) -> CoreOutput {
        use crate::Source;
        let out = core.on_notification(Source::De1State, &[4, 5], at);
        if sample {
            core.on_notification(Source::De1ShotSample, &SHOT_SAMPLE, at + 250);
        }
        out
    }

    fn completion_capture(out: &CoreOutput) -> Option<u32> {
        out.events
            .iter()
            .find_map(|e| match e {
                Event::ShotCompleted { recipe_capture, .. } => Some(*recipe_capture),
                _ => None,
            })
            .expect("a ShotCompleted")
    }

    fn kept_shot(core: &mut CremaCore, at: u64) -> CoreOutput {
        start_shot(core, at, true);
        core.on_notification(crate::Source::De1State, &[2, 0], at + 12_000)
    }

    fn captured(core: &mut CremaCore) -> RecipeCapturedShot {
        assert!(
            core.take_stored_shot(ShotCaptureContext::default())
                .is_none(),
            "no ordinary-row fallback"
        );
        assert!(
            core.take_recipe_captured_shot(ShotCaptureContext {
                replay: true,
                ..ShotCaptureContext::default()
            })
            .is_none()
        );
        core.take_recipe_captured_shot(ShotCaptureContext {
            id: Some("shot:caller-must-not-replace".into()),
            completed_at: 120_000,
            ..ShotCaptureContext::default()
        })
        .unwrap()
    }

    #[cfg(not(target_arch = "wasm32"))]
    use de1_history::store::{
        Applied, CaptureAuthority, CaptureCheckpoint, CaptureRevision, OpenOptions,
        RecipeCaptureCommit, RecipeCaptureDelivery, RecipeCaptureJournalItem,
        RecipeCaptureLibraryEffects, Role, RowIn, Store, Write,
    };

    #[cfg(not(target_arch = "wasm32"))]
    fn capture_commit(
        capture: RecipeCapturedShot,
        expected: Option<CaptureRevision>,
        authority: &CaptureAuthority,
    ) -> RecipeCaptureCommit {
        let revision = expected.as_ref().map_or(1, |old| old.revision + 1);
        let run_id = capture.shot.run.as_ref().unwrap().run_id.clone();
        assert!(!capture.needs_brew_summary());
        let mut rows = vec![RowIn::new(capture.shot.to_json().unwrap())];
        rows.extend(
            capture
                .summary_row
                .into_iter()
                .map(|row| RowIn::new(row.to_json().unwrap())),
        );
        RecipeCaptureCommit {
            expected,
            checkpoint: CaptureCheckpoint {
                stamp: CaptureRevision {
                    authority: authority.clone(),
                    lineage: "local-example".into(),
                    revision,
                },
                open_run: capture.open_run,
                session_json: capture.session_json,
            },
            run_id,
            rows,
            replaced_shots: capture.replaced_shots,
            released_shots: vec![],
            brew_debit: capture.brew_debit,
            component_debit: capture.component_debit,
            aborted_ground: None,
            prior_abort: None,
            expected_library_effect: None,
            session_only: false,
            run_only_if_no_rows: false,
            closed_run_json: capture.events.into_iter().find_map(|e| match e {
                RunEvent::Closed(closed) => Some(serde_json::to_string(&closed.record).unwrap()),
                _ => None,
            }),
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn session_commit(
        change: RecipeSessionChange,
        expected: CaptureRevision,
    ) -> RecipeCaptureCommit {
        let mut stamp = expected.clone();
        stamp.revision += 1;
        RecipeCaptureCommit {
            expected: Some(expected),
            checkpoint: CaptureCheckpoint {
                stamp,
                open_run: change.open_run,
                session_json: change.session_json,
            },
            run_id: change.run_id,
            rows: change
                .summary_row
                .into_iter()
                .map(|row| RowIn::new(row.to_json().unwrap()))
                .collect(),
            closed_run_json: change.events.into_iter().find_map(|e| match e {
                RunEvent::Closed(closed) => Some(serde_json::to_string(&closed.record).unwrap()),
                _ => None,
            }),
            replaced_shots: vec![],
            released_shots: change.released_shots,
            brew_debit: change.brew_debit,
            component_debit: None,
            aborted_ground: None,
            prior_abort: None,
            expected_library_effect: None,
            session_only: change.session_only,
            run_only_if_no_rows: change.run_only_if_no_rows,
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn actual_arm_and_interrupted_redo_recover_from_the_durable_checkpoint() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history.db");
        let mut store = Store::open(&path, OpenOptions::new(Role::Authority).create(1)).unwrap();
        let authority = store.prepare_recipe_capture_authority().unwrap();
        let doc = attributed_core(2)
            .user_session
            .recipe_run
            .for_test()
            .take()
            .unwrap()
            .doc()
            .clone();
        let mut core = CremaCore::new();
        core.on_notification(crate::Source::De1State, &[2, 0], 0);
        let at = RunNow {
            mono_ms: 0,
            wall_ms: 100_000,
        };
        let mut no_epoch = authority.clone();
        no_epoch.epoch.clear();
        assert!(
            core.recipe_attributed_arm(
                doc.clone(),
                RunArm::default(),
                &RecipeFacts::default(),
                &no_epoch,
                at
            )
            .is_err()
        );
        core.read_only = true;
        assert!(
            core.recipe_attributed_arm(
                doc.clone(),
                RunArm::default(),
                &RecipeFacts::default(),
                &authority,
                at
            )
            .is_err()
        );
        core.read_only = false;
        assert!(core.recipe_run_view().is_none());
        let arm = core
            .recipe_attributed_arm(
                doc.clone(),
                RunArm::default(),
                &RecipeFacts::default(),
                &authority,
                at,
            )
            .unwrap();
        assert!(arm.session_only && arm.events.is_empty());
        let mut arm = session_commit(
            arm,
            CaptureRevision {
                authority: authority.clone(),
                lineage: "local-example".into(),
                revision: 0,
            },
        );
        arm.expected = None;
        assert!(matches!(
            store
                .apply("tab", 1, 0, &Write::RecipeCapture(Box::new(arm.clone())))
                .unwrap(),
            Applied::Done(_)
        ));
        // A replacement of this genuinely unused arm is safe.
        let second_arm = core
            .recipe_attributed_arm(
                doc,
                RunArm::default(),
                &RecipeFacts::default(),
                &authority,
                at,
            )
            .unwrap();
        assert_ne!(second_arm.run_id, arm.run_id);
        let second_arm = session_commit(second_arm, arm.checkpoint.stamp.clone());
        assert!(matches!(
            store
                .apply(
                    "tab",
                    2,
                    0,
                    &Write::RecipeCapture(Box::new(second_arm.clone()))
                )
                .unwrap(),
            Applied::Done(_)
        ));
        core.recipe_shot_mint = || "shot:recovery-before".into();
        kept_shot(&mut core, 1_000);
        let first = capture_commit(
            captured(&mut core),
            Some(second_arm.checkpoint.stamp),
            &authority,
        );
        assert!(matches!(
            store
                .apply("tab", 3, 0, &Write::RecipeCapture(Box::new(first.clone())))
                .unwrap(),
            Applied::Done(_)
        ));
        let owner = first.checkpoint.open_run.as_ref().unwrap().shots[0].clone();
        let old_raw = store.get(std::slice::from_ref(&owner.id)).unwrap()[0]
            .row_json
            .clone();
        let at = core.recipe_now(ms_to_duration(13_100));
        let events = core
            .user_session
            .recipe_run
            .for_test()
            .as_mut()
            .unwrap()
            .action(
                &RunAction {
                    run_id: owner.link.run_id.clone(),
                    step_id: Some(owner.link.step_id.clone()),
                    action: RunActionKind::Redo,
                },
                at,
            );
        assert!(!events.iter().any(|e| matches!(e, RunEvent::Refused { .. })));
        start_shot(&mut core, 14_000, true);
        let in_flow = session_commit(
            core.recipe_local_checkpoint(core.recipe_now(ms_to_duration(14_300)))
                .unwrap(),
            first.checkpoint.stamp,
        );
        assert_eq!(
            in_flow.checkpoint.open_run.as_ref().unwrap().shots,
            vec![owner.clone()]
        );
        assert!(matches!(
            store
                .apply(
                    "tab",
                    4,
                    0,
                    &Write::RecipeCapture(Box::new(in_flow.clone()))
                )
                .unwrap(),
            Applied::Done(_)
        ));
        // Process loss, not core reset; no in-memory runner or claim remains.
        drop(core);
        drop(store);
        let mut store = Store::open(&path, OpenOptions::new(Role::Authority)).unwrap();
        let durable = store.recipe_capture_checkpoint().unwrap().unwrap();
        assert_eq!(durable, in_flow.checkpoint);
        let mut resumed = CremaCore::new();
        let at = RunNow {
            mono_ms: 0,
            wall_ms: 115_000,
        };
        let mut wrong_stamp = durable.stamp.clone();
        wrong_stamp.authority.epoch = "different-authority".into();
        assert!(
            resumed
                .recipe_resume_local(&durable, &wrong_stamp, at)
                .is_err()
        );
        let mut wrong_owner = durable.clone();
        wrong_owner.open_run.as_mut().unwrap().shots.clear();
        assert!(
            resumed
                .recipe_resume_local(&wrong_owner, &durable.stamp, at)
                .is_err()
        );
        assert!(
            resumed
                .session_resume(&durable.session_json, 0, at.wall_ms)
                .is_err()
        );
        assert!(resumed.recipe_run_view().is_none());
        let change = resumed
            .recipe_resume_local(&durable, &durable.stamp, at)
            .unwrap()
            .unwrap();
        assert!(!change.session_only);
        assert_eq!(
            change.released_shots,
            vec![OwnerRelease::Unconfirmed {
                owner: owner.clone()
            }]
        );
        assert!(change.open_run.as_ref().unwrap().shots.is_empty());
        assert!(change.events.is_empty());
        let release = session_commit(change, durable.stamp);
        assert!(matches!(
            store
                .apply(
                    "tab",
                    5,
                    0,
                    &Write::RecipeCapture(Box::new(release.clone()))
                )
                .unwrap(),
            Applied::Done(_)
        ));
        assert_eq!(
            store.get(std::slice::from_ref(&owner.id)).unwrap()[0].row_json,
            old_raw
        );
        let cut = store.portable_export_begin().unwrap();
        assert_eq!(cut.count, 1);
        store.export_end(cut.token).unwrap();
        assert!(resumed.recipe_shot_claim.is_none());
        resumed.on_notification(crate::Source::De1State, &[2, 0], 1);
        resumed.recipe_shot_mint = || "shot:recovery-after".into();
        kept_shot(&mut resumed, 1_000);
        let next = capture_commit(
            captured(&mut resumed),
            Some(release.checkpoint.stamp),
            &authority,
        );
        assert_eq!(
            next.checkpoint.open_run.as_ref().unwrap().shots[0].link,
            owner.link
        );
        assert!(matches!(
            store
                .apply("tab", 6, 0, &Write::RecipeCapture(Box::new(next)))
                .unwrap(),
            Applied::Done(_)
        ));
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn actual_no_shot_timeout_captures_one_light_summary_with_exact_receipt() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history.db");
        let mut store = Store::open(&path, OpenOptions::new(Role::Authority).create(1)).unwrap();
        let authority = store.prepare_recipe_capture_authority().unwrap();
        let doc = RecipeDoc::from_value(serde_json::json!({
            "v": 1, "id": "recipe:example-tea", "name": "Example tea",
            "icon": {"type": "glyph", "name": "tea"},
            "steps": [{"id": "s_wait0001", "kind": "wait", "durationS": 30, "advance": "manual"}],
            "createdAt": 1, "updatedAt": 1
        }))
        .unwrap();
        let mut core = CremaCore::new();
        let at = RunNow {
            mono_ms: 0,
            wall_ms: 100_000,
        };
        let arm = core
            .recipe_attributed_arm(
                doc,
                RunArm::default(),
                &RecipeFacts::default(),
                &authority,
                at,
            )
            .unwrap();
        let mut arm = session_commit(
            arm,
            CaptureRevision {
                authority,
                lineage: "example-tea".into(),
                revision: 0,
            },
        );
        arm.expected = None;
        assert!(matches!(
            store
                .apply("tab", 1, 0, &Write::RecipeCapture(Box::new(arm.clone())))
                .unwrap(),
            Applied::Done(_)
        ));
        let at = RunNow {
            mono_ms: 1_000,
            wall_ms: 101_000,
        };
        let started = core
            .user_session
            .recipe_run
            .for_test()
            .as_mut()
            .unwrap()
            .action(
                &RunAction {
                    run_id: arm.run_id.clone(),
                    step_id: None,
                    action: RunActionKind::Start,
                },
                at,
            );
        assert!(started.iter().any(|e| matches!(e, RunEvent::Started)));
        let started = session_commit(
            core.recipe_local_checkpoint(at).unwrap(),
            arm.checkpoint.stamp,
        );
        assert!(matches!(
            store
                .apply(
                    "tab",
                    2,
                    0,
                    &Write::RecipeCapture(Box::new(started.clone()))
                )
                .unwrap(),
            Applied::Done(_)
        ));
        drop(core);
        drop(store);
        let mut store = Store::open(&path, OpenOptions::new(Role::Authority)).unwrap();
        let durable = store.recipe_capture_checkpoint().unwrap().unwrap();
        let before = store.portable_export_begin().unwrap();
        let mut resumed = CremaCore::new();
        let at = RunNow {
            mono_ms: 0,
            wall_ms: 2_000_000,
        };
        let change = resumed
            .recipe_resume_local(&durable, &durable.stamp, at)
            .unwrap()
            .unwrap();
        let row = change.summary_row.as_ref().unwrap();
        assert!(row.run_only && !row.is_brew_log());
        assert!(
            row.record.samples.is_empty()
                && row.bean.is_none()
                && row.bag_debit.is_none()
                && row.machine.is_none()
        );
        assert_eq!(row.recipe_name.as_deref(), Some("Example tea"));
        assert_eq!(row.recipe_icon.as_ref().unwrap()["name"], "tea");
        assert_eq!(row.completed_at, at.wall_ms);
        let id = row.id.clone();
        let close = session_commit(change, durable.stamp);
        let record: Value = serde_json::from_str(close.closed_run_json.as_ref().unwrap()).unwrap();
        assert_eq!(record["status"], "partial");
        assert_eq!(record["summaryShotId"], id);
        assert!(record["parts"][0].get("shotId").is_none());
        let mut wrong_reverse = close.clone();
        let mut wrong_record = record.clone();
        wrong_record["summaryShotId"] = serde_json::json!("shot:other-summary");
        wrong_reverse.closed_run_json = Some(wrong_record.to_string());
        let mut missing_row = close.clone();
        missing_row.rows.clear();
        let mut duplicate = close.clone();
        duplicate.rows.push(duplicate.rows[0].clone());
        let mut wrong_locator = close.clone();
        let mut wrong_row: Value = serde_json::from_str(&wrong_locator.rows[0].row_json).unwrap();
        wrong_row["run"]["stepNo"] = serde_json::json!(2);
        wrong_locator.rows[0] = RowIn::new(wrong_row.to_string());
        let mut fake_debit = close.clone();
        let mut wrong_row: Value = serde_json::from_str(&fake_debit.rows[0].row_json).unwrap();
        wrong_row["bagDebit"] = serde_json::json!(18);
        fake_debit.rows[0] = RowIn::new(wrong_row.to_string());
        let mut heavy = close.clone();
        heavy.rows[0].heavy = Some(de1_history::store::Heavy {
            profile_json: Some("{}".into()),
            brew_series_json: None,
        });
        let mut missing_reverse = close.clone();
        let mut wrong_record = record;
        wrong_record
            .as_object_mut()
            .unwrap()
            .remove("summaryShotId");
        missing_reverse.closed_run_json = Some(wrong_record.to_string());
        let invalids = [
            wrong_reverse,
            missing_row,
            duplicate,
            wrong_locator,
            fake_debit,
            heavy,
            missing_reverse,
        ];
        let close_seq = 3 + invalids.len() as u64;
        for (i, wrong) in invalids.into_iter().enumerate() {
            assert!(matches!(
                store
                    .apply(
                        "tab",
                        3 + i as u64,
                        0,
                        &Write::RecipeCapture(Box::new(wrong))
                    )
                    .unwrap(),
                Applied::Refused { .. }
            ));
            assert!(store.recipe_capture_committed(&started).unwrap());
            assert!(store.get_run(&close.run_id).unwrap().is_none());
            assert!(store.get(std::slice::from_ref(&id)).unwrap().is_empty());
        }
        let write = Write::RecipeCapture(Box::new(close.clone()));
        store.faults().fail_at("recipe_capture.checkpoint", 0);
        assert!(store.apply("tab", close_seq, 0, &write).is_err());
        assert!(store.recipe_capture_committed(&started).unwrap());
        assert!(store.get_run(&close.run_id).unwrap().is_none());
        assert!(store.get(std::slice::from_ref(&id)).unwrap().is_empty());
        store.faults().fail_at("apply.committed", 0);
        assert!(store.apply("tab", close_seq, 0, &write).is_err());
        assert!(store.recipe_capture_committed(&close).unwrap());
        assert_eq!(store.get_run(&close.run_id).unwrap(), close.closed_run_json);
        assert_eq!(
            store.get(std::slice::from_ref(&id)).unwrap()[0].row_json,
            close.rows[0].row_json
        );
        assert!(store.export_next(before.token, 10).unwrap().is_empty());
        assert!(
            store
                .portable_export_runs_after(before.token, "", 10)
                .unwrap()
                .is_empty()
        );
        store.export_end(before.token).unwrap();
        let after = store.portable_export_begin().unwrap();
        assert_eq!(after.count, 1);
        assert_eq!(
            store.export_next(after.token, 10).unwrap()[0].row_json,
            close.rows[0].row_json
        );
        assert_eq!(
            store
                .portable_export_runs_after(after.token, "", 10)
                .unwrap(),
            vec![close.closed_run_json.unwrap()]
        );
        store.export_end(after.token).unwrap();
        let durable = store.recipe_capture_checkpoint().unwrap().unwrap();
        assert!(
            CremaCore::new()
                .recipe_resume_local(&durable, &durable.stamp, at)
                .unwrap()
                .is_none()
        );
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn actual_hand_brew_recovery_keeps_resolved_coffee_and_marks_without_debit() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history.db");
        let mut store = Store::open(&path, OpenOptions::new(Role::Authority).create(1)).unwrap();
        let authority = store.prepare_recipe_capture_authority().unwrap();
        let doc = RecipeDoc::from_value(serde_json::json!({
            "v": 1, "id": "recipe:example-filter", "name": "Example filter",
            "brew": {"method": "pourover", "doseG": 15, "water": {"mode": "ratio", "value": 15}, "tempC": 92},
            "steps": [
                {"id": "s_setup001", "kind": "instruction", "body": "Set up the brewer"},
                {"id": "s_pour0001", "kind": "pour", "target": {"mode": "total", "g": 225, "on": "cupScale"}, "advance": "manual"}
            ],
            "createdAt": 1, "updatedAt": 1
        })).unwrap();
        let mut core = CremaCore::new();
        let frozen = de1_domain::ShotSelections {
            bean: Some(
                serde_json::from_value(
                    serde_json::json!({"beanId":"bean:example-a", "name":"Example blend"}),
                )
                .unwrap(),
            ),
            grinder_id: Some("grinder:example-a".into()),
            grinder_name: Some("Example mill".into()),
            grind: Some("22".into()),
            ..Default::default()
        };
        core.set_shot_selections(frozen.clone());
        let at = RunNow {
            mono_ms: 0,
            wall_ms: 100_000,
        };
        let arm = core
            .recipe_attributed_arm(
                doc,
                RunArm {
                    cup: de1_domain::ResolveCup {
                        dose_g: Some(18.0),
                        dose_from: de1_domain::CupDoseFrom::Typed,
                        ..Default::default()
                    },
                    ..Default::default()
                },
                &RecipeFacts::default(),
                &authority,
                at,
            )
            .unwrap();
        let mut arm = session_commit(
            arm,
            CaptureRevision {
                authority,
                lineage: "example-filter".into(),
                revision: 0,
            },
        );
        arm.expected = None;
        assert!(matches!(
            store
                .apply("tab", 1, 0, &Write::RecipeCapture(Box::new(arm.clone())))
                .unwrap(),
            Applied::Done(_)
        ));
        let run = core.user_session.recipe_run.for_test().as_mut().unwrap();
        let at = RunNow {
            mono_ms: 1_000,
            wall_ms: 101_000,
        };
        assert!(
            run.action(
                &RunAction {
                    run_id: arm.run_id.clone(),
                    step_id: None,
                    action: RunActionKind::Start
                },
                at
            )
            .iter()
            .any(|e| matches!(e, RunEvent::Started))
        );
        let at = RunNow {
            mono_ms: 2_000,
            wall_ms: 102_000,
        };
        let events = run.action(
            &RunAction {
                run_id: arm.run_id.clone(),
                step_id: Some("s_setup001".into()),
                action: RunActionKind::Next,
            },
            at,
        );
        assert!(
            events
                .iter()
                .any(|e| matches!(e, RunEvent::StepChanged { index: 1, .. }))
        );
        let at = RunNow {
            mono_ms: 3_000,
            wall_ms: 103_000,
        };
        run.reading(
            &RunReading {
                role: DeviceRole::CupScale,
                weight_g: 108.0,
                flow_g_s: Some(2.0),
            },
            at,
        );
        // A later selection must not rewrite the arm's frozen bag and grind.
        core.set_shot_selections(de1_domain::ShotSelections {
            grind: Some("99".into()),
            ..Default::default()
        });
        let started = session_commit(
            core.recipe_local_checkpoint(at).unwrap(),
            arm.checkpoint.stamp,
        );
        assert!(matches!(
            store
                .apply(
                    "tab",
                    2,
                    0,
                    &Write::RecipeCapture(Box::new(started.clone()))
                )
                .unwrap(),
            Applied::Done(_)
        ));
        drop(core);
        drop(store);
        let mut store = Store::open(&path, OpenOptions::new(Role::Authority)).unwrap();
        let durable = store.recipe_capture_checkpoint().unwrap().unwrap();
        let at = RunNow {
            mono_ms: 0,
            wall_ms: 2_000_000,
        };
        let mut missing_frozen = durable.clone();
        let mut saved: Value = serde_json::from_str(&durable.session_json).unwrap();
        saved
            .as_object_mut()
            .unwrap()
            .remove("recipeBrewSelections");
        missing_frozen.session_json = saved.to_string();
        let mut resumed = CremaCore::new();
        assert!(
            resumed
                .recipe_resume_local(&missing_frozen, &durable.stamp, at)
                .is_err()
        );
        assert!(resumed.recipe_run_view().is_none());
        let change = resumed
            .recipe_resume_local(&durable, &durable.stamp, at)
            .unwrap()
            .unwrap();
        let row = change.summary_row.as_ref().unwrap();
        assert!(!row.run_only && row.is_brew_log() && !row.is_manual_log());
        assert_eq!(row.brew_method.as_deref(), Some("pourover"));
        assert_eq!(row.metadata.dose, Some(18.0));
        assert_eq!(row.metadata.water_g, Some(108.0));
        assert_eq!(row.metadata.yield_out, None);
        assert_eq!(row.brew_temp_target, Some(92.0));
        assert_eq!(row.bean, frozen.bean);
        assert_eq!(row.grinder_id, frozen.grinder_id);
        assert_eq!(row.metadata.grinder_setting, frozen.grind);
        assert_eq!(row.bag_debit, Some(0.0));
        assert!(row.record.samples.is_empty() && row.machine.is_none());
        let series = row.brew_series.as_ref().unwrap();
        assert!(series.samples.is_empty());
        assert!(series.stage_marks.iter().any(|m| m.step_index == 1));
        let link = row.run.as_ref().unwrap();
        assert_eq!(link.step_id, "s_pour0001");
        assert_eq!((link.step_no, link.step_count), (2, 2));
        let id = row.id.clone();
        let close = session_commit(change, durable.stamp);
        let record: Value = serde_json::from_str(close.closed_run_json.as_ref().unwrap()).unwrap();
        assert_eq!(record["summaryShotId"], id);
        assert_eq!(record["resolvedBrew"]["doseG"].as_f64(), Some(18.0));
        assert_eq!(record["resolvedBrew"]["waterG"].as_f64(), Some(270.0));
        assert!(
            record["parts"]
                .as_array()
                .unwrap()
                .iter()
                .all(|p| p.get("shotId").is_none())
        );
        // No recovery may debit the known bag or manufacture a live sample.
        let mut invalids = Vec::new();
        for (key, value) in [
            ("bagDebit", serde_json::json!(18)),
            ("brewMethod", serde_json::json!("espresso")),
            (
                "brewSeries",
                serde_json::json!({"samples":[{"elapsedMs":1,"weightG":2}],"stageMarks":[]}),
            ),
        ] {
            let mut wrong = close.clone();
            let mut v: Value = serde_json::from_str(&wrong.rows[0].row_json).unwrap();
            v[key] = value;
            wrong.rows[0] = RowIn::new(v.to_string());
            invalids.push(wrong);
        }
        let mut wrong = close.clone();
        let mut v: Value = serde_json::from_str(&wrong.rows[0].row_json).unwrap();
        v["metadata"]["dose"] = serde_json::json!(15);
        wrong.rows[0] = RowIn::new(v.to_string());
        invalids.push(wrong);
        let seq = 3 + invalids.len() as u64;
        for (i, wrong) in invalids.into_iter().enumerate() {
            assert!(matches!(
                store
                    .apply(
                        "tab",
                        3 + i as u64,
                        0,
                        &Write::RecipeCapture(Box::new(wrong))
                    )
                    .unwrap(),
                Applied::Refused { .. }
            ));
            assert!(store.recipe_capture_committed(&started).unwrap());
            assert!(store.get(std::slice::from_ref(&id)).unwrap().is_empty());
        }
        let cut = store.portable_export_begin().unwrap();
        let write = Write::RecipeCapture(Box::new(close.clone()));
        store.faults().fail_at("recipe_capture.checkpoint", 0);
        assert!(store.apply("tab", seq, 0, &write).is_err());
        assert!(store.recipe_capture_committed(&started).unwrap());
        store.faults().fail_at("apply.committed", 0);
        assert!(store.apply("tab", seq, 0, &write).is_err());
        assert!(store.recipe_capture_committed(&close).unwrap());
        assert_eq!(store.get_run(&close.run_id).unwrap(), close.closed_run_json);
        assert_eq!(
            store.get(std::slice::from_ref(&id)).unwrap()[0].row_json,
            close.rows[0].row_json
        );
        assert!(store.export_next(cut.token, 10).unwrap().is_empty());
        assert!(
            store
                .portable_export_runs_after(cut.token, "", 10)
                .unwrap()
                .is_empty()
        );
        store.export_end(cut.token).unwrap();
        let after = store.portable_export_begin().unwrap();
        assert_eq!(after.count, 1);
        assert_eq!(
            store.export_next(after.token, 10).unwrap()[0].row_json,
            close.rows[0].row_json
        );
        assert_eq!(
            store
                .portable_export_runs_after(after.token, "", 10)
                .unwrap(),
            vec![close.closed_run_json.unwrap()]
        );
        store.export_end(after.token).unwrap();
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn live_rearm_and_checked_resume_freeze_only_the_current_cups_selections() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history.db");
        let mut store = Store::open(&path, OpenOptions::new(Role::Authority).create(1)).unwrap();
        let authority = store.prepare_recipe_capture_authority().unwrap();
        let doc = RecipeDoc::from_value(serde_json::json!({
            "v":1,"id":"recipe:example","name":"Example coffee",
            "steps":[{"id":"s_pour0001","kind":"pour","target":{"mode":"total","g":270,"on":"cupScale"},"advance":"manual"}],
            "brew":{"method":"pourover","doseG":18,"water":{"mode":"grams","value":270}},
            "createdAt":1,"updatedAt":1
        })).unwrap();
        let selections = |suffix: &str, grind: &str| {
            de1_domain::ShotSelections {
            bean: Some(serde_json::from_value(serde_json::json!({
                "beanId":format!("bean:example-{suffix}"),"name":format!("Example blend {suffix}")
            })).unwrap()),
            grinder_id: Some(format!("grinder:example-{suffix}")),
            grinder_name: Some(format!("Example mill {suffix}")),
            grind: Some(grind.into()),
            ..Default::default()
        }
        };
        let a = selections("a", "10");
        let b = selections("b", "20");
        let c = selections("c", "30");
        let d = selections("d", "40");
        let time = |mono_ms, wall_ms| RunNow { mono_ms, wall_ms };
        let bag = |suffix: &str| BrewDebitBag {
            bean_id: format!("bean:example-{suffix}"),
            weight: de1_domain::BagWeight {
                remaining: 50.0,
                bag_size: 100.0,
            },
        };
        let apply_input = |core: &mut CremaCore, kind, at, bag: Option<&BrewDebitBag>| {
            let run_id = core
                .user_session
                .recipe_run
                .as_ref()
                .unwrap()
                .run_id()
                .to_owned();
            let RecipeHandChange::Checkpoint { change, output } = core
                .recipe_live_hand_input(
                    RecipeHandInput::Action(RunAction {
                        run_id,
                        step_id: (kind == RunActionKind::Next).then(|| "s_pour0001".into()),
                        action: kind,
                    }),
                    at,
                    bag,
                )
                .unwrap()
            else {
                panic!("expected discrete checkpoint")
            };
            assert!(output.commands.is_empty());
            *change
        };
        let mut seq = 0;
        let mut persist = |store: &mut Store, c: RecipeCaptureCommit| {
            seq += 1;
            assert!(matches!(
                store
                    .apply("tab", seq, 0, &Write::RecipeCapture(Box::new(c.clone())))
                    .unwrap(),
                Applied::Done(_)
            ));
            assert!(store.recipe_capture_committed(&c).unwrap());
            c
        };
        let assert_snapshot =
            |checkpoint: &CaptureCheckpoint, selection: &de1_domain::ShotSelections| {
                let snapshot: SessionSnapshot =
                    serde_json::from_str(&checkpoint.session_json).unwrap();
                assert_eq!(snapshot.recipe_brew_selections.as_ref(), Some(selection));
            };
        let assert_summary = |change: &RecipeSessionChange,
                              selection: &de1_domain::ShotSelections,
                              bag: &BrewDebitBag| {
            let row = change.summary_row.as_ref().unwrap();
            assert_eq!(row.bean, selection.bean);
            assert_eq!(row.grinder_id, selection.grinder_id);
            assert_eq!(row.grinder_model, selection.grinder_name);
            assert_eq!(row.metadata.grinder_setting, selection.grind);
            let plan = change.brew_debit.as_ref().unwrap();
            assert_eq!(plan.row_id, row.id);
            assert_eq!(plan.bag.as_ref(), Some(bag));
            assert_eq!(plan.debit.bag_debit, Some(18.0));
            assert_eq!(plan.debit.remaining, Some(32.0));
            assert_eq!(row.bag_debit, Some(18.0));
        };
        let mut core = CremaCore::new();
        core.set_shot_selections(a.clone());
        let mut arm = session_commit(
            core.recipe_attributed_arm(
                doc,
                RunArm::default(),
                &RecipeFacts::default(),
                &authority,
                time(0, 100_000),
            )
            .unwrap(),
            CaptureRevision {
                authority,
                lineage: "example-selection".into(),
                revision: 0,
            },
        );
        arm.expected = None;
        let mut last = persist(&mut store, arm);
        assert_snapshot(&last.checkpoint, &a);
        last = persist(
            &mut store,
            session_commit(
                apply_input(&mut core, RunActionKind::Start, time(1_000, 101_000), None),
                last.checkpoint.stamp,
            ),
        );
        let first = last.run_id.clone();
        // The next pick cannot rewrite the running cup. The real complete
        // event drafts A before the automatically rearmed cup receives B.
        core.set_shot_selections(b.clone());
        let bag_a = bag("a");
        let close = apply_input(
            &mut core,
            RunActionKind::Next,
            time(2_000, 102_000),
            Some(&bag_a),
        );
        assert_summary(&close, &a, &bag_a);
        let first_row = close.summary_row.as_ref().unwrap().id.clone();
        last = persist(&mut store, session_commit(close, last.checkpoint.stamp));
        assert_snapshot(&last.checkpoint, &b);
        let second = last.checkpoint.open_run.as_ref().unwrap().run_id.clone();
        assert_ne!(first, second);
        // C picked while armed is checkpointed before input. An unseeded
        // fresh core cannot replace C with its default empty selection.
        core.set_shot_selections(c.clone());
        last = persist(
            &mut store,
            session_commit(
                core.recipe_local_checkpoint(time(2_000, 102_000)).unwrap(),
                last.checkpoint.stamp,
            ),
        );
        assert_snapshot(&last.checkpoint, &c);
        drop(core);
        drop(store);
        let mut store = Store::open(&path, OpenOptions::new(Role::Authority)).unwrap();
        let durable = store.recipe_capture_checkpoint().unwrap().unwrap();
        let mut core = CremaCore::new();
        let change = core
            .recipe_resume_local(&durable, &durable.stamp, time(0, 103_000))
            .unwrap()
            .unwrap();
        last = persist(&mut store, session_commit(change, durable.stamp));
        assert_snapshot(&last.checkpoint, &c);
        last = persist(
            &mut store,
            session_commit(
                apply_input(&mut core, RunActionKind::Start, time(1_000, 104_000), None),
                last.checkpoint.stamp,
            ),
        );
        assert_eq!(last.run_id, second);
        core.set_shot_selections(d.clone());
        last = persist(
            &mut store,
            session_commit(
                core.recipe_local_checkpoint(time(1_000, 104_000)).unwrap(),
                last.checkpoint.stamp,
            ),
        );
        assert_snapshot(&last.checkpoint, &c);
        drop(core);
        drop(store);
        let mut store = Store::open(&path, OpenOptions::new(Role::Authority)).unwrap();
        let durable = store.recipe_capture_checkpoint().unwrap().unwrap();
        let mut core = CremaCore::new();
        // Even when a fresh shell seeds D, checked recovery of the running
        // cup retains C. Its later real live close can debit C only once.
        core.set_shot_selections(d.clone());
        let change = core
            .recipe_resume_local(&durable, &durable.stamp, time(0, 105_000))
            .unwrap()
            .unwrap();
        last = persist(&mut store, session_commit(change, durable.stamp));
        assert_snapshot(&last.checkpoint, &c);
        let bag_c = bag("c");
        let close = apply_input(
            &mut core,
            RunActionKind::Next,
            time(1_000, 106_000),
            Some(&bag_c),
        );
        assert_summary(&close, &c, &bag_c);
        let second_row = close.summary_row.as_ref().unwrap().id.clone();
        last = persist(&mut store, session_commit(close, last.checkpoint.stamp));
        assert_snapshot(&last.checkpoint, &d);
        assert_ne!(first_row, second_row);
        assert_eq!(store.get(&[first_row, second_row]).unwrap().len(), 2);
        // A deliberately empty pick from a fresh shell is different from
        // an unseeded restore: it may replace the persisted next-arm D.
        drop(core);
        let durable = store.recipe_capture_checkpoint().unwrap().unwrap();
        let mut core = CremaCore::new();
        core.set_shot_selections(de1_domain::ShotSelections::default());
        let change = core
            .recipe_resume_local(&durable, &durable.stamp, time(0, 107_000))
            .unwrap()
            .unwrap();
        last = persist(&mut store, session_commit(change, durable.stamp));
        assert_snapshot(&last.checkpoint, &de1_domain::ShotSelections::default());
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn live_brew_summary_and_component_shots_share_one_ordered_close() {
        // Exercise hand-only, mixed hand-final and mixed shot-final runs with
        // the actual app hand inputs and actual physical shot capture path.
        for shot_first in [None, Some(true), Some(false)] {
            let dir = tempfile::tempdir().unwrap();
            let mut store = Store::open(
                dir.path().join("history.db"),
                OpenOptions::new(Role::Authority).create(1),
            )
            .unwrap();
            let authority = store.prepare_recipe_capture_authority().unwrap();
            let hand = serde_json::json!({"id":"s_pour0001", "kind":"pour", "target":{"mode":"total","g":270,"on":"cupScale"}, "advance":"manual"});
            let shot = serde_json::json!({"id":"s_shot0001", "kind":"shot", "profile":{"type":"profile","id":"profile:example","name":"Example"}, "doseG":18,"yieldTarget":{"mode":"grams","value":36}});
            // A newer recipe may carry informational unknown instructions
            // and skipped machine/device steps. They keep their actual
            // ordinals and Manual fallback parts without becoming shots.
            let unknown_hand = serde_json::json!({"id":"s_future01", "kind":"futureHand", "group":"hand", "label":"Swirl"});
            let unknown_machine =
                serde_json::json!({"id":"s_future02", "kind":"futureMachine", "group":"machine"});
            let unknown_device =
                serde_json::json!({"id":"s_future03", "kind":"futureDevice", "group":"device"});
            let steps = match shot_first {
                None => vec![unknown_hand, unknown_machine, unknown_device, hand],
                Some(true) => vec![shot, unknown_hand, unknown_machine, unknown_device, hand],
                Some(false) => vec![unknown_hand, unknown_machine, unknown_device, hand, shot],
            };
            let doc = RecipeDoc::from_value(serde_json::json!({"v":1,"id":"recipe:example-mixed","name":"Example coffee", "steps":steps,"brew":{"method":"pourover","doseG":18,"water":{"mode":"grams","value":270}},"createdAt":1,"updatedAt":1})).unwrap();
            let mut core = CremaCore::new();
            core.on_notification(crate::Source::De1State, &[2, 0], 0);
            core.set_shot_selections(de1_domain::ShotSelections {
                bean: Some(
                    serde_json::from_value(
                        serde_json::json!({"beanId":"bean:example","name":"Example bean"}),
                    )
                    .unwrap(),
                ),
                grind: Some("22".into()),
                ..Default::default()
            });
            if shot_first.is_some() {
                let mut profile = de1_domain::blank_profile(&de1_domain::BrewDefaults::default());
                profile.id = "profile:example".into();
                profile.dose = 18.0;
                core.adopt_desired_profile(Some(&profile), &CupChanges::default());
                core.hold_test_desired();
            }
            core.set_cup_dose_reading(18.0, Duration::ZERO, 100_000);
            let time = |mono_ms| RunNow {
                mono_ms,
                wall_ms: 100_000 + mono_ms,
            };
            let change = core
                .recipe_attributed_arm(
                    doc,
                    RunArm::default(),
                    &RecipeFacts::default(),
                    &authority,
                    time(0),
                )
                .unwrap();
            let mut last = session_commit(
                change,
                CaptureRevision {
                    authority: authority.clone(),
                    lineage: "local-example".into(),
                    revision: 0,
                },
            );
            last.expected = None;
            let mut seq = 1;
            assert!(matches!(
                store
                    .apply("tab", seq, 0, &Write::RecipeCapture(Box::new(last.clone())))
                    .unwrap(),
                Applied::Done(_)
            ));
            let run_id = last.run_id.clone();
            let bag = BrewDebitBag {
                bean_id: "bean:example".into(),
                weight: de1_domain::BagWeight {
                    remaining: 12.0,
                    bag_size: 100.0,
                },
            };
            let action = |action, step_id: Option<&str>| {
                RecipeHandInput::Action(RunAction {
                    run_id: run_id.clone(),
                    step_id: step_id.map(str::to_owned),
                    action,
                })
            };
            let mut prior_shot = None;
            let mut library_marker = None;
            if shot_first == Some(true) {
                core.recipe_shot_mint = || "shot:component-before-hand".into();
                kept_shot(&mut core, 1_000);
                let mut capture = captured(&mut core);
                assert!(!capture.needs_brew_summary());
                let before = BrewDebitBag {
                    weight: de1_domain::BagWeight {
                        remaining: 30.0,
                        bag_size: 100.0,
                    },
                    ..bag.clone()
                };
                let wrong = BrewDebitBag {
                    bean_id: "bean:other".into(),
                    ..before.clone()
                };
                assert!(capture.plan_component_debit(Some(&wrong), None).is_err());
                capture
                    .plan_component_debit(Some(&before), Some(99.0))
                    .unwrap();
                assert!(capture.plan_component_debit(Some(&before), None).is_err());
                let component = capture.component_debit.as_ref().unwrap();
                assert_eq!(component.dose_g, Some(18.0));
                assert_eq!(component.post_bag().as_ref(), Some(&bag));
                assert_eq!(capture.shot.bag_debit, Some(18.0));
                prior_shot = Some(capture.shot.id.clone());
                last = capture_commit(capture, Some(last.checkpoint.stamp), &authority);
                seq += 1;
                assert!(matches!(
                    store
                        .apply("tab", seq, 0, &Write::RecipeCapture(Box::new(last.clone())))
                        .unwrap(),
                    Applied::Done(_)
                ));
                let item = RecipeCaptureJournalItem {
                    tab: "tab".into(),
                    seq,
                    at_ms: 0,
                    capture: last.clone(),
                };
                let RecipeCaptureLibraryEffects::Apply { marker, updates } = store
                    .recipe_capture_library_effects(&item, None, std::slice::from_ref(&before))
                    .unwrap()
                else {
                    panic!("component effect")
                };
                assert_eq!(updates.len(), 1);
                assert_eq!(updates[0].before, before.weight);
                assert_eq!(updates[0].remaining, bag.weight.remaining);
                assert!(!updates[0].emptied);
                library_marker = Some(marker);
                assert_eq!(
                    store
                        .recipe_capture_library_effects(
                            &item,
                            library_marker.as_ref(),
                            std::slice::from_ref(&bag)
                        )
                        .unwrap(),
                    RecipeCaptureLibraryEffects::AlreadyApplied
                );
            } else {
                let RecipeHandChange::Checkpoint { change, output } = core
                    .recipe_live_hand_input(action(RunActionKind::Start, None), time(1_000), None)
                    .unwrap()
                else {
                    panic!("start checkpoint")
                };
                assert!(output.commands.is_empty());
                assert!(change.session_only && change.summary_row.is_none());
                last = session_commit(*change, last.checkpoint.stamp);
                seq += 1;
                assert!(matches!(
                    store
                        .apply("tab", seq, 0, &Write::RecipeCapture(Box::new(last.clone())))
                        .unwrap(),
                    Applied::Done(_)
                ));
            }
            let RecipeHandChange::Checkpoint { change, output } = core
                .recipe_live_hand_input(
                    action(RunActionKind::Next, Some("s_future01")),
                    time(13_000),
                    None,
                )
                .unwrap()
            else {
                panic!("informational hand step checkpoint")
            };
            assert!(output.commands.is_empty() && change.session_only);
            last = session_commit(*change, last.checkpoint.stamp);
            seq += 1;
            assert!(matches!(
                store
                    .apply("tab", seq, 0, &Write::RecipeCapture(Box::new(last.clone())))
                    .unwrap(),
                Applied::Done(_)
            ));
            // Real live series, never a checkpoint per sample.
            for (at, weight) in [(14_000, 100.0), (14_300, 150.0)] {
                let RecipeHandChange::Observed(events) = core
                    .recipe_live_hand_input(
                        RecipeHandInput::Reading(RunReading {
                            role: DeviceRole::CupScale,
                            weight_g: weight,
                            flow_g_s: Some(2.0),
                        }),
                        time(at),
                        None,
                    )
                    .unwrap()
                else {
                    panic!("sample is not a write")
                };
                assert!(events.iter().any(|e| matches!(e, RunEvent::Sample(_))));
            }
            let before_cut = store.portable_export_begin().unwrap();
            let wrong_bag = BrewDebitBag {
                bean_id: "bean:other".into(),
                ..bag.clone()
            };
            let mut close = if shot_first == Some(false) {
                let RecipeHandChange::Checkpoint { change, output } = core
                    .recipe_live_hand_input(
                        action(RunActionKind::Next, Some("s_pour0001")),
                        time(15_000),
                        None,
                    )
                    .unwrap()
                else {
                    panic!("step checkpoint")
                };
                assert!(output.commands.is_empty() && change.session_only);
                last = session_commit(*change, last.checkpoint.stamp);
                seq += 1;
                assert!(matches!(
                    store
                        .apply("tab", seq, 0, &Write::RecipeCapture(Box::new(last.clone())))
                        .unwrap(),
                    Applied::Done(_)
                ));
                core.recipe_shot_mint = || "shot:component-after-hand".into();
                start_shot(&mut core, 16_000, true);
                // A future selection delivered during the physical final shot
                // belongs to the next arm, not either of its closing rows.
                let next_selection = de1_domain::ShotSelections {
                    bean: Some(
                        serde_json::from_value(
                            serde_json::json!({"beanId":"bean:example-next","name":"Example next"}),
                        )
                        .unwrap(),
                    ),
                    grinder_id: Some("grinder:example-next".into()),
                    grind: Some("33".into()),
                    ..Default::default()
                };
                core.set_shot_selections(next_selection.clone());
                core.on_notification(crate::Source::De1State, &[2, 0], 28_000);
                let mut capture = captured(&mut core);
                let snapshot: SessionSnapshot =
                    serde_json::from_str(&capture.session_json).unwrap();
                assert_eq!(
                    snapshot.recipe_brew_selections.as_ref(),
                    Some(&next_selection)
                );
                assert_eq!(
                    capture.shot.bean.as_ref().unwrap().bean_id.as_deref(),
                    Some("bean:example")
                );
                assert!(capture.needs_brew_summary());
                // The same-bag closing component must already carry its
                // existing effect, and the summary then takes the balance.
                assert!(capture.finish_brew_summary(Some(&bag)).is_err());
                let before = BrewDebitBag {
                    weight: de1_domain::BagWeight {
                        remaining: 30.0,
                        bag_size: 100.0,
                    },
                    ..bag.clone()
                };
                let wrong = BrewDebitBag {
                    bean_id: "bean:other".into(),
                    ..before.clone()
                };
                assert!(capture.plan_component_debit(Some(&wrong), None).is_err());
                capture
                    .plan_component_debit(Some(&before), Some(99.0))
                    .unwrap();
                assert!(capture.plan_component_debit(Some(&before), None).is_err());
                let component = capture.component_debit.as_ref().unwrap();
                assert_eq!(component.dose_g, Some(18.0));
                assert_eq!(component.post_bag().as_ref(), Some(&bag));
                assert_eq!(capture.shot.bag_debit, Some(18.0));
                assert!(capture.finish_brew_summary(Some(&wrong_bag)).is_err());
                assert!(capture.finish_brew_summary(Some(&before)).is_err());
                assert!(capture.needs_brew_summary());
                // The caller supplies the balance after the component's own
                // ordered effect; the summary takes only what remains.
                capture.finish_brew_summary(Some(&bag)).unwrap();
                assert!(capture.finish_brew_summary(Some(&bag)).is_err());
                prior_shot = Some(capture.shot.id.clone());
                capture_commit(capture, Some(last.checkpoint.stamp.clone()), &authority)
            } else {
                assert!(
                    core.recipe_live_hand_input(
                        action(RunActionKind::Next, Some("s_pour0001")),
                        time(15_000),
                        Some(&wrong_bag)
                    )
                    .is_err()
                );
                assert_eq!(
                    core.user_session.recipe_run.as_ref().unwrap().run_id(),
                    run_id
                );
                let RecipeHandChange::Checkpoint { change, output } = core
                    .recipe_live_hand_input(
                        action(RunActionKind::Next, Some("s_pour0001")),
                        time(15_000),
                        Some(&bag),
                    )
                    .unwrap()
                else {
                    panic!("close checkpoint")
                };
                assert!(output.commands.is_empty());
                session_commit(*change, last.checkpoint.stamp.clone())
            };
            close.expected_library_effect = library_marker.clone();
            let plan = close.brew_debit.as_ref().unwrap();
            let summary = close
                .rows
                .iter()
                .find_map(|row| {
                    let s = StoredShot::from_json(&row.row_json).ok()?;
                    (s.id == plan.row_id).then_some(s)
                })
                .unwrap();
            assert_eq!(plan.bag.as_ref(), Some(&bag));
            assert_eq!(plan.debit.bag_debit, Some(12.0));
            assert_eq!(plan.debit.remaining, Some(0.0));
            assert!(plan.debit.emptied);
            assert_eq!(summary.bag_debit, Some(12.0));
            assert_eq!(summary.metadata.water_g, Some(150.0));
            assert!(summary.record.samples.is_empty());
            let series = summary.brew_series.as_ref().unwrap();
            assert_eq!(
                series
                    .samples
                    .iter()
                    .map(|s| s.weight_g)
                    .collect::<Vec<_>>(),
                vec![100.0, 150.0]
            );
            let unknown_index = u64::from(shot_first == Some(true));
            assert_eq!(
                series
                    .stage_marks
                    .iter()
                    .map(|m| m.step_index)
                    .collect::<Vec<_>>(),
                vec![unknown_index, unknown_index + 3]
            );
            assert_eq!(
                u64::from(summary.run.as_ref().unwrap().step_no),
                unknown_index + 4
            );
            let record: Value =
                serde_json::from_str(close.closed_run_json.as_ref().unwrap()).unwrap();
            assert_eq!(record["summaryShotId"], summary.id);
            assert_eq!(record["summaryBrewLive"], true);
            let index = usize::try_from(unknown_index).unwrap();
            assert_eq!(record["parts"][index]["status"], "done");
            assert_eq!(record["parts"][index + 1]["status"], "skipped");
            assert_eq!(record["parts"][index + 2]["status"], "skipped");
            if let Some(shot_id) = &prior_shot {
                assert_eq!(
                    record["parts"][if shot_first == Some(false) { 4 } else { 0 }]["shotId"]
                        .as_str(),
                    Some(shot_id.as_str())
                );
            }
            let mut missing_plan = close.clone();
            missing_plan.brew_debit = None;
            let mut wrong_plan = close.clone();
            wrong_plan.brew_debit.as_mut().unwrap().row_id = "shot:wrong".into();
            let mut missing_summary = close.clone();
            missing_summary
                .rows
                .retain(|row| StoredShot::from_json(&row.row_json).unwrap().id != summary.id);
            let mut wrong_origin = close.clone();
            let mut v = record.clone();
            v.as_object_mut().unwrap().remove("summaryBrewLive");
            wrong_origin.closed_run_json = Some(v.to_string());
            let mut invalids = vec![missing_plan, wrong_plan, missing_summary, wrong_origin];
            let mut invalid_part = close.clone();
            let mut v = record.clone();
            v["parts"][index + 1]["status"] = serde_json::json!("done");
            invalid_part.closed_run_json = Some(v.to_string());
            invalids.push(invalid_part);
            for non_hand_index in [unknown_index + 1, unknown_index + 2] {
                let mut bad_stage = close.clone();
                let mut row = summary.clone();
                row.brew_series.as_mut().unwrap().stage_marks[0].step_index = non_hand_index;
                let payload = bad_stage
                    .rows
                    .iter_mut()
                    .find(|r| StoredShot::from_json(&r.row_json).unwrap().id == summary.id)
                    .unwrap();
                payload.row_json = row.to_json().unwrap();
                invalids.push(bad_stage);
            }
            if shot_first == Some(false) {
                let mut unstamped = close.clone();
                let component = unstamped
                    .rows
                    .iter_mut()
                    .find(|row| StoredShot::from_json(&row.row_json).unwrap().id != summary.id)
                    .unwrap();
                let mut row: Value = serde_json::from_str(&component.row_json).unwrap();
                assert!(row.as_object_mut().unwrap().remove("bagDebit").is_some());
                component.row_json = row.to_string();
                invalids.push(unstamped);
                let mut wrong_chain = close.clone();
                let component = wrong_chain.component_debit.as_mut().unwrap();
                // This modified component is internally consistent: the
                // existing rule would take 18 from 31, but the summary's
                // 12g before balance no longer follows it.
                component.bag.as_mut().unwrap().weight.remaining = 31.0;
                component.debit.remaining = Some(13.0);
                invalids.push(wrong_chain);
                let mut wrong_row = close.clone();
                wrong_row.component_debit.as_mut().unwrap().row_id = "shot:wrong-component".into();
                invalids.push(wrong_row);
            }
            for wrong in invalids {
                seq += 1;
                assert!(matches!(
                    store
                        .apply("tab", seq, 0, &Write::RecipeCapture(Box::new(wrong)))
                        .unwrap(),
                    Applied::Refused { .. }
                ));
                assert!(store.recipe_capture_committed(&last).unwrap());
                assert!(
                    store
                        .get(std::slice::from_ref(&summary.id))
                        .unwrap()
                        .is_empty()
                );
                assert!(store.get_run(&run_id).unwrap().is_none());
            }
            seq += 1;
            // The trusted shell persists the exact actual close and its
            // debit plan before sending the write, never reconstructs it
            // from mutable selection or telemetry on an uncertain result.
            let pending = RecipeCaptureJournalItem {
                tab: "tab".into(),
                seq,
                at_ms: 0,
                capture: close.clone(),
            };
            let bytes = serde_json::to_vec(&pending).unwrap();
            let pending: RecipeCaptureJournalItem = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(pending.capture, close);
            assert_eq!(serde_json::to_vec(&pending).unwrap(), bytes);
            assert_eq!(
                store.recipe_capture_delivery(&pending).unwrap(),
                RecipeCaptureDelivery::Ready
            );
            let library_before = BrewDebitBag {
                weight: de1_domain::BagWeight {
                    remaining: if shot_first == Some(false) {
                        30.0
                    } else {
                        12.0
                    },
                    bag_size: 100.0,
                },
                ..bag.clone()
            };
            assert!(matches!(
                store
                    .recipe_capture_library_effects(
                        &pending,
                        library_marker.as_ref(),
                        std::slice::from_ref(&library_before)
                    )
                    .unwrap(),
                RecipeCaptureLibraryEffects::Blocked { .. }
            ));
            let write = Write::RecipeCapture(Box::new(pending.capture.clone()));
            store.faults().fail_at("recipe_capture.checkpoint", 0);
            assert!(
                store
                    .apply(&pending.tab, pending.seq, pending.at_ms, &write)
                    .is_err()
            );
            assert!(store.recipe_capture_committed(&last).unwrap());
            assert_eq!(
                store.recipe_capture_delivery(&pending).unwrap(),
                RecipeCaptureDelivery::Ready
            );
            store.faults().fail_at("apply.committed", 0);
            assert!(
                store
                    .apply(&pending.tab, pending.seq, pending.at_ms, &write)
                    .is_err()
            );
            assert!(store.recipe_capture_committed(&close).unwrap());
            assert_eq!(
                store.recipe_capture_delivery(&pending).unwrap(),
                RecipeCaptureDelivery::Committed
            );
            let mut wrong_tab = pending.clone();
            wrong_tab.tab = "other-example-tab".into();
            let mut wrong_seq = pending.clone();
            wrong_seq.seq += 1;
            let mut wrong_time = pending.clone();
            wrong_time.at_ms += 1;
            for wrong in [&wrong_tab, &wrong_seq, &wrong_time] {
                assert!(matches!(
                    store
                        .recipe_capture_library_effects(
                            wrong,
                            library_marker.as_ref(),
                            std::slice::from_ref(&library_before)
                        )
                        .unwrap(),
                    RecipeCaptureLibraryEffects::Blocked { .. }
                ));
            }
            let mut wrong_balance = library_before.clone();
            wrong_balance.weight.remaining += 1.0;
            assert!(matches!(
                store
                    .recipe_capture_library_effects(
                        &pending,
                        library_marker.as_ref(),
                        &[wrong_balance]
                    )
                    .unwrap(),
                RecipeCaptureLibraryEffects::Blocked { .. }
            ));
            if library_marker.is_some() {
                assert!(matches!(
                    store
                        .recipe_capture_library_effects(
                            &pending,
                            None,
                            std::slice::from_ref(&library_before)
                        )
                        .unwrap(),
                    RecipeCaptureLibraryEffects::Blocked { .. }
                ));
            }
            // After the exact SQLite receipt one atomic library CAS covers all
            // newly debited rows. In the shot-final case it is 30→0, not
            // independent 30→12 and 12→0 saves that could tear at a crash.
            let RecipeCaptureLibraryEffects::Apply { marker, updates } = store
                .recipe_capture_library_effects(
                    &pending,
                    library_marker.as_ref(),
                    std::slice::from_ref(&library_before),
                )
                .unwrap()
            else {
                panic!("exact ordered capture effects")
            };
            assert_eq!(updates.len(), 1);
            assert_eq!(updates[0].bean_id, bag.bean_id);
            assert_eq!(updates[0].before, library_before.weight);
            assert_eq!(updates[0].remaining, 0.0);
            assert!(updates[0].emptied);
            let mut after = library_before;
            after.weight.remaining = 0.0;
            let marker: de1_history::store::RecipeCaptureEffectMarker =
                serde_json::from_str(&serde_json::to_string(&marker).unwrap()).unwrap();
            // Lost acknowledgement after saving both marker and weights is
            // reconciled without another debit; saving only weights is not.
            assert_eq!(
                store
                    .recipe_capture_library_effects(
                        &pending,
                        Some(&marker),
                        std::slice::from_ref(&after)
                    )
                    .unwrap(),
                RecipeCaptureLibraryEffects::AlreadyApplied
            );
            assert!(matches!(
                store
                    .recipe_capture_library_effects(&pending, library_marker.as_ref(), &[after])
                    .unwrap(),
                RecipeCaptureLibraryEffects::Blocked { .. }
            ));
            for wrong in [&wrong_tab, &wrong_seq, &wrong_time] {
                assert!(matches!(
                    store
                        .recipe_capture_library_effects(wrong, Some(&marker), &[])
                        .unwrap(),
                    RecipeCaptureLibraryEffects::Blocked { .. }
                ));
            }
            let mut changed = pending.clone();
            changed
                .capture
                .brew_debit
                .as_mut()
                .unwrap()
                .bag
                .as_mut()
                .unwrap()
                .weight
                .remaining += 1.0;
            assert!(matches!(
                store.recipe_capture_delivery(&changed).unwrap(),
                RecipeCaptureDelivery::Blocked { .. }
            ));
            assert_eq!(store.get_run(&run_id).unwrap(), close.closed_run_json);
            // X42: the mid-run cut holds the run's linked shots, not its record.
            let held = store.export_next(before_cut.token, 10).unwrap();
            assert_eq!(u32::try_from(held.len()).unwrap(), before_cut.count);
            assert!(held.iter().all(|row| {
                serde_json::from_str::<Value>(&row.row_json).unwrap()["run"]["runId"] == *run_id
            }));
            assert!(
                store
                    .portable_export_runs_after(before_cut.token, "", 10)
                    .unwrap()
                    .is_empty()
            );
            store.export_end(before_cut.token).unwrap();
            let cut = store.portable_export_begin().unwrap();
            assert_eq!(cut.count, 1 + u32::from(prior_shot.is_some()));
            let exported = store.export_next(cut.token, 10).unwrap();
            assert!(
                exported
                    .iter()
                    .any(|r| StoredShot::from_json(&r.row_json).unwrap().id == summary.id)
            );
            if let Some(shot_id) = prior_shot {
                assert!(
                    exported
                        .iter()
                        .any(|r| StoredShot::from_json(&r.row_json).unwrap().id == shot_id)
                );
            }
            store.export_end(cut.token).unwrap();
            assert!(
                core.recipe_live_hand_input(
                    action(RunActionKind::Next, Some("s_pour0001")),
                    time(30_000),
                    Some(&bag)
                )
                .is_err()
            );
            // An older payload-only receipt cannot authorize even an exact
            // effect marker; the original RPC proof is indispensable.
            let raw: String = store
                .raw()
                .query_row(
                    "SELECT value FROM meta WHERE key = 'recipe_capture_checkpoint'",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            let mut old: Value = serde_json::from_str(&raw).unwrap();
            assert!(old.as_object_mut().unwrap().remove("rpc").is_some());
            store
                .raw()
                .execute(
                    "UPDATE meta SET value = ?1 WHERE key = 'recipe_capture_checkpoint'",
                    [old.to_string()],
                )
                .unwrap();
            assert!(store.recipe_capture_committed(&close).unwrap());
            assert!(matches!(
                store
                    .recipe_capture_library_effects(&pending, Some(&marker), &[])
                    .unwrap(),
                RecipeCaptureLibraryEffects::Blocked { .. }
            ));
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn resume_timeout_with_durable_shot_closes_without_a_new_row() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(
            dir.path().join("history.db"),
            OpenOptions::new(Role::Authority).create(1),
        )
        .unwrap();
        let authority = store.prepare_recipe_capture_authority().unwrap();
        let mut core = attributed_core(2);
        core.recipe_shot_mint = || "shot:timeout-owner".into();
        kept_shot(&mut core, 1_000);
        let first = capture_commit(captured(&mut core), None, &authority);
        assert!(matches!(
            store
                .apply("tab", 1, 0, &Write::RecipeCapture(Box::new(first.clone())))
                .unwrap(),
            Applied::Done(_)
        ));
        let durable = store.recipe_capture_checkpoint().unwrap().unwrap();
        let mut resumed = CremaCore::new();
        let change = resumed
            .recipe_resume_local(
                &durable,
                &durable.stamp,
                RunNow {
                    mono_ms: 0,
                    wall_ms: 2_000_000,
                },
            )
            .unwrap()
            .unwrap();
        assert!(!change.session_only);
        assert!(change.released_shots.is_empty());
        assert!(change.open_run.is_none());
        assert!(matches!(
            resumed.recipe_run_view().unwrap().phase,
            RunPhase::Ended
        ));
        let close = session_commit(change, durable.stamp);
        assert!(close.rows.is_empty());
        assert!(close.closed_run_json.is_some());
        assert!(matches!(
            store
                .apply("tab", 2, 0, &Write::RecipeCapture(Box::new(close.clone())))
                .unwrap(),
            Applied::Done(_)
        ));
        assert_eq!(store.get_run(&first.run_id).unwrap(), close.closed_run_json);
        let cut = store.portable_export_begin().unwrap();
        assert_eq!(cut.count, 1);
        store.export_end(cut.token).unwrap();
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn resume_expired_interrupted_redo_closes_and_releases_in_one_receipt() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history.db");
        let mut store = Store::open(&path, OpenOptions::new(Role::Authority).create(1)).unwrap();
        let authority = store.prepare_recipe_capture_authority().unwrap();
        let mut core = attributed_core(2);
        core.recipe_shot_mint = || "shot:timeout-redo-owner".into();
        kept_shot(&mut core, 1_000);
        let first = capture_commit(captured(&mut core), None, &authority);
        assert!(matches!(
            store
                .apply("tab", 1, 0, &Write::RecipeCapture(Box::new(first.clone())))
                .unwrap(),
            Applied::Done(_)
        ));
        let owner = first.checkpoint.open_run.as_ref().unwrap().shots[0].clone();
        let raw = store.get(std::slice::from_ref(&owner.id)).unwrap()[0]
            .row_json
            .clone();
        let at = core.recipe_now(ms_to_duration(13_100));
        let events = core
            .user_session
            .recipe_run
            .for_test()
            .as_mut()
            .unwrap()
            .action(
                &RunAction {
                    run_id: owner.link.run_id.clone(),
                    step_id: Some(owner.link.step_id.clone()),
                    action: RunActionKind::Redo,
                },
                at,
            );
        assert!(!events.iter().any(|e| matches!(e, RunEvent::Refused { .. })));
        start_shot(&mut core, 14_000, true);
        let in_flow = session_commit(
            core.recipe_local_checkpoint(core.recipe_now(ms_to_duration(14_300)))
                .unwrap(),
            first.checkpoint.stamp,
        );
        assert!(matches!(
            store
                .apply(
                    "tab",
                    2,
                    0,
                    &Write::RecipeCapture(Box::new(in_flow.clone()))
                )
                .unwrap(),
            Applied::Done(_)
        ));
        drop(core);
        drop(store);
        let mut store = Store::open(&path, OpenOptions::new(Role::Authority)).unwrap();
        let durable = store.recipe_capture_checkpoint().unwrap().unwrap();
        let cut = store.portable_export_begin().unwrap();
        assert_eq!(cut.count, 1);
        let mut resumed = CremaCore::new();
        let change = resumed
            .recipe_resume_local(
                &durable,
                &durable.stamp,
                RunNow {
                    mono_ms: 0,
                    wall_ms: 2_000_000,
                },
            )
            .unwrap()
            .unwrap();
        assert_eq!(
            change.released_shots,
            vec![OwnerRelease::Unconfirmed {
                owner: owner.clone()
            }]
        );
        assert!(change.open_run.is_none());
        assert!(!change.session_only);
        assert!(matches!(
            resumed.recipe_run_view().unwrap().phase,
            RunPhase::Ended
        ));
        let close = session_commit(change, durable.stamp);
        assert!(close.rows.is_empty());
        let record: Value = serde_json::from_str(close.closed_run_json.as_ref().unwrap()).unwrap();
        assert_eq!(record["status"], "partial");
        assert_eq!(record["parts"][0]["status"], "unconfirmed");
        assert!(record["parts"][0]["shotId"].is_null());
        let mut missing = close.clone();
        missing.released_shots.clear();
        let mut duplicate = close.clone();
        duplicate
            .released_shots
            .push(duplicate.released_shots[0].clone());
        let mut wrong = close.clone();
        let mut wrong_owner = owner.clone();
        wrong_owner.id = "shot:wrong-owner".into();
        wrong.released_shots[0] = OwnerRelease::Unconfirmed { owner: wrong_owner };
        let mut detach = close.clone();
        detach.released_shots[0] = OwnerRelease::Detach {
            owner: owner.clone(),
            recipe_name: "Example drink".into(),
        };
        let mut wrong_part = close.clone();
        let mut wrong_record = record.clone();
        wrong_record["parts"][0]["status"] = serde_json::json!("notRun");
        wrong_part.closed_run_json = Some(wrong_record.to_string());
        let mut wrong_scope = close.clone();
        let mut wrong_record = record;
        wrong_record["status"] = serde_json::json!("complete");
        wrong_scope.closed_run_json = Some(wrong_record.to_string());
        for (i, wrong) in [missing, duplicate, wrong, detach, wrong_part, wrong_scope]
            .into_iter()
            .enumerate()
        {
            assert!(matches!(
                store
                    .apply(
                        "tab",
                        i as u64 + 3,
                        0,
                        &Write::RecipeCapture(Box::new(wrong))
                    )
                    .unwrap(),
                Applied::Refused { .. }
            ));
            assert!(store.recipe_capture_committed(&in_flow).unwrap());
            assert!(store.get_run(&first.run_id).unwrap().is_none());
            assert_eq!(
                store.get(std::slice::from_ref(&owner.id)).unwrap()[0].row_json,
                raw
            );
        }
        let write = Write::RecipeCapture(Box::new(close.clone()));
        store.faults().fail_at("recipe_capture.checkpoint", 0);
        assert!(store.apply("tab", 9, 0, &write).is_err());
        assert!(store.recipe_capture_committed(&in_flow).unwrap());
        assert!(store.get_run(&first.run_id).unwrap().is_none());
        store.faults().fail_at("apply.committed", 0);
        assert!(store.apply("tab", 9, 0, &write).is_err());
        assert!(store.recipe_capture_committed(&close).unwrap());
        assert_eq!(store.get_run(&first.run_id).unwrap(), close.closed_run_json);
        assert_eq!(
            store.get(std::slice::from_ref(&owner.id)).unwrap()[0].row_json,
            raw
        );
        // X42: the mid-run cut holds the linked shot as it was, not the run.
        let held = store.export_next(cut.token, 10).unwrap();
        assert_eq!(held.len(), 1);
        assert_eq!(held[0].row_json, raw);
        assert!(
            store
                .portable_export_runs_after(cut.token, "", 10)
                .unwrap()
                .is_empty()
        );
        store.export_end(cut.token).unwrap();
        let after = store.portable_export_begin().unwrap();
        assert_eq!(after.count, 1);
        assert_eq!(store.export_next(after.token, 10).unwrap()[0].row_json, raw);
        assert_eq!(
            store
                .portable_export_runs_after(after.token, "", 10)
                .unwrap(),
            vec![close.closed_run_json.unwrap()]
        );
        store.export_end(after.token).unwrap();
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn actual_capture_and_closed_run_land_in_the_same_history_transaction() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history.db");
        let mut store = Store::open(&path, OpenOptions::new(Role::Authority).create(1)).unwrap();
        let authority = store.prepare_recipe_capture_authority().unwrap();
        let mut core = attributed_core(2);
        // Delay both app takes: the first checkpoint and owner must not name
        // the second completion or the newly rearmed run.
        core.recipe_shot_mint = || "shot:persist-first".into();
        kept_shot(&mut core, 1_000);
        core.recipe_shot_mint = || "shot:persist-second".into();
        kept_shot(&mut core, 14_000);
        let first = captured(&mut core);
        let second = captured(&mut core);
        let first = capture_commit(first, None, &authority);
        let close = capture_commit(second, Some(first.checkpoint.stamp.clone()), &authority);
        let write_first = Write::RecipeCapture(Box::new(first.clone()));
        assert!(matches!(
            store.apply("tab", 1, 0, &write_first).unwrap(),
            Applied::Done(_)
        ));
        assert!(store.recipe_capture_committed(&first).unwrap());
        assert_eq!(
            store.recipe_capture_checkpoint().unwrap(),
            Some(first.checkpoint.clone())
        );
        assert_eq!(store.get(&["shot:persist-first".into()]).unwrap().len(), 1);
        assert!(store.get_run("run:example").unwrap().is_none());
        let before = store.portable_export_begin().unwrap();
        assert_eq!(before.count, 1);
        // Failure before commit leaves the first active group intact; this
        // payload can be retried unchanged. Lost acknowledgement afterward
        // is reconciled against its exact receipt rather than just RPC seq.
        let write_close = Write::RecipeCapture(Box::new(close.clone()));
        store.faults().fail_at("recipe_capture.checkpoint", 0);
        assert!(store.apply("tab", 2, 0, &write_close).is_err());
        assert!(!store.recipe_capture_committed(&close).unwrap());
        assert!(store.recipe_capture_committed(&first).unwrap());
        assert!(store.get_run("run:example").unwrap().is_none());
        assert!(
            store
                .get(&["shot:persist-second".into()])
                .unwrap()
                .is_empty()
        );
        store.faults().fail_at("apply.committed", 0);
        assert!(store.apply("tab", 2, 0, &write_close).is_err());
        assert!(store.recipe_capture_committed(&close).unwrap());
        assert!(
            store
                .portable_export_runs_after(before.token, "", 10)
                .unwrap()
                .is_empty()
        );
        // X42: the mid-run cut holds the first linked shot, not the run.
        let held = store.export_next(before.token, 10).unwrap();
        assert_eq!(held.len(), 1);
        assert_eq!(held[0].id, "shot:persist-first");
        store.export_end(before.token).unwrap();
        drop(store);
        let mut store = Store::open(&path, OpenOptions::new(Role::Authority)).unwrap();
        assert!(store.recipe_capture_committed(&close).unwrap());
        assert_eq!(
            store.recipe_capture_checkpoint().unwrap(),
            Some(close.checkpoint.clone())
        );
        assert_eq!(store.get_run("run:example").unwrap(), close.closed_run_json);
        let after = store.portable_export_begin().unwrap();
        assert_eq!(after.count, 2);
        let rows = store.export_next(after.token, 10).unwrap();
        for row in &rows {
            let shot = StoredShot::from_json(&row.row_json).unwrap();
            assert_eq!(shot.run.unwrap().run_id, "run:example");
            assert_eq!(shot.record.samples.len(), 1);
        }
        assert_eq!(
            store
                .portable_export_runs_after(after.token, "", 10)
                .unwrap(),
            vec![close.closed_run_json.unwrap()]
        );
        store.export_end(after.token).unwrap();
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn actual_redo_replaces_only_the_positive_owner_and_preserves_old_history() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(
            dir.path().join("history.db"),
            OpenOptions::new(Role::Authority).create(1),
        )
        .unwrap();
        let authority = store.prepare_recipe_capture_authority().unwrap();
        let mut core = attributed_core(2);
        core.recipe_shot_mint = || "shot:old-result".into();
        kept_shot(&mut core, 1_000);
        let first = capture_commit(captured(&mut core), None, &authority);
        assert!(matches!(
            store
                .apply("tab", 1, 0, &Write::RecipeCapture(Box::new(first.clone())))
                .unwrap(),
            Applied::Done(_)
        ));
        let old_owner = first.checkpoint.open_run.as_ref().unwrap().shots[0].clone();
        let mut edited: Value = serde_json::from_str(
            &store.get(std::slice::from_ref(&old_owner.id)).unwrap()[0].row_json,
        )
        .unwrap();
        edited["metadata"]["notes"] = serde_json::json!("Example note added after capture");
        edited["future"] = serde_json::json!({"raw":true});
        store.upsert(&[RowIn::new(edited.to_string())]).unwrap();
        let old_raw = store.get(std::slice::from_ref(&old_owner.id)).unwrap()[0]
            .row_json
            .clone();

        let at = core.recipe_now(ms_to_duration(13_100));
        let run = core.user_session.recipe_run.for_test().as_mut().unwrap();
        let events = run.action(
            &RunAction {
                run_id: old_owner.link.run_id.clone(),
                step_id: Some(old_owner.link.step_id.clone()),
                action: RunActionKind::Redo,
            },
            at,
        );
        assert!(!events.iter().any(|e| matches!(e, RunEvent::Refused { .. })));
        assert_eq!(
            run.open_projection().unwrap().shots,
            vec![old_owner.clone()]
        );
        core.recipe_shot_mint = || "shot:new-result".into();
        kept_shot(&mut core, 14_000);
        let redo = capture_commit(
            captured(&mut core),
            Some(first.checkpoint.stamp.clone()),
            &authority,
        );
        assert_eq!(redo.replaced_shots, vec![old_owner.clone()]);
        let new_owner = &redo.checkpoint.open_run.as_ref().unwrap().shots[0];
        assert_eq!(new_owner.id, "shot:new-result");
        assert_eq!(new_owner.link, old_owner.link);
        // Refuse an implicit replacement even when the incoming row is valid.
        let mut missing_proof = redo.clone();
        missing_proof.replaced_shots.clear();
        assert!(matches!(
            store
                .apply("tab", 2, 0, &Write::RecipeCapture(Box::new(missing_proof)))
                .unwrap(),
            Applied::Refused { .. }
        ));
        store.faults().fail_at("recipe_capture.checkpoint", 0);
        let write_redo = Write::RecipeCapture(Box::new(redo.clone()));
        assert!(store.apply("tab", 3, 0, &write_redo).is_err());
        assert!(store.recipe_capture_committed(&first).unwrap());
        assert!(
            store
                .get(std::slice::from_ref(&new_owner.id))
                .unwrap()
                .is_empty()
        );
        assert!(matches!(
            store.apply("tab", 3, 0, &write_redo).unwrap(),
            Applied::Done(_)
        ));
        assert!(store.recipe_capture_committed(&redo).unwrap());
        assert_eq!(
            store.get(std::slice::from_ref(&old_owner.id)).unwrap()[0].row_json,
            old_raw
        );
        let cut = store.portable_export_begin().unwrap();
        assert_eq!(cut.count, 2);
        core.recipe_shot_mint = || "shot:second-step".into();
        kept_shot(&mut core, 27_000);
        let close = capture_commit(
            captured(&mut core),
            Some(redo.checkpoint.stamp.clone()),
            &authority,
        );
        let raw: Value = serde_json::from_str(close.closed_run_json.as_ref().unwrap()).unwrap();
        assert_eq!(raw["parts"][0]["shotId"], "shot:new-result");
        assert_eq!(raw["parts"][0]["status"], "redone");
        assert!(matches!(
            store
                .apply("tab", 4, 0, &Write::RecipeCapture(Box::new(close.clone())))
                .unwrap(),
            Applied::Done(_)
        ));
        assert!(store.recipe_capture_committed(&close).unwrap());
        assert_eq!(
            store.get(std::slice::from_ref(&old_owner.id)).unwrap()[0].row_json,
            old_raw
        );
        // X42: the mid-run cut holds both linked rows, the redone one too.
        let held = store.export_next(cut.token, 10).unwrap();
        assert_eq!(held.len(), 2);
        assert!(
            held.iter()
                .any(|row| row.id == old_owner.id && row.row_json == old_raw)
        );
        assert!(
            store
                .portable_export_runs_after(cut.token, "", 10)
                .unwrap()
                .is_empty()
        );
        store.export_end(cut.token).unwrap();
        let after = store.portable_export_begin().unwrap();
        assert_eq!(after.count, 3);
        store.export_end(after.token).unwrap();
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn actual_active_detach_preserves_current_row_edits_and_reopens_its_step() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(
            dir.path().join("history.db"),
            OpenOptions::new(Role::Authority).create(1),
        )
        .unwrap();
        let authority = store.prepare_recipe_capture_authority().unwrap();
        let mut core = attributed_core(2);
        core.recipe_shot_mint = || "shot:detached-result".into();
        kept_shot(&mut core, 1_000);
        let first = capture_commit(captured(&mut core), None, &authority);
        assert!(matches!(
            store
                .apply("tab", 1, 0, &Write::RecipeCapture(Box::new(first.clone())))
                .unwrap(),
            Applied::Done(_)
        ));
        let owner = first.checkpoint.open_run.as_ref().unwrap().shots[0].clone();
        let mut edited: Value =
            serde_json::from_str(&store.get(std::slice::from_ref(&owner.id)).unwrap()[0].row_json)
                .unwrap();
        edited["metadata"]["notes"] = serde_json::json!("Example later note");
        edited["future"] = serde_json::json!([1, 2, 3]);
        store.upsert(&[RowIn::new(edited.to_string())]).unwrap();
        let cut = store.portable_export_begin().unwrap();
        assert_eq!(cut.count, 1);
        let action = RunAction {
            run_id: owner.link.run_id.clone(),
            step_id: Some(owner.link.step_id.clone()),
            action: RunActionKind::Detach,
        };
        let mut stale = action.clone();
        stale.run_id = "run:stale-example".into();
        // Expected, and only a message.
        assert!(matches!(
            core.recipe_detach_active_shot(&stale, &owner.id, 13_100),
            Err(RecipeActionError::Refused(_))
        ));
        assert!(matches!(
            core.recipe_detach_active_shot(&action, "shot:stale-result", 13_100),
            Err(RecipeActionError::Refused(_))
        ));
        // A role change between the tap and the core is a failure, not one.
        core.read_only = true;
        assert!(matches!(
            core.recipe_detach_active_shot(&action, &owner.id, 13_100),
            Err(RecipeActionError::Failed(_))
        ));
        core.read_only = false;
        let change = core
            .recipe_detach_active_shot(&action, &owner.id, 13_100)
            .unwrap();
        assert!(
            core.recipe_detach_active_shot(&action, &owner.id, 13_200)
                .is_err()
        );
        assert_eq!(
            change.released_shots,
            vec![OwnerRelease::Detach {
                owner: owner.clone(),
                recipe_name: "Example drink".into()
            }]
        );
        assert!(change.open_run.as_ref().unwrap().shots.is_empty());
        let detach = session_commit(change, first.checkpoint.stamp.clone());
        let write_detach = Write::RecipeCapture(Box::new(detach.clone()));
        store.faults().fail_at("recipe_capture.checkpoint", 0);
        assert!(store.apply("tab", 2, 0, &write_detach).is_err());
        assert!(store.recipe_capture_committed(&first).unwrap());
        assert_eq!(
            store.get(std::slice::from_ref(&owner.id)).unwrap()[0].row_json,
            edited.to_string()
        );
        assert!(matches!(
            store.apply("tab", 2, 0, &write_detach).unwrap(),
            Applied::Done(_)
        ));
        assert!(store.recipe_capture_committed(&detach).unwrap());
        let stale_linked = edited.clone();
        edited.as_object_mut().unwrap().remove("run");
        edited.as_object_mut().unwrap().remove("recipeName");
        assert_eq!(
            serde_json::from_str::<Value>(
                &store.get(std::slice::from_ref(&owner.id)).unwrap()[0].row_json
            )
            .unwrap(),
            edited
        );
        // X42: the cut taken before the detach keeps the row as it was then.
        let held = store.export_next(cut.token, 10).unwrap();
        assert_eq!(held.len(), 1);
        assert_eq!(held[0].row_json, stale_linked.to_string());
        store.export_end(cut.token).unwrap();
        let after = store.portable_export_begin().unwrap();
        assert_eq!(after.count, 1);
        store.export_end(after.token).unwrap();
        // A later legitimate edit isn't reverted by replaying the exact
        // acknowledged detach, even through a different RPC client.
        let mut stale_save = stale_linked.clone();
        stale_save["metadata"]["notes"] = serde_json::json!("Example newer note");
        edited["metadata"]["notes"] = serde_json::json!("Example newer note");
        store.upsert(&[RowIn::new(stale_save.to_string())]).unwrap();
        assert!(matches!(
            store.apply("retry", 1, 0, &write_detach).unwrap(),
            Applied::Done(_)
        ));
        assert_eq!(
            store.get(std::slice::from_ref(&owner.id)).unwrap()[0].row_json,
            edited.to_string()
        );
        core.recipe_shot_mint = || "shot:after-detach".into();
        kept_shot(&mut core, 14_000);
        let next = capture_commit(
            captured(&mut core),
            Some(detach.checkpoint.stamp.clone()),
            &authority,
        );
        assert_eq!(
            next.checkpoint.open_run.as_ref().unwrap().shots[0].link,
            owner.link
        );
        assert!(next.replaced_shots.is_empty());
        assert!(matches!(
            store
                .apply("tab", 3, 0, &Write::RecipeCapture(Box::new(next.clone())))
                .unwrap(),
            Applied::Done(_)
        ));
        // The next receipt no longer describes the detach. A stale ordinary
        // save still cannot relink that shot, including after reopen.
        drop(store);
        let mut store = Store::open(
            dir.path().join("history.db"),
            OpenOptions::new(Role::Authority),
        )
        .unwrap();
        stale_save["metadata"]["notes"] = serde_json::json!("Example after reopen");
        stale_save["recipeName"] = serde_json::json!("Independent label");
        edited["metadata"]["notes"] = serde_json::json!("Example after reopen");
        edited["recipeName"] = serde_json::json!("Independent label");
        store.upsert(&[RowIn::new(stale_save.to_string())]).unwrap();
        assert_eq!(
            store.get(std::slice::from_ref(&owner.id)).unwrap()[0].row_json,
            edited.to_string()
        );
        let cut = store.portable_export_begin().unwrap();
        assert_eq!(cut.count, 2);
        assert_eq!(
            store.export_next(cut.token, 10).unwrap()[0].row_json,
            edited.to_string()
        );
        store.export_end(cut.token).unwrap();
        // No detach evidence for a genuine dangling row with the same
        // reference. Absence from the positive projection is not evidence.
        let mut dangling = stale_linked;
        dangling["id"] = serde_json::json!("shot:dangling-example");
        store.upsert(&[RowIn::new(dangling.to_string())]).unwrap();
        assert_eq!(
            store.get(&["shot:dangling-example".into()]).unwrap()[0].row_json,
            dangling.to_string()
        );
        core.recipe_shot_mint = || "shot:close-after-detach".into();
        kept_shot(&mut core, 27_000);
        let close = capture_commit(
            captured(&mut core),
            Some(next.checkpoint.stamp.clone()),
            &authority,
        );
        assert!(close.closed_run_json.is_some());
        assert!(matches!(
            store
                .apply("tab", 4, 0, &Write::RecipeCapture(Box::new(close)))
                .unwrap(),
            Applied::Done(_)
        ));
        store.upsert(&[RowIn::new(stale_save.to_string())]).unwrap();
        assert_eq!(
            store.get(std::slice::from_ref(&owner.id)).unwrap()[0].row_json,
            edited.to_string()
        );
        let cut = store.portable_export_begin().unwrap();
        assert_eq!(cut.count, 4);
        store.export_end(cut.token).unwrap();
    }

    #[test]
    fn actual_runner_back_keeps_the_prior_physical_owner() {
        let mut core = attributed_core(2);
        kept_shot(&mut core, 1_000);
        let first = captured(&mut core);
        let before = first.open_run.unwrap();
        let action = RunAction {
            run_id: before.run_id.clone(),
            step_id: Some("s_shot0001".into()),
            action: RunActionKind::Back,
        };
        let at = core.recipe_now(ms_to_duration(13_100));
        let RecipeHandChange::Checkpoint { change, output } = core
            .recipe_live_runner_action(action, at, None, None)
            .unwrap()
        else {
            panic!("Back must yield a discrete checkpoint");
        };
        assert!(output.commands.is_empty());
        assert_eq!(change.open_run, Some(before));
        assert!(change.session_only && change.released_shots.is_empty());
        assert_eq!(
            core.user_session
                .recipe_run
                .as_ref()
                .unwrap()
                .current_index(),
            Some(0)
        );
    }

    /// Two shot steps then an instruction: Redo the first shot, lose its
    /// replacement, lose the second shot too, and finish on the hand step.
    /// That closure has no positive owner and a shot-step recipe, so it
    /// needs the exact durable group evidence like a terminal MarkDone.
    #[test]
    fn hand_closure_after_a_lost_redo_needs_and_accepts_group_evidence() {
        let mut core = attributed_core(2);
        let shot = |id: &str| {
            serde_json::json!({
                "id": id, "kind": "shot",
                "profile": {"type":"profile", "id":"profile:example", "name":"Example"},
                "doseG":18, "yieldTarget":{"mode":"grams", "value":36}
            })
        };
        let steps = vec![
            shot("s_shot0000"),
            shot("s_shot0001"),
            serde_json::json!({"id":"s_close001", "kind":"instruction", "body":"Serve"}),
        ];
        let doc = de1_domain::RecipeDoc::from_value(serde_json::json!({
            "v":1, "id":"recipe:example", "name":"Example drink", "createdAt":1, "updatedAt":1,
            "steps": steps
        }))
        .unwrap();
        *core.user_session.recipe_run.for_test() = Some(RecipeRun::arm(
            doc,
            RunArm::default(),
            "run:example".into(),
            core.recipe_now(Duration::ZERO),
        ));
        core.recipe_shot_mint = || "shot:redone-example".into();
        kept_shot(&mut core, 1_000);
        let first = captured(&mut core);
        let run_id = first.open_run.unwrap().run_id;
        let runner = |core: &mut CremaCore, step: &str, kind, at: u64| {
            let at = core.recipe_now(ms_to_duration(at));
            core.recipe_live_runner_action(
                RunAction {
                    run_id: "run:example".into(),
                    step_id: Some(step.into()),
                    action: kind,
                },
                at,
                None,
                None,
            )
            .unwrap()
        };
        let lose = |core: &mut CremaCore, at: u64| {
            start_shot(core, at, true);
            core.reset();
            core.on_notification(crate::Source::De1State, &[2, 0], at + 1_000);
            let released = core.take_recipe_session_change().map(|c| c.released_shots);
            assert!(core.pending_recipe_handoffs.is_empty());
            released
        };
        runner(&mut core, "s_shot0000", RunActionKind::Redo, 13_100);
        assert_eq!(lose(&mut core, 14_000).map(|r| r.len()), Some(1));
        runner(&mut core, "s_shot0000", RunActionKind::MarkDone, 15_100);
        lose(&mut core, 16_000);
        runner(&mut core, "s_shot0001", RunActionKind::MarkDone, 17_100);
        let run = core.user_session.recipe_run.as_ref().unwrap();
        assert_eq!(run.current_index(), Some(2));
        assert!(run.open_projection().unwrap().shots.is_empty());
        let next = || {
            RecipeHandInput::Action(RunAction {
                run_id: run_id.clone(),
                step_id: Some("s_close001".into()),
                action: RunActionKind::Next,
            })
        };
        let at = core.recipe_now(ms_to_duration(17_200));
        let refused = core.recipe_live_hand_input(next(), at, None).unwrap_err();
        assert_eq!(refused, GROUP_EVIDENCE_REQUIRED);
        assert_eq!(
            core.user_session
                .recipe_run
                .as_ref()
                .unwrap()
                .current_index(),
            Some(2),
            "a refusal changes nothing"
        );
        let stamp = de1_domain::CaptureRevision {
            authority: de1_domain::CaptureAuthority {
                generation: 0,
                epoch: "epoch:example".into(),
            },
            lineage: "lineage:example".into(),
            revision: 7,
        };
        let evidence = |run_id: &str| de1_history::capture::RecipeCaptureGroupEvidence {
            stamp: stamp.clone(),
            run_id: run_id.into(),
            has_linked_rows: true,
        };
        assert!(
            core.recipe_live_hand_input_with_evidence(
                next(),
                at,
                None,
                Some(&evidence("run:other"))
            )
            .is_err()
        );
        let RecipeHandChange::Checkpoint { change, output } = core
            .recipe_live_hand_input_with_evidence(next(), at, None, Some(&evidence(&run_id)))
            .unwrap()
        else {
            panic!("the hand closure is a discrete checkpoint");
        };
        assert!(output.commands.is_empty());
        assert!(!change.session_only);
        assert!(
            change
                .events
                .iter()
                .any(|e| matches!(e, RunEvent::Closed(_)))
        );
        // The redone shot's durable row stays the group; no light row.
        assert!(change.summary_row.is_none());
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn interrupted_redo_release_precedes_the_next_actual_capture_across_reset() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(
            dir.path().join("history.db"),
            OpenOptions::new(Role::Authority).create(1),
        )
        .unwrap();
        let authority = store.prepare_recipe_capture_authority().unwrap();
        let mut core = attributed_core(2);
        core.recipe_shot_mint = || "shot:prior-result".into();
        kept_shot(&mut core, 1_000);
        let first = capture_commit(captured(&mut core), None, &authority);
        assert!(matches!(
            store
                .apply("tab", 1, 0, &Write::RecipeCapture(Box::new(first.clone())))
                .unwrap(),
            Applied::Done(_)
        ));
        let old_owner = first.checkpoint.open_run.as_ref().unwrap().shots[0].clone();
        let old_raw = store.get(std::slice::from_ref(&old_owner.id)).unwrap()[0]
            .row_json
            .clone();
        let at = core.recipe_now(ms_to_duration(13_100));
        let run = core.user_session.recipe_run.for_test().as_mut().unwrap();
        let events = run.action(
            &RunAction {
                run_id: old_owner.link.run_id.clone(),
                step_id: Some(old_owner.link.step_id.clone()),
                action: RunActionKind::Redo,
            },
            at,
        );
        assert!(!events.iter().any(|e| matches!(e, RunEvent::Refused { .. })));
        start_shot(&mut core, 14_000, true);
        core.reset();
        assert_eq!(core.pending_recipe_handoffs.len(), 1);
        core.on_notification(crate::Source::De1State, &[2, 0], 15_000);
        core.recipe_shot_mint = || "shot:after-loss".into();
        kept_shot(&mut core, 16_000);
        assert_eq!(core.pending_recipe_handoffs.len(), 2);
        // Do not let a later capture jump the rowless predecessor.
        assert!(
            core.take_recipe_captured_shot(ShotCaptureContext::default())
                .is_none()
        );
        assert!(
            core.take_stored_shot(ShotCaptureContext::default())
                .is_none()
        );
        let change = core.take_recipe_session_change().unwrap();
        assert_eq!(
            change.released_shots,
            vec![OwnerRelease::Unconfirmed {
                owner: old_owner.clone()
            }]
        );
        assert!(change.open_run.as_ref().unwrap().shots.is_empty());
        let saved: SessionSnapshot = serde_json::from_str(&change.session_json).unwrap();
        let (run, _) = RecipeRun::resume(
            saved.run.unwrap(),
            RunNow {
                mono_ms: 15_000,
                wall_ms: 115_000,
            },
            ResumeFacts::default(),
        )
        .unwrap();
        assert_eq!(
            run.open_projection().unwrap().shots,
            Vec::<OwnedShot>::new()
        );
        assert_eq!(
            run.view(RunNow {
                mono_ms: 15_000,
                wall_ms: 115_000
            })
            .steps[0]
                .status,
            de1_domain::StepStatus::Unconfirmed
        );
        let release = session_commit(change, first.checkpoint.stamp.clone());
        assert!(matches!(
            store
                .apply(
                    "tab",
                    2,
                    0,
                    &Write::RecipeCapture(Box::new(release.clone()))
                )
                .unwrap(),
            Applied::Done(_)
        ));
        assert!(store.recipe_capture_committed(&release).unwrap());
        assert_eq!(
            store.get(std::slice::from_ref(&old_owner.id)).unwrap()[0].row_json,
            old_raw
        );
        let cut = store.portable_export_begin().unwrap();
        assert_eq!(cut.count, 1);
        store.export_end(cut.token).unwrap();
        assert!(core.take_recipe_session_change().is_none());
        let next = capture_commit(
            captured(&mut core),
            Some(release.checkpoint.stamp.clone()),
            &authority,
        );
        assert!(next.replaced_shots.is_empty());
        assert_eq!(
            next.checkpoint.open_run.as_ref().unwrap().shots[0].link,
            old_owner.link
        );
        assert!(matches!(
            store
                .apply("tab", 3, 0, &Write::RecipeCapture(Box::new(next)))
                .unwrap(),
            Applied::Done(_)
        ));
        assert_eq!(
            store.get(std::slice::from_ref(&old_owner.id)).unwrap()[0].row_json,
            old_raw
        );
    }

    #[test]
    fn empty_redo_telemetry_releases_the_old_owner_without_minting_a_row() {
        let mut core = attributed_core(2);
        core.recipe_shot_mint = || "shot:earlier-result".into();
        kept_shot(&mut core, 1_000);
        let first = captured(&mut core);
        let old = first.open_run.unwrap().shots[0].clone();
        let at = core.recipe_now(ms_to_duration(13_100));
        let run = core.user_session.recipe_run.for_test().as_mut().unwrap();
        let events = run.action(
            &RunAction {
                run_id: old.link.run_id.clone(),
                step_id: Some(old.link.step_id.clone()),
                action: RunActionKind::Redo,
            },
            at,
        );
        assert!(!events.iter().any(|e| matches!(e, RunEvent::Refused { .. })));
        core.recipe_shot_mint = || panic!("no actual row for missing telemetry");
        start_shot(&mut core, 14_000, false);
        core.on_notification(crate::Source::De1State, &[2, 0], 26_000);
        assert!(
            core.take_recipe_captured_shot(ShotCaptureContext::default())
                .is_none()
        );
        let release = core.take_recipe_session_change().unwrap();
        assert_eq!(
            release.released_shots,
            vec![OwnerRelease::Unconfirmed { owner: old }]
        );
        assert!(release.open_run.unwrap().shots.is_empty());
        assert!(
            core.take_stored_shot(ShotCaptureContext::default())
                .is_none()
        );
    }

    #[test]
    fn actual_kept_shots_use_one_id_and_end_cup_only_when_the_run_closes() {
        let mut core = attributed_core(2);
        core.recipe_shot_mint = || "shot:actual-first".into();
        let first_end = kept_shot(&mut core, 1_000);
        assert!(
            !first_end
                .events
                .iter()
                .any(|e| matches!(e, Event::CupEnded { .. }))
        );
        let first = captured(&mut core);
        let first_link = first.shot.run.as_ref().unwrap();
        assert_eq!(first_link.run_id, "run:example");
        assert_eq!(first_link.step_no, 1);
        assert_eq!(first.shot.id, "shot:actual-first");
        assert!(first.events.iter().any(|e| matches!(e, RunEvent::FlowCounted { flow_id, run_ref } if flow_id == &first.shot.id && run_ref == first_link)));
        assert_eq!(core.user_session.cup.changes.yield_g, Some(40.0));
        // The weigh was the first shot's alone (#861).
        assert!(core.user_session.cup.dose_reading.unwrap().spent);
        core.recipe_shot_mint = || "shot:actual-second".into();
        let second_end = kept_shot(&mut core, 14_000);
        assert_eq!(
            second_end
                .events
                .iter()
                .filter(|e| matches!(e, Event::CupEnded { .. }))
                .count(),
            1
        );
        let second = captured(&mut core);
        let second_link = second.shot.run.as_ref().unwrap();
        assert_eq!(second_link.step_no, 2);
        assert_eq!(second_link.run_id, first_link.run_id);
        assert_eq!(second.shot.id, "shot:actual-second");
        let closed = second
            .events
            .iter()
            .find_map(|e| match e {
                RunEvent::Closed(c) => Some(c),
                _ => None,
            })
            .unwrap();
        assert_eq!(closed.record.id, first_link.run_id);
        let ids = closed
            .record
            .parts
            .iter()
            .map(|part| match part {
                de1_domain::RunPart::Known(p) => match &p.detail {
                    de1_domain::PartDetail::Shot { shot_id, .. } => shot_id.as_deref().unwrap(),
                    _ => panic!("shot expected"),
                },
                _ => panic!("known part expected"),
            })
            .collect::<Vec<_>>();
        assert_eq!(ids, vec![first.shot.id.as_str(), second.shot.id.as_str()]);
        assert!(core.user_session.cup.changes.is_empty());
        assert!(core.user_session.cup.dose_reading.unwrap().spent);
        assert_ne!(
            core.user_session.recipe_run.as_ref().unwrap().run_id(),
            closed.record.id
        );
        assert!(
            core.take_recipe_captured_shot(ShotCaptureContext::default())
                .is_none()
        );
    }

    #[test]
    fn consecutive_recipe_completions_keep_their_own_payload_events_and_drafts() {
        use crate::Source;
        let mut core = attributed_core(2);
        // Give the calibration recorder an invented machine identity, so
        // even the rejected measurement drafts exercise delayed ownership.
        let serial = 1234_u32;
        let addr = de1_protocol::MmrRegister::SerialNumber
            .address()
            .to_be_bytes();
        let mut reply = [0_u8; 20];
        reply[..4].copy_from_slice(&[4, addr[1], addr[2], addr[3]]);
        reply[4..8].copy_from_slice(&serial.to_le_bytes());
        core.capture.record(Source::De1MmrRead, &reply, 1);
        core.recipe_shot_mint = || "shot:delayed-first".into();
        core.set_shot_selections(de1_domain::ShotSelections {
            grind: Some("12".into()),
            ..de1_domain::ShotSelections::default()
        });
        kept_shot(&mut core, 1_000);
        assert_eq!(core.pending_recipe_handoffs.len(), 1);
        // Do not take the first completion before an actual second shot.
        // Both were kept, and the second closes the very same run.
        core.recipe_shot_mint = || "shot:delayed-second".into();
        core.set_shot_selections(de1_domain::ShotSelections {
            grind: Some("18".into()),
            ..de1_domain::ShotSelections::default()
        });
        start_shot(&mut core, 14_000, false);
        let mut second_sample = SHOT_SAMPLE;
        second_sample[17] = 5;
        core.on_notification(Source::De1ShotSample, &second_sample, 14_250);
        core.on_notification(Source::De1ShotSample, &second_sample, 14_500);
        core.on_notification(Source::De1State, &[2, 0], 30_000);
        assert_eq!(core.pending_recipe_handoffs.len(), 2);
        // Rebuilding the live connection also preserves both complete
        // payloads, not just their run links or the newest telemetry.
        core.reset();
        assert_eq!(core.pending_recipe_handoffs.len(), 2);
        let first = captured(&mut core);
        let second = captured(&mut core);
        for (result, id, step, frame, samples, grind) in [
            (&first, "shot:delayed-first", 1, 3, 1, "12"),
            (&second, "shot:delayed-second", 2, 5, 2, "18"),
        ] {
            assert_eq!(result.shot.id, id);
            let link = result.shot.run.as_ref().unwrap();
            assert_eq!(link.step_no, step);
            assert_eq!(result.shot.record.samples.len(), samples);
            assert_eq!(result.shot.record.samples[0].sample.frame_number, frame);
            assert_eq!(result.shot.metadata.grinder_setting.as_deref(), Some(grind));
            assert!(result.events.iter().any(|e| matches!(e, RunEvent::FlowCounted { flow_id, run_ref } if flow_id == id && run_ref == link)));
        }
        assert!(
            !first
                .events
                .iter()
                .any(|e| matches!(e, RunEvent::Closed(_)))
        );
        assert!(
            second
                .events
                .iter()
                .any(|e| matches!(e, RunEvent::Closed(_)))
        );
        let first_open = first.open_run.as_ref().unwrap();
        assert_eq!(first_open.run_id, "run:example");
        assert_eq!(
            first_open.shots,
            vec![de1_domain::OwnedShot {
                id: first.shot.id.clone(),
                link: first.shot.run.clone().unwrap(),
            }]
        );
        let next_open = second.open_run.as_ref().unwrap();
        assert_ne!(next_open.run_id, first_open.run_id);
        assert!(next_open.shots.is_empty());
        let first_snapshot: SessionSnapshot = serde_json::from_str(&first.session_json).unwrap();
        let second_snapshot: SessionSnapshot = serde_json::from_str(&second.session_json).unwrap();
        assert_eq!(first_snapshot.cup.changes.yield_g, Some(40.0));
        assert!(second_snapshot.cup.changes.is_empty());
        let rows = core.flow_calibration().rows(serial);
        assert_eq!(
            rows.iter().map(|r| r.shot_id.as_str()).collect::<Vec<_>>(),
            vec!["shot:delayed-first", "shot:delayed-second"]
        );
        assert!(
            core.take_recipe_captured_shot(ShotCaptureContext::default())
                .is_none()
        );
    }

    #[test]
    fn later_plain_shot_does_not_replace_a_pending_attributed_payload() {
        use crate::Source;
        let mut core = attributed_core(1);
        core.recipe_shot_mint = || "shot:earlier-linked".into();
        let linked = completion_capture(&kept_shot(&mut core, 1_000)).unwrap();
        // The next cup was rearmed, then parked. Its physical shot is plain.
        core.user_session
            .recipe_run
            .for_test()
            .as_mut()
            .unwrap()
            .de1_slept();
        start_shot(&mut core, 14_000, false);
        let mut plain_sample = SHOT_SAMPLE;
        plain_sample[17] = 6;
        core.on_notification(Source::De1ShotSample, &plain_sample, 14_250);
        core.recipe_shot_mint = || "shot:plain-native".into();
        let done = core.on_notification(Source::De1State, &[2, 0], 30_000);
        // Behind a pending handoff the plain shot queues as unowned, with
        // its own identity, rather than waiting in the ordinary slot.
        let plain_capture = completion_capture(&done).expect("an unowned identity");
        assert_ne!(plain_capture, linked);
        assert_eq!(core.recipe_pending_capture(), Some(linked));
        let earlier = captured(&mut core);
        assert_eq!(earlier.shot.id, "shot:earlier-linked");
        assert_eq!(earlier.shot.record.samples[0].sample.frame_number, 3);
        assert!(earlier.shot.run.is_some());
        assert!(
            core.take_stored_shot(ShotCaptureContext::default())
                .is_none(),
            "the ordinary slot no longer holds it"
        );
        assert_eq!(core.recipe_pending_kind().as_deref(), Some("unowned"));
        assert_eq!(core.recipe_pending_capture(), Some(plain_capture));
        assert!(
            core.take_recipe_unowned_shot(linked, ShotCaptureContext::default())
                .is_none()
        );
        let plain = core
            .take_recipe_unowned_shot(
                plain_capture,
                ShotCaptureContext {
                    id: Some("shot:plain".into()),
                    ..ShotCaptureContext::default()
                },
            )
            .unwrap();
        assert_eq!(plain.id, "shot:plain-native");
        assert_eq!(plain.record.samples[0].sample.frame_number, 6);
        assert!(plain.run.is_none());
        // Its completion's checkpoint, queued right behind it.
        assert!(core.take_recipe_session_change().unwrap().session_only);
        assert!(core.pending_recipe_handoffs.is_empty());
    }

    /// The review route: Redo, then a reconnect while espresso is still
    /// flowing with no Idle between. The claimless completion (began unseen)
    /// queues as unowned behind the release; the next claimed shot keeps
    /// its own identity, so neither consumes the other's context.
    #[test]
    fn reconnect_mid_flow_queues_claimless_shot_as_unowned_behind_the_release() {
        use crate::Source;
        let mut core = attributed_core(2);
        core.recipe_shot_mint = || "shot:prior-result".into();
        let first = completion_capture(&kept_shot(&mut core, 1_000)).unwrap();
        let prior = captured(&mut core);
        assert!(prior.shot.run.is_some());
        let owner = prior.open_run.as_ref().unwrap().shots[0].clone();
        let at = core.recipe_now(ms_to_duration(13_100));
        let run = core.user_session.recipe_run.for_test().as_mut().unwrap();
        let events = run.action(
            &RunAction {
                run_id: owner.link.run_id.clone(),
                step_id: Some(owner.link.step_id.clone()),
                action: RunActionKind::Redo,
            },
            at,
        );
        assert!(!events.iter().any(|e| matches!(e, RunEvent::Refused { .. })));
        start_shot(&mut core, 14_000, true);
        let reset = core.reset();
        assert!(
            !reset
                .events
                .iter()
                .any(|e| matches!(e, Event::ShotCompleted { .. }))
        );
        assert_eq!(core.recipe_pending_kind().as_deref(), Some("session"));
        // Reconnected mid-pour: the first state seen is still Espresso.
        core.recipe_shot_mint = || "shot:unseen-start".into();
        start_shot(&mut core, 15_000, true);
        let unseen = core.on_notification(Source::De1State, &[2, 0], 27_000);
        let unowned = completion_capture(&unseen).expect("claimless shot behind a release");
        assert_ne!(unowned, first);
        // A genuinely claimed redo shot after a seen Idle.
        core.recipe_shot_mint = || "shot:claimed-redo".into();
        let claimed = completion_capture(&kept_shot(&mut core, 30_000)).unwrap();
        assert_ne!(claimed, unowned);
        let kinds: Vec<_> = core
            .pending_recipe_handoffs
            .iter()
            .map(|p| (p.capture_id(), p.sealed()))
            .collect();
        assert_eq!(
            kinds,
            vec![
                (None, true),
                (Some(unowned), true),
                (None, true),
                (Some(claimed), true)
            ],
            "the unowned shot's checkpoint head is right behind it"
        );
        let release = core.take_recipe_session_change().unwrap();
        assert_eq!(
            release.released_shots,
            vec![OwnerRelease::Unconfirmed { owner }]
        );
        // Each head takes only with its own completion's identity.
        assert!(core.recipe_take_shot_json(unowned, "{}").is_err());
        assert!(core.recipe_take_unowned_json(claimed, "{}").is_err());
        let plain = core
            .take_recipe_unowned_shot(
                unowned,
                ShotCaptureContext {
                    completed_at: 127_000,
                    barista: Some("Unseen example".into()),
                    ..ShotCaptureContext::default()
                },
            )
            .unwrap();
        assert_eq!(plain.id, "shot:unseen-start");
        assert!(plain.run.is_none());
        assert_eq!(plain.completed_at, 127_000);
        assert_eq!(plain.metadata.barista.as_deref(), Some("Unseen example"));
        assert!(core.take_recipe_session_change().unwrap().session_only);
        assert_eq!(core.recipe_pending_capture(), Some(claimed));
        let handoff = core
            .recipe_take_shot_json(
                claimed,
                r#"{"completedAt":142000,"barista":"Claimed example"}"#,
            )
            .unwrap()
            .unwrap();
        let snapshot: Value = serde_json::from_str(&handoff.snapshot_json().unwrap()).unwrap();
        let shot: StoredShot = serde_json::from_value(snapshot["shot"].clone()).unwrap();
        assert_eq!(shot.id, "shot:claimed-redo");
        assert_eq!(shot.completed_at, 142_000);
        assert_eq!(shot.metadata.barista.as_deref(), Some("Claimed example"));
        assert_eq!(shot.run.as_ref().unwrap().step_id, "s_shot0000");
        assert!(core.pending_recipe_handoffs.is_empty());
    }

    /// Under local capture a claimless completion queues with its own
    /// identity even when nothing is pending: never the ordinary slot.
    #[test]
    fn claimless_completion_with_an_empty_fifo_queues_with_its_own_identity() {
        let mut core = attributed_core(1);
        core.user_session
            .recipe_run
            .for_test()
            .as_mut()
            .unwrap()
            .de1_slept();
        core.recipe_shot_mint = || "shot:plain-native".into();
        let done = kept_shot(&mut core, 1_000);
        let capture = completion_capture(&done).expect("an unowned identity");
        assert_eq!(core.recipe_pending_kind().as_deref(), Some("unowned"));
        assert_eq!(core.recipe_pending_capture(), Some(capture));
        assert!(
            core.take_stored_shot(ShotCaptureContext::default())
                .is_none(),
            "the ordinary slot does not hold it"
        );
        let plain = core
            .take_recipe_unowned_shot(capture, ShotCaptureContext::default())
            .unwrap();
        assert_eq!(plain.id, "shot:plain-native");
        assert!(plain.run.is_none());
        // Its completion's checkpoint, queued right behind it.
        assert!(core.take_recipe_session_change().unwrap().session_only);
        assert!(core.pending_recipe_handoffs.is_empty());
    }

    /// The shell's consumer took claimless shot A and is blocked on its
    /// failed cut. Shots B and C complete meanwhile, before any recipe is
    /// armed: each queues with its own identity, so C never replaces B.
    #[test]
    fn shots_completing_behind_a_blocked_consumer_each_keep_their_own_identity() {
        let mut core = CremaCore::new();
        core.on_notification(crate::Source::De1State, &[2, 0], 0);
        core.set_wall_clock(0, 100_000);
        core.recipe_set_local_capture(true);
        assert!(!core.recipe_attributed_active());
        core.recipe_shot_mint = || "shot:example-a".into();
        let a = completion_capture(&kept_shot(&mut core, 1_000)).expect("A's identity");
        // The consumer takes A; its cut then fails, and it holds A.
        let held = core
            .recipe_take_unowned_json(a, r#"{"completedAt":113000}"#)
            .unwrap()
            .expect("A's shot");
        assert!(held.contains("shot:example-a"));
        assert!(core.pending_recipe_handoffs.is_empty());
        core.recipe_shot_mint = || "shot:example-b".into();
        let b = completion_capture(&kept_shot(&mut core, 20_000)).expect("B's identity");
        core.recipe_shot_mint = || "shot:example-c".into();
        let c = completion_capture(&kept_shot(&mut core, 40_000)).expect("C's identity");
        assert!(a != b && b != c && a != c);
        let queued: Vec<_> = core
            .pending_recipe_handoffs
            .iter()
            .map(PendingRecipeHandoff::capture_id)
            .collect();
        assert_eq!(queued, vec![Some(b), Some(c)]);
        assert!(
            core.take_stored_shot(ShotCaptureContext::default())
                .is_none()
        );
        // Only each completion's own identity takes its head, in order.
        assert!(core.recipe_take_unowned_json(c, "{}").is_err());
        for (capture, id) in [(b, "shot:example-b"), (c, "shot:example-c")] {
            let shot = core
                .take_recipe_unowned_shot(capture, ShotCaptureContext::default())
                .unwrap();
            assert_eq!(shot.id, id);
            assert!(!shot.record.samples.is_empty());
        }
        assert!(core.pending_recipe_handoffs.is_empty());
        // The route survives a reconnect: the next shot still queues.
        core.reset();
        core.on_notification(crate::Source::De1State, &[2, 0], 50_000);
        assert!(completion_capture(&kept_shot(&mut core, 60_000)).is_some());
    }

    /// The durable inbox route. Each sealed head becomes an entry without
    /// leaving the FIFO; only its exact stored entry releases it; and an
    /// entry read back from storage prepares exactly what the live payload
    /// would, closed run record included.
    #[test]
    fn inbox_entries_leave_the_fifo_only_on_their_exact_ack() {
        // A and B close a two-shot run; C, claimless, is unowned: it began
        // unseen (a reconnect while espresso was already flowing).
        let mut core = attributed_core(2);
        core.recipe_shot_mint = || "shot:example-a".into();
        let a = completion_capture(&kept_shot(&mut core, 1_000)).unwrap();
        core.recipe_shot_mint = || "shot:example-b".into();
        let b = completion_capture(&kept_shot(&mut core, 20_000)).unwrap();
        start_shot(&mut core, 39_000, true);
        core.reset();
        core.recipe_shot_mint = || "shot:example-c".into();
        start_shot(&mut core, 40_000, true);
        let end = core.on_notification(crate::Source::De1State, &[2, 0], 52_000);
        let c = completion_capture(&end).unwrap();
        assert!(a != b && b != c);
        let facts = serde_json::json!({"authority":{"generation":1,"epoch":"epoch:example"},
            "expected":null,"marker":null,"bags":[],"fallbackDoseG":18.0})
        .to_string();
        let mut kinds = vec![];
        let mut closed = false;
        while let Some(kind) = core.recipe_pending_kind() {
            let capture = core.recipe_pending_capture();
            let ctx = capture.map(|_| ShotCaptureContext {
                completed_at: 130_000,
                ..ShotCaptureContext::default()
            });
            let queued = core.pending_recipe_handoffs.len();
            if capture.is_some() {
                assert!(
                    core.recipe_head_entry(capture.map(|c| c + 7), ctx.as_ref())
                        .is_none()
                );
                assert!(
                    core.recipe_head_entry(capture, None).is_none(),
                    "a physical head needs its context"
                );
            }
            let entry = core.recipe_head_entry(capture, ctx.as_ref()).unwrap();
            assert_eq!(
                core.pending_recipe_handoffs.len(),
                queued,
                "peeking takes nothing"
            );
            let stored = serde_json::to_string(&entry).unwrap();
            let read = RecipeCaptureEntry::from_json(&stored).unwrap();
            assert_eq!(
                serde_json::to_value(&read).unwrap(),
                serde_json::to_value(&entry).unwrap()
            );
            if let RecipeCaptureEntry::Shot { capture: live, .. } = &entry {
                closed |= live.events.iter().any(|e| matches!(e, RunEvent::Closed(_)));
                let mut from_live = RecipeShotHandoff::from_entry_json(&stored).unwrap();
                let mut original = RecipeShotHandoff::from_capture((**live).clone());
                assert_eq!(
                    from_live.prepare_capture_json(&facts).unwrap(),
                    original.prepare_capture_json(&facts).unwrap()
                );
            }
            // Another completion's context or a changed entry releases nothing.
            let mut changed: Value = serde_json::from_str(&stored).unwrap();
            if capture.is_some() {
                changed["ctx"]["completedAt"] = 1.into();
            } else {
                changed["change"]["sessionJson"] = "{}".into();
            }
            let changed = RecipeCaptureEntry::from_json(&changed.to_string()).unwrap();
            assert!(core.recipe_ack_entry(&changed).is_err());
            assert_eq!(core.pending_recipe_handoffs.len(), queued);
            core.recipe_ack_entry(&read).unwrap();
            assert_eq!(core.pending_recipe_handoffs.len(), queued - 1);
            assert!(
                core.recipe_ack_entry(&read).is_err(),
                "an entry releases its head once"
            );
            kinds.push(kind);
        }
        assert!(
            kinds.contains(&"shot".to_owned()) && kinds.contains(&"unowned".to_owned()),
            "{kinds:?}"
        );
        assert!(closed, "the closing shot's run record survives storage");
        assert!(core.pending_recipe_handoffs.is_empty());
    }

    /// Every head carries its native identity, and an unowned completion
    /// under an attributed run is checkpointed by a sealed native head right
    /// behind it: the shell stores both through intake, never a checkpoint
    /// of its own after the ack (#1040 review 4, 6).
    #[test]
    fn an_unowned_completion_is_checkpointed_by_a_native_head_behind_it() {
        let mut core = attributed_core(1);
        core.user_session
            .recipe_run
            .for_test()
            .as_mut()
            .unwrap()
            .de1_slept();
        core.recipe_shot_mint = || "shot:plain-native".into();
        let capture =
            completion_capture(&kept_shot(&mut core, 1_000)).expect("an unowned identity");
        assert_eq!(core.pending_recipe_handoffs.len(), 2);
        assert_eq!(
            core.recipe_pending_head_id().as_deref(),
            Some("shot:plain-native")
        );
        let ctx = ShotCaptureContext {
            completed_at: 113_000,
            ..ShotCaptureContext::default()
        };
        let unowned = core.recipe_head_entry(Some(capture), Some(&ctx)).unwrap();
        assert!(matches!(&unowned, RecipeCaptureEntry::Unowned { .. }));
        assert_eq!(unowned.id(), "shot:plain-native");
        // Its checkpoint is offered with it, and the two leave together
        // (#1047 R4): never one alone, never a changed companion.
        let companion = core.recipe_head_companion().expect("queued with the shot");
        let mut changed = serde_json::to_value(&companion).unwrap();
        changed["change"]["sessionJson"] = "{}".into();
        let changed = RecipeCaptureEntry::from_json(&changed.to_string()).unwrap();
        assert!(core.recipe_ack_pair(&unowned, &changed).is_err());
        assert!(core.recipe_ack_pair(&companion, &companion).is_err());
        assert_eq!(core.pending_recipe_handoffs.len(), 2, "nothing released");
        core.recipe_ack_entry(&unowned).unwrap();
        assert!(
            core.recipe_head_companion().is_none(),
            "only an unowned head has one"
        );
        assert_eq!(core.recipe_pending_kind().as_deref(), Some("session"));
        let checkpoint = core
            .recipe_head_entry(None, None)
            .expect("sealed with its completion");
        assert_eq!(
            serde_json::to_value(&checkpoint).unwrap(),
            serde_json::to_value(&companion).unwrap()
        );
        let head_id = core.recipe_pending_head_id().unwrap();
        assert_eq!(checkpoint.id(), head_id);
        assert!(head_id.starts_with("handoff:"));
        let RecipeCaptureEntry::Session { change, .. } = &checkpoint else {
            panic!("a session head")
        };
        assert!(change.session_only && change.events.is_empty() && !change.session_json.is_empty());
        let facts = serde_json::json!({"authority":{"generation":1,"epoch":"epoch:example"},
            "expected":null,"marker":null,"bags":[],"fallbackDoseG":18.0})
        .to_string();
        let stored = serde_json::to_string(&checkpoint).unwrap();
        assert!(recipe_entry_session_capture_json(&stored, &facts).is_ok());
        core.recipe_ack_entry(&checkpoint).unwrap();
        assert!(core.pending_recipe_handoffs.is_empty());
        assert_eq!(core.recipe_pending_head_id(), None);
        // The pair is released at once.
        core.recipe_shot_mint = || "shot:plain-second".into();
        let second = completion_capture(&kept_shot(&mut core, 30_000)).unwrap();
        let unowned = core.recipe_head_entry(Some(second), Some(&ctx)).unwrap();
        let companion = core.recipe_head_companion().unwrap();
        core.recipe_ack_pair(&unowned, &companion).unwrap();
        assert!(core.pending_recipe_handoffs.is_empty());
    }

    /// Retiring the route after an attributed arm leaves an ordinary core:
    /// no attribution, no attributed run, nothing queued, and the next
    /// completion goes to the ordinary take (#1033 C).
    #[test]
    fn a_retired_route_leaves_no_attribution_or_queued_completion() {
        let mut core = attributed_core(2);
        assert!(core.recipe_local_capture_active() && core.recipe_attributed_active());
        core.recipe_shot_mint = || "shot:example-a".into();
        assert!(completion_capture(&kept_shot(&mut core, 1_000)).is_some());
        assert_eq!(
            core.recipe_retire_route(),
            1,
            "an unseen head is dropped and counted"
        );
        assert!(!core.recipe_local_capture_active());
        assert!(!core.recipe_attributed_active());
        assert!(core.user_session.recipe_run.as_ref().is_none());
        assert_eq!(core.recipe_pending_kind(), None);
        let done = kept_shot(&mut core, 20_000);
        assert_eq!(completion_capture(&done), None);
        let plain = core
            .take_stored_shot(ShotCaptureContext {
                id: Some("shot:plain".into()),
                ..ShotCaptureContext::default()
            })
            .expect("the ordinary take has the completion");
        assert_eq!(plain.id, "shot:plain");
        // Ordinary input stays ordinary across a reset.
        core.reset();
        assert!(!core.recipe_local_capture_active());
        assert_eq!(core.recipe_retire_route(), 0);
    }

    /// Without the local route, a completion stays on the ordinary take.
    #[test]
    fn without_local_capture_a_completion_stays_on_the_ordinary_take() {
        let mut core = CremaCore::new();
        core.on_notification(crate::Source::De1State, &[2, 0], 0);
        core.set_wall_clock(0, 100_000);
        let done = kept_shot(&mut core, 1_000);
        assert_eq!(completion_capture(&done), None);
        assert!(core.pending_recipe_handoffs.is_empty());
        assert_eq!(core.recipe_pending_kind(), None);
        let plain = core
            .take_stored_shot(ShotCaptureContext {
                id: Some("shot:plain".into()),
                ..ShotCaptureContext::default()
            })
            .unwrap();
        assert_eq!(plain.id, "shot:plain");
        // A route that let go is ordinary again.
        core.recipe_set_local_capture(true);
        core.recipe_set_local_capture(false);
        assert_eq!(completion_capture(&kept_shot(&mut core, 20_000)), None);
    }

    #[test]
    fn actual_settle_then_new_start_closes_old_cup_before_claiming_new_run() {
        let mut core = attributed_core(1);
        // An unchanged one-off ends; the yield edited after stop survives.
        core.user_session.cup.changes.brew_temp = Some(93.0);
        core.set_auto_tare(false);
        core.connect_scale("BOOKOO_SC", &[]);
        core.on_notification(
            crate::Source::ScaleWeight,
            &crate::tests::bookoo_packet(0),
            500,
        );
        start_shot(&mut core, 1_000, true);
        core.on_notification(
            crate::Source::ScaleWeight,
            &crate::tests::bookoo_packet(3_600),
            2_000,
        );
        let idle = core.on_notification(crate::Source::De1State, &[2, 0], 13_000);
        assert!(
            !idle
                .events
                .iter()
                .any(|e| matches!(e, Event::ShotCompleted { .. }))
        );
        // This is an edit and a held weigh for the next cup during settle.
        core.user_session.cup.changes.yield_g = Some(42.0);
        core.set_cup_held_reading(19.0, Duration::from_millis(13_050), 113_050);
        let next = start_shot(&mut core, 13_200, false);
        assert!(
            next.events
                .iter()
                .any(|e| matches!(e, Event::ShotCompleted { .. }))
        );
        assert!(
            next.events
                .iter()
                .any(|e| matches!(e, Event::CupEnded { .. }))
        );
        let second_claim = core.recipe_shot_claim.as_ref().unwrap().clone();
        assert_ne!(second_claim.run_ref().run_id, "run:example");
        let old = captured(&mut core);
        assert_eq!(old.shot.run.as_ref().unwrap().run_id, "run:example");
        assert_eq!(core.recipe_shot_claim.as_ref(), Some(&second_claim));
        let snapshot: SessionSnapshot = serde_json::from_str(&old.session_json).unwrap();
        assert!(snapshot.attributed);
        assert!(
            CremaCore::new()
                .session_resume(&old.session_json, 0, 113_200)
                .is_err()
        );
        assert_eq!(snapshot.cup.changes.yield_g, Some(42.0));
        assert_eq!(snapshot.cup.changes.brew_temp, None);
        assert_eq!(snapshot.cup.dose_reading.unwrap().g, 19.0);
        assert!(!snapshot.cup.dose_reading.unwrap().spent);
        let (saved_run, _) = RecipeRun::resume(
            snapshot.run.unwrap(),
            core.recipe_now(ms_to_duration(13_200)),
            ResumeFacts::default(),
        )
        .unwrap();
        assert_eq!(
            saved_run.phase(),
            RunPhase::Armed,
            "checkpoint cut predates the new physical start"
        );
        assert_eq!(saved_run.run_id(), second_claim.run_ref().run_id);
    }

    #[test]
    fn actual_empty_shot_and_reset_never_create_a_positive_owner() {
        let mut core = attributed_core(1);
        core.recipe_shot_mint = || panic!("no telemetry, no history identity");
        start_shot(&mut core, 1_000, false);
        core.on_notification(crate::Source::De1State, &[2, 0], 13_000);
        assert!(
            core.take_recipe_captured_shot(ShotCaptureContext::default())
                .is_none()
        );
        assert!(
            core.take_stored_shot(ShotCaptureContext::default())
                .is_none()
        );
        assert_eq!(
            core.recipe_run_view().unwrap().steps[0].status,
            de1_domain::StepStatus::Unconfirmed
        );
        start_shot(&mut core, 14_000, true);
        core.reset();
        assert!(core.recipe_shot_claim.is_none());
        assert_eq!(
            core.recipe_run_view().unwrap().steps[0].status,
            de1_domain::StepStatus::Unconfirmed
        );
        assert!(
            core.take_recipe_captured_shot(ShotCaptureContext::default())
                .is_none()
        );
    }

    #[test]
    fn reset_during_settle_preserves_the_real_attributed_capture() {
        let mut core = attributed_core(1);
        core.set_auto_tare(false);
        core.connect_scale("BOOKOO_SC", &[]);
        core.on_notification(
            crate::Source::ScaleWeight,
            &crate::tests::bookoo_packet(0),
            500,
        );
        start_shot(&mut core, 1_000, true);
        core.on_notification(
            crate::Source::ScaleWeight,
            &crate::tests::bookoo_packet(3_600),
            2_000,
        );
        let idle = core.on_notification(crate::Source::De1State, &[2, 0], 13_000);
        assert!(
            !idle
                .events
                .iter()
                .any(|e| matches!(e, Event::ShotCompleted { .. }))
        );
        let reset = core.reset();
        assert!(
            reset
                .events
                .iter()
                .any(|e| matches!(e, Event::ShotCompleted { .. }))
        );
        let saved = captured(&mut core);
        assert!(saved.events.iter().any(
            |e| matches!(e, RunEvent::FlowCounted { flow_id, .. } if flow_id == &saved.shot.id)
        ));
        assert_eq!(saved.shot.run.as_ref().unwrap().run_id, "run:example");
        assert!(core.recipe_shot_claim.is_none());
        assert_eq!(core.recipe_run_view().unwrap().phase, RunPhase::Armed);
    }

    #[test]
    fn cleaning_does_not_allocate_a_recipe_identity_or_advance_the_step() {
        let mut core = attributed_core(1);
        core.active_beverage_type = de1_domain::BeverageType::Cleaning;
        core.recipe_shot_mint = || panic!("maintenance is not an attributed shot");
        let out = kept_shot(&mut core, 1_000);
        assert!(out.events.iter().any(|e| matches!(
            e,
            Event::ShotCompleted {
                disposition: ShotDisposition::SkipCleaning,
                ..
            }
        )));
        assert!(
            core.take_recipe_captured_shot(ShotCaptureContext::default())
                .is_none()
        );
        assert_eq!(core.recipe_run_view().unwrap().phase, RunPhase::Armed);
    }

    #[test]
    fn physical_shot_start_and_end_commands_keep_the_existing_path() {
        let mut unified = attributed_core(1);
        let mut legacy = attributed_core(1);
        legacy.recipe_retire_route();
        let a = start_shot(&mut unified, 1_000, true);
        let b = start_shot(&mut legacy, 1_000, true);
        assert_eq!(a.commands, b.commands);
        let a = unified.on_notification(crate::Source::De1State, &[2, 0], 13_000);
        let b = legacy.on_notification(crate::Source::De1State, &[2, 0], 13_000);
        assert_eq!(a.commands, b.commands);
        assert!(
            unified
                .take_recipe_captured_shot(ShotCaptureContext::default())
                .is_some()
        );
    }

    #[test]
    fn actual_mirror_or_legacy_capture_keeps_caller_id_and_no_link() {
        for mirror in [true, false] {
            let mut core = attributed_core(1);
            core.set_read_only(mirror);
            if !mirror {
                core.recipe_retire_route();
            }
            let _ = kept_shot(&mut core, 1_000);
            assert!(
                core.take_recipe_captured_shot(ShotCaptureContext::default())
                    .is_none()
            );
            let row = core
                .take_stored_shot(ShotCaptureContext {
                    id: Some("shot:legacy".into()),
                    mirror_copy: mirror,
                    ..ShotCaptureContext::default()
                })
                .unwrap();
            assert_eq!(row.id, "shot:legacy");
            assert!(row.run.is_none());
        }
    }

    /// A phone that pairs keeps its run out of sight. The mirrored stream is
    /// the hub's machine: its sleep, steam, water, shots, scale and an hour
    /// of ticks neither start, move, park nor end the run, and queue nothing.
    #[test]
    fn the_hubs_machine_never_moves_a_run_held_by_a_mirror() {
        use crate::scale_trust_tests::bookoo;
        let brew = || {
            let doc = de1_domain::RecipeDoc::from_value(serde_json::json!({
                "v":1, "id":"recipe:example", "name":"Example brew",
                "brew":{"method":"pourover", "doseG":15, "water":{"mode":"ratio", "value":16}},
                "steps":[{"id":"s_pour0001", "kind":"pour", "advance":"manual",
                          "target":{"mode":"total", "g":240, "on":"cupScale"}}],
                "createdAt":1, "updatedAt":1
            }))
            .unwrap();
            let arm = RunArm {
                start_on_pour: true,
                ..RunArm::default()
            };
            let mut core = attributed_core(1);
            let at = core.recipe_now(Duration::ZERO);
            core.set_recipe_run(Some(RecipeRun::arm(doc, arm, "run:brew".into(), at)));
            core
        };
        let state = |core: &CremaCore| {
            let run = core.user_session.recipe_run.as_ref().unwrap();
            let snapshot = run.snapshot(core.recipe_now(Duration::ZERO));
            (run.phase(), snapshot["run"].clone())
        };
        let mut second_shot = attributed_core(2);
        let _ = kept_shot(&mut second_shot, 1_000);
        while second_shot
            .take_recipe_captured_shot(ShotCaptureContext::default())
            .is_some()
        {}
        for (mut core, phase) in [
            (attributed_core(1), RunPhase::Armed),
            (second_shot, RunPhase::Running),
            (brew(), RunPhase::Armed),
        ] {
            let _ = core.reset();
            let before = state(&core);
            assert_eq!(before.0, phase);
            let queued = core.pending_recipe_handoffs.len();
            core.set_read_only(true);
            core.connect_scale("BOOKOO_SC", &[]);
            for (i, info) in [[2, 0], [0, 0], [2, 0], [5, 7], [2, 0], [6, 5], [2, 0]]
                .iter()
                .enumerate()
            {
                let at = 20_000 + 10_000 * u64::try_from(i).unwrap();
                core.on_notification(crate::Source::De1State, info, at);
            }
            for (i, g) in [0.0, 0.0, 30.0, 60.0, 90.0, 120.0].iter().enumerate() {
                let at = 100_000 + 300 * u64::try_from(i).unwrap();
                let out = core.on_notification(crate::Source::ScaleWeight, &bookoo(*g), at);
                assert!(
                    out.events
                        .iter()
                        .any(|e| matches!(e, Event::ScaleReading { .. }))
                );
            }
            let _ = kept_shot(&mut core, 110_000);
            for minute in 3..64 {
                let _ = core.on_tick(minute * 60_000);
            }
            core.on_notification(crate::Source::De1State, &[0, 0], 64 * 60_000);
            let _ = core.de1_link_lost();
            let _ = core.reset();
            core.set_read_only(false);
            assert_eq!(state(&core), before);
            assert_eq!(core.pending_recipe_handoffs.len(), queued);
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn physical_abort_ground_receipt_precedes_undo_and_survives_later_markers() {
        for (with_bag, mixed) in [(true, false), (false, false), (true, true)] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("history.db");
            let mut store =
                Store::open(&path, OpenOptions::new(Role::Authority).create(1)).unwrap();
            let authority = store.prepare_recipe_capture_authority().unwrap();
            let doc = attributed_core(2)
                .user_session
                .recipe_run
                .for_test()
                .take()
                .unwrap()
                .doc()
                .clone();
            let doc = if mixed {
                let mut v = serde_json::to_value(&doc).unwrap();
                v["steps"].as_array_mut().unwrap().insert(0, serde_json::json!({"id":"s_pour0001","kind":"pour","target":{"mode":"total","g":270,"on":"cupScale"},"advance":"manual"}));
                v["brew"] = serde_json::json!({"method":"pourover","doseG":18,"water":{"mode":"grams","value":270}});
                RecipeDoc::from_value(v).unwrap()
            } else {
                doc
            };
            let mut core = CremaCore::new();
            core.on_notification(crate::Source::De1State, &[2, 0], 0);
            if with_bag {
                core.set_shot_selections(de1_domain::ShotSelections {
                    bean: Some(
                        serde_json::from_value(
                            serde_json::json!({"beanId":"bean:example","name":"Example bean"}),
                        )
                        .unwrap(),
                    ),
                    ..Default::default()
                });
            }
            let mut profile = de1_domain::blank_profile(&de1_domain::BrewDefaults::default());
            profile.id = "profile:example".into();
            profile.dose = 18.0;
            core.adopt_desired_profile(Some(&profile), &CupChanges::default());
            core.hold_test_desired();
            let arm = core
                .recipe_attributed_arm(
                    doc,
                    RunArm::default(),
                    &RecipeFacts::default(),
                    &authority,
                    RunNow {
                        mono_ms: 0,
                        wall_ms: 100_000,
                    },
                )
                .unwrap();
            let mut last = session_commit(
                arm,
                CaptureRevision {
                    authority: authority.clone(),
                    lineage: "local-example".into(),
                    revision: 0,
                },
            );
            last.expected = None;
            let mut seq = 1;
            assert!(matches!(
                store
                    .apply("tab", seq, 0, &Write::RecipeCapture(Box::new(last.clone())))
                    .unwrap(),
                Applied::Done(_)
            ));
            if mixed {
                let run_id = last.run_id.clone();
                for (mono_ms, action, step_id) in [
                    (100, RunActionKind::Start, None),
                    (500, RunActionKind::Next, Some("s_pour0001".into())),
                ] {
                    let RecipeHandChange::Checkpoint { change, output } = core
                        .recipe_live_hand_input(
                            RecipeHandInput::Action(RunAction {
                                run_id: run_id.clone(),
                                step_id,
                                action,
                            }),
                            RunNow {
                                mono_ms,
                                wall_ms: 100_000 + mono_ms,
                            },
                            None,
                        )
                        .unwrap()
                    else {
                        panic!("hand checkpoint")
                    };
                    assert!(output.commands.is_empty() && change.session_only);
                    last = session_commit(*change, last.checkpoint.stamp);
                    seq += 1;
                    assert!(matches!(
                        store
                            .apply("tab", seq, 0, &Write::RecipeCapture(Box::new(last.clone())))
                            .unwrap(),
                        Applied::Done(_)
                    ));
                }
            }
            let mut bag = with_bag.then(|| BrewDebitBag {
                bean_id: "bean:example".into(),
                weight: de1_domain::BagWeight {
                    remaining: 40.0,
                    bag_size: 40.0,
                },
            });
            let mut marker = None;
            let mut pending_undos = vec![];
            for (n, start) in [1_000, 3_000].into_iter().enumerate() {
                start_shot(&mut core, start, true);
                core.on_notification(crate::Source::De1State, &[2, 0], start + 1_000);
                let mut discard = captured(&mut core);
                assert_eq!(discard.disposition, ShotDisposition::DiscardAborted);
                let id = discard.shot.id.clone();
                let ground = discard
                    .plan_aborted_ground(bag.as_ref(), Some(99.0))
                    .unwrap();
                assert_eq!(ground.plan.dose_g, Some(18.0));
                assert_eq!(ground.plan.debit.bag_debit, with_bag.then_some(18.0));
                assert!(discard.plan_aborted_ground(bag.as_ref(), None).is_err());
                let mut aborted = last.clone();
                aborted.expected = Some(last.checkpoint.stamp.clone());
                aborted.checkpoint.stamp.revision += 1;
                aborted.checkpoint.open_run = discard.open_run.clone();
                aborted.checkpoint.session_json = discard.session_json.clone();
                aborted.aborted_ground = Some(ground);
                aborted.expected_library_effect = marker.clone();
                seq += 1;
                let pending = RecipeCaptureJournalItem {
                    tab: "tab".into(),
                    seq,
                    at_ms: 100_000 + i64::try_from(start).unwrap(),
                    capture: aborted.clone(),
                };
                let pending: RecipeCaptureJournalItem =
                    serde_json::from_str(&serde_json::to_string(&pending).unwrap()).unwrap();
                let apply = Write::RecipeCapture(Box::new(aborted.clone()));
                assert_eq!(
                    store.recipe_capture_delivery(&pending).unwrap(),
                    RecipeCaptureDelivery::Ready
                );
                store.faults().fail_at("recipe_capture.checkpoint", 0);
                assert!(
                    store
                        .apply(&pending.tab, pending.seq, pending.at_ms, &apply)
                        .is_err()
                );
                assert_eq!(
                    store.recipe_capture_delivery(&pending).unwrap(),
                    RecipeCaptureDelivery::Ready
                );
                store.faults().fail_at("apply.committed", 0);
                assert!(
                    store
                        .apply(&pending.tab, pending.seq, pending.at_ms, &apply)
                        .is_err()
                );
                drop(store);
                store = Store::open(&path, OpenOptions::new(Role::Authority)).unwrap();
                assert_eq!(
                    store.recipe_capture_delivery(&pending).unwrap(),
                    RecipeCaptureDelivery::Committed
                );
                assert!(store.get(std::slice::from_ref(&id)).unwrap().is_empty());
                let mut later = pending.clone();
                later.seq += 1;
                later.capture.expected = Some(aborted.checkpoint.stamp.clone());
                later.capture.checkpoint.stamp.revision += 1;
                later.capture.aborted_ground = None;
                later.capture.expected_library_effect = None;
                assert!(matches!(
                    store.recipe_capture_delivery(&later).unwrap(),
                    RecipeCaptureDelivery::Blocked { .. }
                ));
                assert!(matches!(
                    store
                        .apply(
                            "blocked",
                            n as u64 + 1,
                            0,
                            &Write::RecipeCapture(Box::new(later.capture.clone()))
                        )
                        .unwrap(),
                    Applied::Refused { .. }
                ));
                let RecipeCaptureLibraryEffects::Apply {
                    marker: next,
                    updates,
                } = store
                    .recipe_capture_library_effects(&pending, marker.as_ref(), bag.as_slice())
                    .unwrap()
                else {
                    panic!("abort always requires durable marker, even without a bag")
                };
                if let Some(bag) = &mut bag {
                    assert_eq!(updates.len(), 1);
                    assert_eq!(updates[0].before, bag.weight);
                    bag.weight.remaining -= 18.0;
                    assert_eq!(updates[0].remaining, bag.weight.remaining);
                } else {
                    assert!(updates.is_empty());
                }
                // The shell's atomic save is represented by the new saved marker
                // plus the new weights. Before the acknowledgement the journal
                // is retained; both a rollback and a lost acknowledgement retry.
                marker = Some(next.clone());
                let mut wrong = pending.clone();
                wrong.at_ms += 1;
                assert!(store.acknowledge_aborted_ground(&wrong, &next).is_err());
                let mut wrong_marker = next.clone();
                wrong_marker.fingerprint[0] ^= 1;
                assert!(
                    store
                        .acknowledge_aborted_ground(&pending, &wrong_marker)
                        .is_err()
                );
                assert_eq!(
                    store
                        .recipe_capture_library_effects(&pending, marker.as_ref(), bag.as_slice())
                        .unwrap(),
                    RecipeCaptureLibraryEffects::AlreadyApplied
                );
                store.faults().fail_at("recipe_ground.commit", 0);
                assert!(store.acknowledge_aborted_ground(&pending, &next).is_err());
                assert!(matches!(
                    store.recipe_capture_delivery(&later).unwrap(),
                    RecipeCaptureDelivery::Blocked { .. }
                ));
                store.faults().fail_at("recipe_ground.committed", 0);
                assert!(store.acknowledge_aborted_ground(&pending, &next).is_err());
                drop(store);
                store = Store::open(&path, OpenOptions::new(Role::Authority)).unwrap();
                store.acknowledge_aborted_ground(&pending, &next).unwrap();
                assert_eq!(
                    store.recipe_capture_delivery(&later).unwrap(),
                    RecipeCaptureDelivery::Ready
                );
                pending_undos.push((discard, next));
                last = aborted;
            }
            for (n, (mut discard, proof)) in pending_undos.into_iter().enumerate() {
                let id = discard.shot.id.clone();
                core.recipe_shot_kept(&mut discard, 5_000 + u64::try_from(n).unwrap())
                    .unwrap();
                assert!(discard.shot.run.is_some());
                assert!(
                    discard
                        .plan_component_debit(bag.as_ref(), Some(18.0))
                        .is_err()
                );
                if mixed && n == 1 {
                    assert!(discard.needs_brew_summary());
                    discard.finish_brew_summary(bag.as_ref()).unwrap();
                    assert_eq!(discard.summary_row.as_ref().unwrap().bag_debit, Some(4.0));
                } else {
                    assert!(!discard.needs_brew_summary());
                }
                let mut undo =
                    capture_commit(discard, Some(last.checkpoint.stamp.clone()), &authority);
                undo.prior_abort = Some(proof);
                if undo.brew_debit.is_some() {
                    undo.expected_library_effect = marker.clone();
                }
                // The latest marker belongs to the *second* physical abort;
                // the first proof must remain usable without debiting again.
                let mut wrong = undo.clone();
                wrong.prior_abort = None;
                assert!(matches!(
                    store
                        .apply(
                            "no-proof",
                            u64::try_from(n).unwrap() + 1,
                            0,
                            &Write::RecipeCapture(Box::new(wrong))
                        )
                        .unwrap(),
                    Applied::Refused { .. }
                ));
                if n == 0 {
                    let mut wrong = undo.clone();
                    wrong.prior_abort = marker.clone();
                    assert!(matches!(
                        store
                            .apply("wrong-proof", 1, 0, &Write::RecipeCapture(Box::new(wrong)))
                            .unwrap(),
                        Applied::Refused { .. }
                    ));
                }
                let mut wrong = undo.clone();
                let mut row: Value = serde_json::from_str(&wrong.rows[0].row_json).unwrap();
                row["bagDebit"] = serde_json::json!(99);
                wrong.rows[0].row_json = row.to_string();
                assert!(matches!(
                    store
                        .apply(
                            "changed-row",
                            u64::try_from(n).unwrap() + 1,
                            0,
                            &Write::RecipeCapture(Box::new(wrong))
                        )
                        .unwrap(),
                    Applied::Refused { .. }
                ));
                seq += 1;
                let pending = RecipeCaptureJournalItem {
                    tab: "tab".into(),
                    seq,
                    at_ms: 105_000,
                    capture: undo.clone(),
                };
                store.faults().fail_at("recipe_capture.checkpoint", 0);
                assert!(
                    store
                        .apply(
                            &pending.tab,
                            pending.seq,
                            pending.at_ms,
                            &Write::RecipeCapture(Box::new(undo.clone()))
                        )
                        .is_err()
                );
                assert_eq!(
                    store.recipe_capture_delivery(&pending).unwrap(),
                    RecipeCaptureDelivery::Ready
                );
                assert!(store.get(std::slice::from_ref(&id)).unwrap().is_empty());
                assert!(matches!(
                    store
                        .apply(
                            &pending.tab,
                            pending.seq,
                            pending.at_ms,
                            &Write::RecipeCapture(Box::new(undo.clone()))
                        )
                        .unwrap(),
                    Applied::Done(_)
                ));
                let effects = store
                    .recipe_capture_library_effects(&pending, marker.as_ref(), bag.as_slice())
                    .unwrap();
                if mixed && n == 1 {
                    let RecipeCaptureLibraryEffects::Apply {
                        marker: next,
                        updates,
                    } = effects
                    else {
                        panic!("summary-only debit")
                    };
                    assert_eq!(updates.len(), 1);
                    assert_eq!(updates[0].before.remaining, 4.0);
                    assert_eq!(updates[0].remaining, 0.0);
                    bag.as_mut().unwrap().weight.remaining = 0.0;
                    marker = Some(next);
                    assert_eq!(
                        store
                            .recipe_capture_library_effects(
                                &pending,
                                marker.as_ref(),
                                bag.as_slice()
                            )
                            .unwrap(),
                        RecipeCaptureLibraryEffects::AlreadyApplied
                    );
                } else {
                    assert_eq!(effects, RecipeCaptureLibraryEffects::NoChange);
                }
                let row = store.get(std::slice::from_ref(&id)).unwrap();
                assert_eq!(
                    StoredShot::from_json(&row[0].row_json).unwrap().bag_debit,
                    with_bag.then_some(18.0)
                );
                last = undo;
            }
            assert_eq!(
                bag.map(|b| b.weight.remaining),
                with_bag.then_some(if mixed { 0.0 } else { 4.0 })
            );
            assert!(store.get_run(&last.run_id).unwrap().is_some());
            let cut = store.portable_export_begin().unwrap();
            assert_eq!(cut.count, if mixed { 3 } else { 2 });
        }
    }

    #[test]
    fn actual_aborted_shot_allocates_undo_id_without_positive_owner() {
        let mut core = attributed_core(1);
        core.user_session.cup.changes.brew_temp = Some(93.0);
        core.recipe_shot_mint = || "shot:actual-discard".into();
        start_shot(&mut core, 1_000, true);
        core.on_notification(crate::Source::De1State, &[2, 0], 2_000);
        let mut discard = captured(&mut core);
        assert_eq!(discard.disposition, ShotDisposition::DiscardAborted);
        assert!(discard.shot.run.is_none());
        assert!(discard.open_run.as_ref().unwrap().shots.is_empty());
        assert!(
            !discard
                .events
                .iter()
                .any(|e| matches!(e, RunEvent::FlowCounted { .. } | RunEvent::CupEnded))
        );
        assert_eq!(core.user_session.cup.changes.yield_g, Some(40.0));
        // An edit and a new dose reading belong to the next cup, even if the
        // Undo now counts the old pull and closes its recipe.
        core.user_session.cup.changes.yield_g = Some(42.0);
        core.set_cup_dose_reading(19.0, ms_to_duration(2_050), 102_050);
        let old_id = discard.shot.id.clone();
        assert!(core.recipe_shot_kept(&mut discard, 2_085).is_err());
        discard.plan_aborted_ground(None, Some(18.0)).unwrap();
        discard.shot.id = "shot:wrong-discard".into();
        assert!(core.recipe_shot_kept(&mut discard, 2_090).is_err());
        discard.shot.id = old_id.clone();
        let old_record = discard.shot.record.clone();
        let out = core.recipe_shot_kept(&mut discard, 2_100).unwrap();
        assert_eq!(discard.disposition, ShotDisposition::Record);
        assert_eq!(discard.shot.id, old_id);
        assert_eq!(discard.shot.record, old_record);
        assert!(
            discard
                .events
                .iter()
                .any(|e| matches!(e, RunEvent::FlowCounted { flow_id, .. } if flow_id == &old_id))
        );
        assert_eq!(discard.shot.run.as_ref().unwrap().run_id, "run:example");
        assert!(
            discard.plan_component_debit(None, Some(18.0)).is_err(),
            "Undo cannot mint another debit, even without a bag stamp"
        );
        assert!(discard.component_debit.is_none());
        assert_eq!(
            out.events
                .iter()
                .filter(|e| matches!(e, Event::CupEnded { .. }))
                .count(),
            1
        );
        assert_eq!(core.cup().changes.yield_g, Some(42.0));
        assert_eq!(core.cup().changes.brew_temp, None);
        let reading = core.cup().dose_reading.unwrap();
        assert_eq!(reading.g, 19.0);
        assert!(!reading.spent);
        assert!(core.recipe_shot_kept(&mut discard, 2_110).is_err());
        #[cfg(not(target_arch = "wasm32"))]
        {
            let dir = tempfile::tempdir().unwrap();
            let mut store = Store::open(
                dir.path().join("history.db"),
                OpenOptions::new(Role::Authority).create(1),
            )
            .unwrap();
            let authority = store.prepare_recipe_capture_authority().unwrap();
            let commit = capture_commit(discard, None, &authority);
            assert!(matches!(
                store
                    .apply("tab", 1, 0, &Write::RecipeCapture(Box::new(commit.clone())))
                    .unwrap(),
                Applied::Done(_)
            ));
            assert!(store.recipe_capture_committed(&commit).unwrap());
            let raw: Value =
                serde_json::from_str(commit.closed_run_json.as_ref().unwrap()).unwrap();
            assert_eq!(raw["parts"][0]["shotId"], old_id);
            let row = store.get(&[old_id]).unwrap();
            let saved = StoredShot::from_json(&row[0].row_json).unwrap();
            assert_eq!(saved.record, old_record);
        }
    }

    #[test]
    fn stale_discard_undo_keeps_the_actual_row_without_touching_the_new_recipe_cup() {
        let mut core = attributed_core(1);
        core.recipe_shot_mint = || "shot:old-discard".into();
        start_shot(&mut core, 1_000, true);
        core.on_notification(crate::Source::De1State, &[2, 0], 2_000);
        let mut discard = captured(&mut core);
        assert!(discard.shot.run.is_none());
        discard.plan_aborted_ground(None, Some(18.0)).unwrap();
        core.recipe_shot_mint = || "shot:new-kept".into();
        kept_shot(&mut core, 3_000);
        let _ = captured(&mut core);
        let next = core
            .user_session
            .recipe_run
            .as_ref()
            .unwrap()
            .run_id()
            .to_owned();
        core.user_session.cup.changes.yield_g = Some(44.0);
        let before = core.session_state_json(15_000, 115_000);
        let out = core.recipe_shot_kept(&mut discard, 15_100).unwrap();
        assert_eq!(discard.shot.id, "shot:old-discard");
        assert_eq!(discard.disposition, ShotDisposition::Record);
        assert!(discard.shot.run.is_none());
        assert!(discard.session_json.is_empty());
        assert!(discard.events.is_empty());
        assert!(out.events.is_empty() && out.commands.is_empty());
        assert_eq!(
            core.user_session.recipe_run.as_ref().unwrap().run_id(),
            next
        );
        assert_eq!(core.session_state_json(15_000, 115_000), before);
    }

    #[test]
    fn undo_during_a_new_physical_shot_keeps_only_the_discarded_row() {
        let mut core = attributed_core(1);
        core.recipe_shot_mint = || "shot:discarded-before-flow".into();
        start_shot(&mut core, 1_000, true);
        core.on_notification(crate::Source::De1State, &[2, 0], 2_000);
        let mut discard = captured(&mut core);
        discard.plan_aborted_ground(None, Some(18.0)).unwrap();
        core.recipe_shot_mint = || "shot:current-flow".into();
        start_shot(&mut core, 3_000, true);
        let before = core.session_state_json(3_500, 103_500);
        let out = core.recipe_shot_kept(&mut discard, 3_500).unwrap();
        assert_eq!(discard.disposition, ShotDisposition::Record);
        assert_eq!(discard.shot.id, "shot:discarded-before-flow");
        assert!(discard.shot.run.is_none());
        assert!(out.events.is_empty() && out.commands.is_empty());
        assert_eq!(core.session_state_json(3_500, 103_500), before);
        core.on_notification(crate::Source::De1State, &[2, 0], 15_000);
        let current = captured(&mut core);
        assert_eq!(current.shot.id, "shot:current-flow");
        assert!(current.shot.run.is_some());
        assert!(
            current
                .events
                .iter()
                .any(|event| matches!(event, RunEvent::Closed(_)))
        );
    }

    #[test]
    fn pick_lock_uses_actual_machine_and_hand_clock_state() {
        use crate::Source;
        let mut core = CremaCore::new();
        assert_eq!(core.pick_lock(), None);
        core.brew_session_arm(RECIPE, false);
        assert_eq!(
            core.pick_lock(),
            None,
            "an armed recipe does not lock picks"
        );
        assert_eq!(core.recipe_run_view().unwrap().phase, RunPhase::Armed);
        core.set_wall_clock(0, 100_000);
        core.brew_session_begin(1_000);
        assert_eq!(core.pick_lock().unwrap().reason, PickLockReason::Brew);
        assert_eq!(core.recipe_run_view().unwrap().clock.at_ms, 101_000);
        core.brew_session_pause(2_000);
        assert_eq!(core.pick_lock().unwrap().reason, PickLockReason::Brew);
        let paused = core.recipe_run_view().unwrap().clock;
        assert_eq!(paused.at_ms, 102_000);
        assert_eq!(paused.elapsed_ms, 1_000);
        core.brew_session_cancel();
        assert_eq!(core.pick_lock(), None);

        for (state, reason) in [
            (4, PickLockReason::Shot),
            (5, PickLockReason::Steam),
            (6, PickLockReason::Water),
            (15, PickLockReason::Flush),
            (16, PickLockReason::Steam),
        ] {
            let mut core = CremaCore::new();
            core.on_notification(Source::De1State, &[state, 5], 1_000);
            assert_eq!(core.pick_lock().unwrap().reason, reason);
        }
    }

    #[test]
    fn session_resume_rebases_paused_run_and_preserves_cup_without_commands() {
        let mut old = CremaCore::new();
        old.set_wall_clock(0, 100_000);
        old.set_cup_dose_reading(18.0, Duration::ZERO, 100_000);
        old.brew_session_arm(RECIPE, false);
        old.brew_session_begin(1_000);
        old.brew_session_pause(4_000);
        let before = old.user_session.recipe_run.as_ref().unwrap();
        assert_eq!(before.elapsed_ms(5_000), 3_000);
        let id = before.run_id().to_owned();
        let saved = old.session_state_json(5_000, 105_000);
        let raw: Value = serde_json::from_str(&saved).unwrap();
        assert!(raw["run"]["run"].get("samples").is_none());

        let mut fresh = CremaCore::new();
        let out = fresh.session_resume(&saved, 0, 115_000).unwrap();
        assert!(out.commands.is_empty());
        assert_eq!(fresh.cup(), old.cup());
        let run = fresh.user_session.recipe_run.as_ref().unwrap();
        assert_eq!(run.run_id(), id);
        assert_eq!(run.phase(), RunPhase::Paused);
        assert_eq!(run.elapsed_ms(0), 3_000);
        fresh.brew_session_resume(1_000);
        let run = fresh.user_session.recipe_run.as_ref().unwrap();
        assert_eq!(run.elapsed_ms(3_000), 5_000);
    }

    #[test]
    fn session_resume_accepts_legacy_cup_and_drops_invalid_run_only() {
        let mut old = CremaCore::new();
        old.set_cup_dose_reading(18.0, Duration::ZERO, 100_000);
        let mut fresh = CremaCore::new();
        let out = fresh.session_resume(&old.cup_json(), 0, 101_000).unwrap();
        assert!(out.commands.is_empty());
        assert_eq!(fresh.cup(), old.cup());
        assert!(fresh.user_session.recipe_run.as_ref().is_none());

        let mut raw: Value = serde_json::from_str(&old.session_state_json(0, 100_000)).unwrap();
        raw["run"] = serde_json::json!({"v": 99});
        let out = fresh.session_resume(&raw.to_string(), 0, 101_000).unwrap();
        assert!(out.commands.is_empty());
        assert!(
            out.events
                .iter()
                .any(|e| matches!(e, Event::DecodeError { .. }))
        );
        assert_eq!(fresh.cup(), old.cup());
        assert!(fresh.user_session.recipe_run.as_ref().is_none());

        raw["v"] = serde_json::json!(99);
        assert!(fresh.session_resume(&raw.to_string(), 0, 101_000).is_err());
        assert_eq!(fresh.cup(), old.cup());
    }
}

#[cfg(test)]
mod legacy_facade_tests {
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
