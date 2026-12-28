//! One pure JSON contract for native and wasm recipe capture. Neither shell
//! reconstructs actual rows, run links, predecessor revisions or debit plans.
//! The shell owns the exclusive local history/library input gate and journal.
use super::*;
use de1_history::capture::{
    RecipeCaptureCommit, RecipeCaptureEffectMarker, RecipeCaptureGroupEvidence, RowIn,
};
use serde_json::json;

fn parse<T: serde::de::DeserializeOwned>(text: &str) -> Result<T, String> {
    serde_json::from_str(text).map_err(|e| e.to_string())
}
fn encode<T: Serialize>(value: &T) -> Result<String, String> {
    serde_json::to_string(value).map_err(|e| e.to_string())
}

/// An expected refusal as an ordinary result; every other error stays one.
fn refusal_as_result(result: Result<String, RecipeActionError>) -> Result<String, String> {
    match result {
        Err(RecipeActionError::Refused(message)) => encode(&json!({ "refused": message })),
        other => other.map_err(String::from),
    }
}

/// A refused change and the store's answer, as far as
/// [`CremaCore::recipe_refused_line`] reads them.
#[derive(Debug, Deserialize)]
struct RefusedRequest {
    commit: RefusedCommit,
    plain: RefusedPlain,
}
#[derive(Debug, Deserialize)]
struct RefusedCommit {
    run_id: String,
    #[serde(default)]
    closed_run_json: Option<String>,
}
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RefusedPlain {
    parts: Vec<RefusedPart>,
    #[serde(default)]
    shot_lost: bool,
}
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RefusedPart {
    #[serde(default)]
    row_json: Option<String>,
}

/// Facts from one local library cut and, on the route that numbers at
/// delivery, the current writable authority and its predecessor, supplied,
/// never guessed by the core. A numbered entry (X66) carries its own
/// number: then the facts are the library's alone.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct LocalFacts {
    #[serde(default)]
    authority: Option<CaptureAuthority>,
    #[serde(default)]
    expected: Option<CaptureRevision>,
    #[serde(default)]
    marker: Option<RecipeCaptureEffectMarker>,
    #[serde(default)]
    bags: Vec<BrewDebitBag>,
    #[serde(default)]
    fallback_dose_g: Option<f32>,
}
impl LocalFacts {
    fn validate(&self) -> Result<(), String> {
        let authority = self.authority.as_ref();
        if authority.is_some_and(|a| a.epoch.trim().is_empty())
            || (authority.is_none() && self.expected.is_some())
            || self.expected.as_ref().is_some_and(|s| {
                Some(&s.authority) != authority
                    || s.revision == 0
                    || s.lineage.trim().is_empty()
                    || s.revision == u64::MAX
            })
            || self
                .marker
                .as_ref()
                .is_some_and(|m| authority.is_some_and(|a| &m.stamp.authority != a))
            || self.fallback_dose_g.is_some_and(|g| !g.is_finite())
        {
            return Err("Invalid local recipe authority or predecessor".into());
        }
        let mut ids = std::collections::BTreeSet::new();
        if self.bags.iter().any(|bag| {
            bag.bean_id.trim().is_empty()
                || !ids.insert(&bag.bean_id)
                || !bag.weight.remaining.is_finite()
                || bag.weight.remaining < 0.0
                || !bag.weight.bag_size.is_finite()
                || bag.weight.bag_size < 0.0
        }) {
            return Err("Invalid local recipe bag facts".into());
        }
        Ok(())
    }
    fn bag(&self, bean: Option<&str>) -> Option<&BrewDebitBag> {
        self.bags.iter().find(|b| Some(b.bean_id.as_str()) == bean)
    }
    /// The commit's predecessor and checkpoint: under the entry's own
    /// number on the write-behind route (X66), else after the cut's.
    fn checkpoint(
        &self,
        revision: Option<&CaptureRevision>,
        run_id: &str,
        open_run: Option<OpenRunProjection>,
        session_json: String,
    ) -> Result<(Option<CaptureRevision>, CaptureCheckpoint), String> {
        let (expected, stamp) = match (revision, &self.authority) {
            // The library's marker may be a gone history's (after an erase):
            // it only guards the library, so it doesn't hold up the entry.
            (Some(own), None) => {
                let expected = (own.revision > 1).then(|| CaptureRevision {
                    revision: own.revision - 1,
                    ..own.clone()
                });
                (expected, own.clone())
            }
            (None, Some(authority)) => (
                self.expected.clone(),
                CaptureRevision {
                    authority: authority.clone(),
                    lineage: self
                        .expected
                        .as_ref()
                        .map_or_else(|| run_id.to_owned(), |s| s.lineage.clone()),
                    revision: self.expected.as_ref().map_or(1, |s| s.revision + 1),
                },
            ),
            (Some(_), Some(_)) => return Err("A numbered entry carries its own number".into()),
            (None, None) => return Err("Missing local recipe authority".into()),
        };
        Ok((
            expected,
            CaptureCheckpoint {
                stamp,
                open_run,
                session_json,
            },
        ))
    }
}
fn closed_json(events: &[RunEvent]) -> Result<Option<String>, String> {
    events
        .iter()
        .find_map(|event| match event {
            RunEvent::Closed(c) => Some(encode(&c.record)),
            _ => None,
        })
        .transpose()
}
fn session_capture(
    mut change: RecipeSessionChange,
    revision: Option<&CaptureRevision>,
    facts: &LocalFacts,
) -> Result<RecipeCaptureCommit, String> {
    // A hand brew frozen at its close is debited against the bag now (X66).
    // The bag is looked up by the brew's own bean, so it always matches.
    if let Some(mut draft) = change.brew_draft.take() {
        let (row, plan) = draft.finish(facts.bag(draft.bean_id()))?;
        change.summary_row = Some(Box::new(row));
        change.brew_debit = Some(plan);
    }
    let (expected, checkpoint) = facts.checkpoint(
        revision,
        &change.run_id,
        change.open_run,
        change.session_json,
    )?;
    Ok(RecipeCaptureCommit {
        expected,
        checkpoint,
        run_id: change.run_id,
        rows: change
            .summary_row
            .map(|row| row.to_json().map(RowIn::new))
            .transpose()
            .map_err(|e| e.to_string())?
            .into_iter()
            .collect(),
        closed_run_json: closed_json(&change.events)?,
        replaced_shots: vec![],
        released_shots: change.released_shots,
        expected_library_effect: change.brew_debit.as_ref().and(facts.marker.clone()),
        brew_debit: change.brew_debit,
        component_debit: None,
        aborted_ground: None,
        prior_abort: None,
        session_only: change.session_only,
        run_only_if_no_rows: change.run_only_if_no_rows,
    })
}

// The runner's cues and samples, for the shell's sound, flash and chart.
fn hand_events(events: &[RunEvent]) -> Vec<Value> {
    events
        .iter()
        .filter_map(|event| match event {
            RunEvent::Cue {
                cue,
                index,
                step_id,
            } => Some(json!({"kind":"cue","cue":cue,"index":index,"stepId":step_id})),
            RunEvent::Sample(sample) => Some(json!({"kind":"sample","sample":sample})),
            _ => None,
        })
        .collect()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AtFacts {
    #[serde(default)]
    facts: Option<LocalFacts>,
    at: RunNow,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ArmRequest {
    /// None on the write-behind route (X66).
    #[serde(default)]
    facts: Option<LocalFacts>,
    at: RunNow,
    recipe: Value,
    arm: RunArm,
    validation: RecipeFacts,
    /// The profile each Shot step runs, by step id (§3.5); optional.
    #[serde(default)]
    shot_profiles: BTreeMap<String, de1_domain::CremaProfile>,
}
/// A headless arm on the wire (§3.8): the local arm's fields and the
/// source, and nothing that can name a step or a start.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct HeadlessArmRequest {
    /// None on the write-behind route (X66).
    #[serde(default)]
    facts: Option<LocalFacts>,
    at: RunNow,
    source: de1_domain::HeadlessSource,
    recipe: Value,
    arm: RunArm,
    validation: RecipeFacts,
    #[serde(default)]
    shot_profiles: BTreeMap<String, de1_domain::CremaProfile>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ResumeRequest {
    facts: LocalFacts,
    at: RunNow,
    checkpoint: CaptureCheckpoint,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct DetachRequest {
    /// None on the write-behind route (X66).
    #[serde(default)]
    facts: Option<LocalFacts>,
    at: RunNow,
    action: RunAction,
    shot_id: String,
}
#[derive(Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum HandInput {
    Action {
        action: RunAction,
    },
    Reading {
        role: DeviceRole,
        weight_g: f32,
        flow_g_s: Option<f32>,
    },
    Tick,
}
impl From<HandInput> for RecipeHandInput {
    fn from(input: HandInput) -> Self {
        match input {
            HandInput::Action { action } => Self::Action(action),
            HandInput::Reading {
                role,
                weight_g,
                flow_g_s,
            } => Self::Reading(RunReading {
                role,
                weight_g,
                flow_g_s,
            }),
            HandInput::Tick => Self::Tick,
        }
    }
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct HandRequest {
    /// None on the write-behind route (X66).
    #[serde(default)]
    facts: Option<LocalFacts>,
    at: RunNow,
    input: HandInput,
    #[serde(default)]
    group_evidence: Option<RecipeCaptureGroupEvidence>,
    /// What the shell's selection gives the run now, with a Start.
    #[serde(default)]
    picked: Option<super::shot_prepare::StartProfiles>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RunnerActionRequest {
    /// None on the write-behind route (X66).
    #[serde(default)]
    facts: Option<LocalFacts>,
    at: RunNow,
    action: RunAction,
    group_evidence: Option<RecipeCaptureGroupEvidence>,
    /// What the shell's selection gives the run now, with a Start.
    #[serde(default)]
    picked: Option<super::shot_prepare::StartProfiles>,
}
/// A remote's `control` frame on the hub, as it came.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RelayedRequest {
    /// None on the write-behind route (X66).
    #[serde(default)]
    facts: Option<LocalFacts>,
    at: RunNow,
    method: String,
    args: String,
    group_evidence: Option<RecipeCaptureGroupEvidence>,
    /// What the shell's selection gives the run now, with a Start.
    #[serde(default)]
    picked: Option<super::shot_prepare::StartProfiles>,
}
/// Start on a machine step, with no history facts (X62): it changes no
/// checkpoint and debits nothing, so the shell needn't take its history cut.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StartMachineRequest {
    at: RunNow,
    action: RunAction,
    /// What the shell's selection gives the run now, with a Start.
    #[serde(default)]
    picked: Option<super::shot_prepare::StartProfiles>,
}
/// What a Steam step is set to for this cup, `null` to take it off.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SteamStepSetRequest {
    /// None on the write-behind route (X66).
    #[serde(default)]
    facts: Option<LocalFacts>,
    at: RunNow,
    run_id: String,
    step_id: String,
    set: Option<de1_domain::SteamSetTo>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct QuickSaveRequest {
    recipe: Value,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RecipeSavedRequest {
    /// None on the write-behind route (X66).
    #[serde(default)]
    facts: Option<LocalFacts>,
    at: RunNow,
    recipe: Value,
    validation: RecipeFacts,
    #[serde(default)]
    shot_profiles: BTreeMap<String, de1_domain::CremaProfile>,
    /// `QuickSaveRecipe::cup`, as the plan gave it.
    cup: de1_domain::RecipeCupSave,
    #[serde(default)]
    undo: bool,
}
/// A Start's answer, as [`transition_json`] gives it: a Start moves no
/// checkpoint, so it never has a capture.
fn start_json(change: RecipeHandChange) -> Result<String, RecipeActionError> {
    match change {
        RecipeHandChange::Machine(output) => Ok(encode(
            &json!({"capture":null,"output":output,"events":[]}),
        )?),
        _ => Err("A Start changed the run".into()),
    }
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct KeepRequest {
    /// None on the write-behind route (X66).
    #[serde(default)]
    facts: Option<LocalFacts>,
    at: RunNow,
    proof: RecipeCaptureEffectMarker,
}

/// Opaque ownership of one actual physical handoff. The frozen telemetry,
/// private discard provenance and summary draft stay in Rust. The shell
/// retains an aborted handle only while its existing Undo is offered.
#[derive(Debug)]
pub struct RecipeShotHandoff {
    capture: RecipeCapturedShot,
    prepared: Option<RecipeCaptureEffectMarker>,
    /// Its number in the store's order (X66), if the entry had one.
    revision: Option<CaptureRevision>,
}
impl RecipeShotHandoff {
    /// The handle a durable inbox entry delivers through: the same
    /// payload the live take held, whether the entry was written a moment
    /// ago or recovered after a restart.
    ///
    /// # Errors
    /// Not a stored attributed shot entry.
    pub fn from_entry_json(entry_json: &str) -> Result<Self, String> {
        match RecipeCaptureEntry::from_json(entry_json)? {
            RecipeCaptureEntry::Shot {
                capture, revision, ..
            } => Ok(Self {
                capture: *capture,
                prepared: None,
                revision,
            }),
            _ => Err("Not an attributed shot entry".into()),
        }
    }
    #[cfg(test)]
    pub(crate) fn from_capture(capture: RecipeCapturedShot) -> Self {
        Self {
            capture,
            prepared: None,
            revision: None,
        }
    }
    /// Read only; never reconstruct a new row from this view.
    pub fn snapshot_json(&self) -> Result<String, String> {
        encode(
            &json!({"shot":self.capture.shot,"disposition":self.capture.disposition,"needsSummary":self.capture.needs_brew_summary()}),
        )
    }
    /// Freeze this physical completion once. An aborted capture is rowless
    /// and carries its ground debit. A fresh kept capture uses current bag
    /// facts and the exact post-component same-bag summary balance.
    pub fn prepare_capture_json(&mut self, facts_json: &str) -> Result<String, String> {
        let facts: LocalFacts = parse(facts_json)?;
        facts.validate()?;
        if self.prepared.is_some() {
            return Err("Physical capture already prepared".into());
        }
        let mut candidate = self.capture.clone();
        let capture = physical_capture(&mut candidate, self.revision.as_ref(), &facts, None)?;
        let json = encode(&capture)?;
        self.prepared = Some(RecipeCaptureEffectMarker {
            stamp: capture.checkpoint.stamp.clone(),
            fingerprint: capture.fingerprint().map_err(|e| e.to_string())?,
        });
        self.capture = candidate;
        Ok(json)
    }
}
/// A stored session entry's capture against the current local cut.
///
/// # Errors
/// Not a session entry, or invalid facts.
pub fn recipe_entry_session_capture_json(
    entry_json: &str,
    facts_json: &str,
) -> Result<String, String> {
    let facts: LocalFacts = parse(facts_json)?;
    facts.validate()?;
    match RecipeCaptureEntry::from_json(entry_json)? {
        RecipeCaptureEntry::Session {
            change, revision, ..
        } => encode(&session_capture(*change, revision.as_ref(), &facts)?),
        _ => Err("Not a session entry".into()),
    }
}

/// A stored unowned entry's ordinary `StoredShot` JSON.
///
/// # Errors
/// Not an unowned entry.
pub fn recipe_entry_unowned_json(entry_json: &str) -> Result<String, String> {
    match RecipeCaptureEntry::from_json(entry_json)? {
        RecipeCaptureEntry::Unowned { shot, .. } => encode(&shot),
        _ => Err("Not an unowned entry".into()),
    }
}

fn physical_capture(
    shot: &mut RecipeCapturedShot,
    revision: Option<&CaptureRevision>,
    facts: &LocalFacts,
    proof: Option<RecipeCaptureEffectMarker>,
) -> Result<RecipeCaptureCommit, String> {
    let bean = shot
        .shot
        .bean
        .as_ref()
        .and_then(|b| b.bean_id.as_deref())
        .map(str::to_owned);
    let bag = facts.bag(bean.as_deref());
    let aborted = shot.disposition == ShotDisposition::DiscardAborted;
    let run_id = shot
        .shot
        .run
        .as_ref()
        .map(|r| r.run_id.clone())
        .or_else(|| shot.open_run.as_ref().map(|r| r.run_id.clone()))
        .ok_or("Missing attributed run identity")?;
    let mut ground = None;
    let mut rows = vec![];
    if aborted {
        ground = Some(shot.plan_aborted_ground(bag, facts.fallback_dose_g)?);
    } else {
        if proof.is_none() {
            shot.plan_component_debit(bag, facts.fallback_dose_g)?;
        }
        if let Some(draft) = &shot.pending_brew_summary {
            let summary_bean = draft.bean_id();
            let post = shot
                .component_debit
                .as_ref()
                .filter(|_| summary_bean.is_some() && summary_bean == bean.as_deref())
                .map(ComponentDebitPlan::post_bag);
            let summary_bag = post
                .as_ref()
                .map_or_else(|| facts.bag(summary_bean), Option::as_ref);
            shot.finish_brew_summary(summary_bag)?;
        }
        rows.push(RowIn::new(shot.shot.to_json().map_err(|e| e.to_string())?));
        if let Some(row) = &shot.summary_row {
            rows.push(RowIn::new(row.to_json().map_err(|e| e.to_string())?));
        }
    }
    let has_effect =
        ground.is_some() || shot.component_debit.is_some() || shot.brew_debit.is_some();
    let (expected, checkpoint) = facts.checkpoint(
        revision,
        &run_id,
        shot.open_run.clone(),
        shot.session_json.clone(),
    )?;
    Ok(RecipeCaptureCommit {
        expected,
        checkpoint,
        run_id,
        rows,
        closed_run_json: closed_json(&shot.events)?,
        replaced_shots: shot.replaced_shots.clone(),
        released_shots: vec![],
        component_debit: shot.component_debit.clone(),
        brew_debit: shot.brew_debit.clone(),
        aborted_ground: ground,
        prior_abort: proof,
        expected_library_effect: has_effect.then(|| facts.marker.clone()).flatten(),
        session_only: aborted,
        run_only_if_no_rows: false,
    })
}

impl CremaCore {
    /// The head of the sealed FIFO, if any. Never skip an earlier handoff.
    pub fn recipe_pending_kind(&self) -> Option<String> {
        if !self.recipe_local_capture_active() {
            return None;
        }
        match self.pending_recipe_handoffs.front()? {
            PendingRecipeHandoff::Shot(p) if !p.session_json.is_empty() => Some("shot".into()),
            PendingRecipeHandoff::Unowned(_) => Some("unowned".into()),
            PendingRecipeHandoff::Session(c, ..) if !c.session_json.is_empty() => {
                Some("session".into())
            }
            _ => None,
        }
    }
    /// The native identity of the FIFO's head, sealed or not: an inbox
    /// entry with this id is stored but not yet released by the core, so
    /// the shell never delivers it until its acknowledgement lands (#1040
    /// review 6).
    pub fn recipe_pending_head_id(&self) -> Option<String> {
        if !self.recipe_local_capture_active() {
            return None;
        }
        self.pending_recipe_handoffs
            .front()
            .map(|p| p.id().to_owned())
    }

    /// The completion identity of a sealed physical head (shot or unowned):
    /// the shell supplies only the context it kept for that exact
    /// `ShotCompleted.recipe_capture`, whatever order outputs arrived in.
    pub fn recipe_pending_capture(&self) -> Option<u32> {
        if !self.recipe_local_capture_active() {
            return None;
        }
        self.pending_recipe_handoffs
            .front()
            .filter(|p| p.sealed())
            .and_then(PendingRecipeHandoff::capture_id)
    }
    /// Actual core output view, not a shell timer or runner.
    pub fn recipe_run_view_json(&self) -> Result<String, String> {
        encode(&self.recipe_run_view())
    }
    /// Whether the local runner owns recipe capture.
    pub fn recipe_attributed_active(&self) -> bool {
        self.user_session.recipe_attribution && !self.read_only
    }
    /// Whether the shell's local capture route owns completions (set by
    /// the route or an attributed arm). Then every recordable completion
    /// carries a native FIFO identity and none is left in the ordinary slot.
    pub fn recipe_local_capture_active(&self) -> bool {
        !self.read_only && self.capture_owner == CaptureOwner::Local
    }
    /// The shell's local capture route takes ownership of completions: from
    /// now on each recordable completion is queued with its own identity
    /// for the route's one consumer. Enable it before the route accepts a
    /// completion. `false` retires the route ([`Self::recipe_retire_route`]).
    pub fn recipe_set_local_capture(&mut self, enabled: bool) {
        if enabled {
            self.capture_owner = CaptureOwner::Local;
        } else {
            self.recipe_retire_route();
        }
    }
    /// Retire the local route: completions are ordinary again, and the
    /// attribution and attributed run it owned go with it, so nothing is
    /// queued for a consumer that no longer runs. The shell takes every
    /// completion it can into its inbox first; whatever is still queued
    /// (a head whose completion it never saw) is dropped and counted.
    pub fn recipe_retire_route(&mut self) -> u32 {
        let dropped = u32::try_from(self.pending_recipe_handoffs.len()).unwrap_or(u32::MAX);
        self.pending_recipe_handoffs.clear();
        self.capture_owner = CaptureOwner::Ordinary;
        self.recipe_write_behind = None;
        if std::mem::take(&mut self.user_session.recipe_attribution) {
            self.set_recipe_run(None);
            self.user_session.recipe_reading_seq = None;
            self.user_session.recipe_brew_selections = None;
        }
        self.user_session.recipe_last_run = None;
        self.user_session.recipe_relayed_run = None;
        dropped
    }
    /// Open the write-behind route (X66) over JSON,
    /// `{authority, checkpoint, at}`: the store's identity and its last
    /// checkpoint (or `null`), read once the shell's inbox is fully written.
    /// From here every tap queues its change as a numbered entry and takes
    /// no history facts. See [`Self::recipe_open_route`].
    ///
    /// # Errors
    /// As [`Self::recipe_open_route`]; the route stays closed.
    pub fn recipe_open_route_json(&mut self, request: &str) -> Result<(), String> {
        let r: OpenRouteRequest = parse(request)?;
        self.recipe_open_route(r.authority, r.checkpoint.as_ref(), r.at)
    }
    /// What to tell the person when the store has set a recipe's change
    /// aside for good (#1323): once per recipe, and again only if something
    /// it made couldn't be kept either. `request` is
    /// `{commit, plain}`: the change, and the store's answer to it. `None`
    /// when it was said already, or when only the run's progress was
    /// refused, which leaves nothing missing from History.
    ///
    /// # Errors
    /// An unreadable request.
    pub fn recipe_refused_line(&mut self, request: &str) -> Result<Option<String>, String> {
        let r: RefusedRequest = parse(request)?;
        let kept = r.plain.parts.iter().any(|p| p.row_json.is_some());
        let lost = r.plain.shot_lost;
        if !kept && !lost && r.commit.closed_run_json.is_none() {
            return Ok(None);
        }
        let said = self.recipe_refused_said.as_ref();
        if said.is_some_and(|s| s.run_id == r.commit.run_id && (s.lost || !lost)) {
            return Ok(None);
        }
        self.recipe_refused_said = Some(RefusedSaid {
            run_id: r.commit.run_id,
            lost,
        });
        let line = "The recipe\u{2019}s record couldn\u{2019}t be saved";
        Ok(Some(match (kept, lost) {
            (_, true) => format!("{line}, and not everything it made is in History"),
            (true, false) => format!("{line}. What it made is in History"),
            (false, false) => line.to_owned(),
        }))
    }
    /// Reopen the write-behind route after a verdict (X66 item 6), as
    /// [`Self::recipe_open_route_json`] takes it, in one step and only while
    /// nothing waits here: a change queued between the shell's look and a
    /// retirement would be dropped with it. Nor while a flow runs on the
    /// machine, which the run's resume refuses. False, changing nothing,
    /// then; the shell asks again after its next round.
    ///
    /// # Errors
    /// An unreadable request changes nothing; a refused open leaves the
    /// route closed.
    pub fn recipe_reopen_route_json(&mut self, request: &str) -> Result<bool, String> {
        let r: OpenRouteRequest = parse(request)?;
        // What the run's resume refuses once the route is retired: a flow
        // on the machine, or a shot still settling.
        let machine_busy = self
            .last_state
            .and_then(|s| ActiveMode::of(s.state))
            .is_some()
            || self.shot_started.is_some()
            || self.post_shot_settle.is_some();
        if !self.pending_recipe_handoffs.is_empty() || machine_busy {
            return Ok(false);
        }
        self.recipe_retire_route();
        self.recipe_open_route(r.authority, r.checkpoint.as_ref(), r.at)?;
        Ok(true)
    }
    /// The history authority a change is captured under: the route's on
    /// the write-behind route, which takes no history facts (X66), else the
    /// shell cut's. Checked before anything changes.
    fn recipe_cut_authority(&self, facts: Option<&LocalFacts>) -> Result<CaptureAuthority, String> {
        if let Some(facts) = facts {
            facts.validate()?;
        }
        match (&self.recipe_write_behind, facts) {
            (Some(route), None) => Ok(route.authority.clone()),
            (
                None,
                Some(LocalFacts {
                    authority: Some(authority),
                    ..
                }),
            ) => Ok(authority.clone()),
            (Some(_), Some(_)) => Err("The write-behind route takes no history facts".into()),
            (None, _) => Err("Missing local recipe authority".into()),
        }
    }
    /// Group evidence must be of the cut it came with (and of the tap's run,
    /// where given). The write-behind route needs none and reads none.
    fn recipe_cut_evidence(
        facts: Option<&LocalFacts>,
        evidence: Option<&RecipeCaptureGroupEvidence>,
        run_id: Option<&str>,
    ) -> Result<(), String> {
        let (Some(facts), Some(g)) = (facts, evidence) else {
            return Ok(());
        };
        if facts.expected.as_ref() != Some(&g.stamp) || run_id.is_some_and(|id| g.run_id != id) {
            return Err("Linked group evidence changed".into());
        }
        Ok(())
    }
    /// A change's capture: on the write-behind route it is queued as the
    /// next numbered entry, for the shell to write afterwards, and there is
    /// none now (X66); otherwise it is captured against the shell's cut.
    fn recipe_emit(
        &mut self,
        change: RecipeSessionChange,
        facts: Option<&LocalFacts>,
    ) -> Result<Option<RecipeCaptureCommit>, String> {
        match facts {
            Some(facts) if self.recipe_write_behind.is_none() => {
                session_capture(change, None, facts).map(Some)
            }
            None if self.recipe_write_behind.is_some() => {
                self.queue_session_handoff(change);
                Ok(None)
            }
            _ => Err("History facts don't fit this route".into()),
        }
    }
    /// A change's capture inline, as the change that edits stored rows
    /// needs: on the write-behind route under the next number, with nothing
    /// waiting ahead of it ([`Self::recipe_nothing_waiting`]).
    fn recipe_capture_now(
        &mut self,
        change: RecipeSessionChange,
        facts: Option<&LocalFacts>,
    ) -> Result<RecipeCaptureCommit, String> {
        if facts.is_some() {
            return self
                .recipe_emit(change, facts)?
                .ok_or_else(|| "No capture".to_owned());
        }
        let revision = self.recipe_number_next(&change.run_id);
        session_capture(change, revision.as_ref(), &LocalFacts::default())
    }
    /// A runner change as the shells take it: `capture` is the change's
    /// capture, `null` when there is none now (an observation, a machine
    /// command, or the write-behind route); `note` is for the shell's log.
    fn recipe_transition_json(
        &mut self,
        change: RecipeHandChange,
        facts: Option<&LocalFacts>,
    ) -> Result<String, String> {
        match change {
            RecipeHandChange::Observed(events) => encode(
                &json!({"capture":null,"output":CoreOutput::default(),"events":hand_events(&events)}),
            ),
            RecipeHandChange::Machine(output) => {
                encode(&json!({"capture":null,"output":output,"events":[]}))
            }
            RecipeHandChange::Checkpoint { change, output } => {
                let events = hand_events(&change.events);
                let note = change.note.clone();
                let capture = self.recipe_emit(*change, facts)?;
                let mut out = json!({"capture":capture,"output":output,"events":events});
                if let Some(note) = note {
                    out["note"] = note.into();
                }
                encode(&out)
            }
        }
    }
    /// Set a Steam step's grams or seconds for this cup, `{facts?, at, runId,
    /// stepId, set: {"milkG": 150} | {"steamS": 25} | null}`; `null` goes back
    /// to the recipe's. An empty `runId`, as a ready card has, is the picked
    /// recipe's before Start: the value waits for the arm, and the run view
    /// is of an ended run until then. The answer is a run action's, an expected refusal
    /// `{"refused": message}` included.
    pub fn recipe_set_steam_step_json(&mut self, request: &str) -> Result<String, String> {
        refusal_as_result(self.recipe_set_steam_step_wire(request))
    }
    fn recipe_set_steam_step_wire(&mut self, request: &str) -> Result<String, RecipeActionError> {
        let r: SteamStepSetRequest = parse(request)?;
        self.recipe_cut_authority(r.facts.as_ref())?;
        let change = self.recipe_set_steam_step(&r.run_id, &r.step_id, r.set, r.at)?;
        Ok(self.recipe_transition_json(change, r.facts.as_ref())?)
    }
    /// The armed recipe with this cup's values in it, `{recipe}` (its stored
    /// document) in, a `QuickSaveRecipe` or `null` out: the Save plan's input.
    pub fn recipe_quick_save_json(&self, request: &str) -> Result<String, String> {
        let r: QuickSaveRequest = parse(request)?;
        let stored = RecipeDoc::from_value(r.recipe).map_err(|e| e.to_string())?;
        encode(&serde_json::to_value(self.recipe_quick_save(&stored)).map_err(|e| e.to_string())?)
    }
    /// The Done card's Save (#1494): `{recipe}` as stored with what the cup
    /// that is Done was made with; a `QuickSaveRecipe`, or `null` for nothing.
    pub fn recipe_done_save_json(&self, request: &str) -> Result<String, String> {
        let r: QuickSaveRequest = parse(request)?;
        let stored = RecipeDoc::from_value(r.recipe).map_err(|e| e.to_string())?;
        encode(&serde_json::to_value(self.recipe_done_save(&stored)).map_err(|e| e.to_string())?)
    }
    /// The recipe [`Self::recipe_quick_save_json`] gave is stored, or with
    /// `undo` the one from before it is again: `{facts?, at, recipe,
    /// validation, shotProfiles, cup, undo?}`. The answer is a run action's.
    pub fn recipe_saved_json(&mut self, request: &str) -> Result<String, String> {
        refusal_as_result(self.recipe_saved_wire(request))
    }
    fn recipe_saved_wire(&mut self, request: &str) -> Result<String, RecipeActionError> {
        let r: RecipeSavedRequest = parse(request)?;
        self.recipe_cut_authority(r.facts.as_ref())?;
        let recipe = RecipeDoc::from_value(r.recipe).map_err(|e| e.to_string())?;
        let change =
            self.recipe_saved(recipe, r.shot_profiles, &r.validation, &r.cup, r.undo, r.at)?;
        Ok(self.recipe_transition_json(change, r.facts.as_ref())?)
    }
    /// The frozen cup bag a hand brew's close debits, from the cut's facts;
    /// none on the write-behind route, where the debit waits for delivery.
    fn recipe_brew_bag<'f>(&self, facts: Option<&'f LocalFacts>) -> Option<&'f BrewDebitBag> {
        let bean = self
            .user_session
            .recipe_brew_selections
            .as_ref()
            .and_then(|s| s.bean.as_ref())
            .and_then(|b| b.bean_id.as_deref());
        facts.and_then(|f| f.bag(bean))
    }
    /// Arm locally against the supplied real history authority, or the
    /// write-behind route's.
    pub fn recipe_arm_local_json(&mut self, request: &str) -> Result<String, String> {
        let r: ArmRequest = parse(request)?;
        let authority = self.recipe_cut_authority(r.facts.as_ref())?;
        let recipe = RecipeDoc::from_value(r.recipe).map_err(|e| e.to_string())?;
        let change = self.recipe_attributed_arm_with_profiles(
            recipe,
            r.arm,
            r.shot_profiles,
            &r.validation,
            &authority,
            r.at,
        )?;
        encode(&self.recipe_emit(change, r.facts.as_ref())?)
    }
    /// [`Self::recipe_arm_local_json`] with an expected refusal (a flow on
    /// the DE1, a recipe already running, saves that keep failing:
    /// [`Self::recipe_arm_refusal`]) as an ordinary result,
    /// `{"refused": message}`; any other error stays one.
    pub fn recipe_arm_local_outcome_json(&mut self, request: &str) -> Result<String, String> {
        if let Some(refusal) = self.recipe_arm_refusal() {
            return encode(&json!({ "refused": refusal }));
        }
        self.recipe_arm_local_json(request)
    }
    /// Arm from MQTT, Home Assistant or the widget: arm-only (§3.8). An
    /// expected refusal ([`Self::recipe_headless_refusal`]) is an ordinary
    /// result, `{"refused": message}`, as in
    /// [`Self::recipe_arm_local_outcome_json`].
    pub fn recipe_arm_headless_json(&mut self, request: &str) -> Result<String, String> {
        let r: HeadlessArmRequest = parse(request)?;
        let authority = self.recipe_cut_authority(r.facts.as_ref())?;
        let recipe = RecipeDoc::from_value(r.recipe).map_err(|e| e.to_string())?;
        if let Some(refusal) = self.recipe_headless_refusal(r.source, &recipe.id) {
            return encode(&json!({ "refused": refusal }));
        }
        let change = self.recipe_arm_headless(
            super::HeadlessArm {
                source: r.source,
                recipe,
                plan: r.arm,
                shot_profiles: r.shot_profiles,
            },
            &r.validation,
            &authority,
            r.at,
        )?;
        encode(&self.recipe_emit(change, r.facts.as_ref())?)
    }
    /// Persist a discrete local checkpoint after selection/other state edits.
    pub fn recipe_checkpoint_local_json(&mut self, request: &str) -> Result<String, String> {
        let r: AtFacts = parse(request)?;
        self.recipe_cut_authority(r.facts.as_ref())?;
        let change = self.recipe_local_checkpoint(r.at)?;
        encode(&self.recipe_emit(change, r.facts.as_ref())?)
    }
    /// Checked restore of the exact durable local checkpoint only, on the
    /// route that numbers at delivery. The write-behind route resumes as it
    /// opens ([`Self::recipe_open_route`]).
    pub fn recipe_resume_local_json(&mut self, request: &str) -> Result<String, String> {
        let r: ResumeRequest = parse(request)?;
        r.facts.validate()?;
        if self.recipe_write_behind.is_some() {
            return Err("The write-behind route resumes as it opens".into());
        }
        let expected = r
            .facts
            .expected
            .as_ref()
            .ok_or("Missing restore predecessor")?;
        let change = self.recipe_resume_local(&r.checkpoint, expected, r.at)?;
        encode(
            &change
                .map(|c| session_capture(c, None, &r.facts))
                .transpose()?,
        )
    }
    /// The sealed head as its durable inbox entry, without taking it: the
    /// shell stores this exactly, then calls [`Self::recipe_ack_entry_json`].
    /// A physical head needs its own completion's context; a session head
    /// none. `None` while no sealed head matches.
    ///
    /// # Errors
    /// Not a local capture, or an invalid context.
    pub fn recipe_head_entry_json(
        &self,
        capture_id: Option<u32>,
        ctx: Option<&str>,
    ) -> Result<Option<String>, String> {
        if !self.recipe_local_capture_active() {
            return Err("Not a local capture".into());
        }
        let ctx: Option<ShotCaptureContext> = ctx.map(parse).transpose()?;
        self.recipe_head_entry(capture_id, ctx.as_ref())
            .map(|entry| encode(&entry))
            .transpose()
    }
    /// [`Self::recipe_head_companion`] as entry JSON, or `None`.
    ///
    /// # Errors
    /// Not a local capture.
    pub fn recipe_head_companion_json(&self) -> Result<Option<String>, String> {
        if !self.recipe_local_capture_active() {
            return Err("Not a local capture".into());
        }
        self.recipe_head_companion().map(|e| encode(&e)).transpose()
    }
    /// Release the head and its companion, stored durably together.
    ///
    /// # Errors
    /// Not a local capture, or not exactly the head and its companion.
    pub fn recipe_ack_pair_json(
        &mut self,
        entry_json: &str,
        companion_json: &str,
    ) -> Result<(), String> {
        if !self.recipe_local_capture_active() {
            return Err("Not a local capture".into());
        }
        self.recipe_ack_pair(
            &RecipeCaptureEntry::from_json(entry_json)?,
            &RecipeCaptureEntry::from_json(companion_json)?,
        )
    }
    /// Release the head the shell has stored durably as `entry_json`.
    ///
    /// # Errors
    /// Not a local capture, or not exactly the current head's entry.
    pub fn recipe_ack_entry_json(&mut self, entry_json: &str) -> Result<(), String> {
        if !self.recipe_local_capture_active() {
            return Err("Not a local capture".into());
        }
        self.recipe_ack_entry(&RecipeCaptureEntry::from_json(entry_json)?)
    }
    /// Drain the real typed head, holding the original captured shot in Rust.
    /// The head must be the attributed shot of completion `capture_id`.
    pub fn recipe_take_shot_json(
        &mut self,
        capture_id: u32,
        ctx: &str,
    ) -> Result<Option<RecipeShotHandoff>, String> {
        if !self.recipe_attributed_active() {
            return Err("Not a local attributed capture".into());
        }
        let ctx: ShotCaptureContext = parse(ctx)?;
        if self.recipe_pending_kind().as_deref() != Some("shot")
            || self.recipe_pending_capture() != Some(capture_id)
        {
            return Err("The recipe head is not that completion's shot".into());
        }
        let Some(entry) = self.recipe_head_entry(Some(capture_id), Some(&ctx)) else {
            return Ok(None);
        };
        self.recipe_ack_entry(&entry)?;
        match entry {
            RecipeCaptureEntry::Shot {
                capture, revision, ..
            } => Ok(Some(RecipeShotHandoff {
                capture: *capture,
                prepared: None,
                revision,
            })),
            _ => Ok(None),
        }
    }
    /// The unowned head of completion `capture_id`, as the ordinary
    /// `StoredShot` JSON for the shell's ordinary row path.
    pub fn recipe_take_unowned_json(
        &mut self,
        capture_id: u32,
        ctx: &str,
    ) -> Result<Option<String>, String> {
        if !self.recipe_local_capture_active() {
            return Err("Not a local capture".into());
        }
        let ctx: ShotCaptureContext = parse(ctx)?;
        if self.recipe_pending_kind().as_deref() != Some("unowned")
            || self.recipe_pending_capture() != Some(capture_id)
        {
            return Err("The recipe head is not that completion's unowned shot".into());
        }
        self.take_recipe_unowned_shot(capture_id, ctx)
            .map(|shot| encode(&shot))
            .transpose()
    }
    /// The rowless typed head shares the FIFO with physical shot captures.
    pub fn recipe_take_session_json(&mut self, facts_json: &str) -> Result<String, String> {
        let facts: LocalFacts = parse(facts_json)?;
        facts.validate()?;
        if !self.recipe_attributed_active() {
            return Err("Not a local attributed capture".into());
        }
        let Some(entry @ RecipeCaptureEntry::Session { .. }) = self.recipe_head_entry(None, None)
        else {
            return encode(&None::<RecipeCaptureCommit>);
        };
        let RecipeCaptureEntry::Session {
            change, revision, ..
        } = &entry
        else {
            unreachable!("matched above")
        };
        // Built before the entry leaves the queue: a capture that can't be
        // built (facts on a numbered entry) must not cost the entry.
        let capture = session_capture((**change).clone(), revision.as_ref(), &facts)?;
        self.recipe_ack_entry(&entry)?;
        encode(&capture)
    }
    /// Hand input to the current actual runner. Select the *frozen* cup bag
    /// from the current local library cut, never the next selected bag.
    pub fn recipe_hand_input_json(&mut self, request: &str) -> Result<String, String> {
        self.recipe_hand_input_wire(request).map_err(String::from)
    }
    /// [`Self::recipe_hand_input_json`] with an expected refusal as an
    /// ordinary result, `{"refused": message}`; any other error stays one.
    pub fn recipe_hand_input_outcome_json(&mut self, request: &str) -> Result<String, String> {
        refusal_as_result(self.recipe_hand_input_wire(request))
    }
    fn recipe_hand_input_wire(&mut self, request: &str) -> Result<String, RecipeActionError> {
        let r: HandRequest = parse(request)?;
        self.recipe_cut_authority(r.facts.as_ref())?;
        let facts = r.facts.as_ref();
        Self::recipe_cut_evidence(facts, r.group_evidence.as_ref(), None)?;
        if let Some(picked) = r.picked {
            self.recipe_follow_start(picked);
        }
        let change = self.recipe_live_hand_input_with_evidence(
            r.input.into(),
            r.at,
            self.recipe_brew_bag(facts),
            r.group_evidence.as_ref(),
        )?;
        self.recipe_transition_json(change, facts)
            .map_err(RecipeActionError::Failed)
    }
    /// Actual navigation/recovery action on the runner, including machine
    /// steps. No synthetic flow start or physical command is sent.
    pub fn recipe_runner_action_json(&mut self, request: &str) -> Result<String, String> {
        let r: RunnerActionRequest = parse(request)?;
        self.recipe_cut_authority(r.facts.as_ref())?;
        let facts = r.facts.as_ref();
        Self::recipe_cut_evidence(facts, r.group_evidence.as_ref(), Some(&r.action.run_id))?;
        let change = self.recipe_live_runner_action(
            r.action,
            r.at,
            self.recipe_brew_bag(facts),
            r.group_evidence.as_ref(),
        )?;
        self.recipe_transition_json(change, facts)
    }
    /// A run action from this app's UI, Start included (§3.7, §3.10): the
    /// origin is always a local tap; a relayed one never comes through a
    /// shell.
    pub fn recipe_action_json(&mut self, request: &str) -> Result<String, String> {
        self.recipe_action_wire(request).map_err(String::from)
    }
    /// [`Self::recipe_action_json`] with an expected refusal as an ordinary
    /// result, `{"refused": message}`; any other error stays one.
    pub fn recipe_action_outcome_json(&mut self, request: &str) -> Result<String, String> {
        refusal_as_result(self.recipe_action_wire(request))
    }
    fn recipe_action_wire(&mut self, request: &str) -> Result<String, RecipeActionError> {
        let r: RunnerActionRequest = parse(request)?;
        self.recipe_cut_authority(r.facts.as_ref())?;
        let facts = r.facts.as_ref();
        Self::recipe_cut_evidence(facts, r.group_evidence.as_ref(), Some(&r.action.run_id))?;
        if let Some(picked) = r.picked {
            self.recipe_follow_start(picked);
        }
        let change = self.recipe_action(
            r.action,
            &super::ActionOrigin::LocalTap,
            r.at,
            self.recipe_brew_bag(facts),
            r.group_evidence.as_ref(),
        )?;
        self.recipe_transition_json(change, facts)
            .map_err(RecipeActionError::Failed)
    }
    /// Start on a machine step from this app's UI, with no history facts
    /// (X62, `{at, action}`). The answer is [`Self::recipe_action_outcome_json`]'s
    /// for the same Start: a Start moves no checkpoint and debits nothing, so
    /// it needn't wait for the shell's history cut. On the old route it is
    /// refused ([`super::STILL_SAVING`]) while a finished shot is still
    /// queued for the shell ([`Self::recipe_pending_kind`]).
    ///
    /// # Errors
    /// Any action but `startMachine`, or a failed change.
    pub fn recipe_start_machine_outcome_json(&mut self, request: &str) -> Result<String, String> {
        refusal_as_result(self.recipe_start_machine_wire(request))
    }
    fn recipe_start_machine_wire(&mut self, request: &str) -> Result<String, RecipeActionError> {
        let r: StartMachineRequest = parse(request)?;
        if r.action.action != RunActionKind::StartMachine {
            return Err("Not a Start on a machine step".into());
        }
        // The old route: a completion the shell hasn't stored yet (on its
        // way, or its intake failed) isn't kept, so nothing starts.
        if self.recipe_write_behind.is_none() {
            self.recipe_nothing_waiting()?;
        }
        if let Some(picked) = r.picked {
            self.recipe_follow_start(picked);
        }
        start_json(self.recipe_action(
            r.action,
            &super::ActionOrigin::LocalTap,
            r.at,
            None,
            None,
        )?)
    }
    /// A remote's `recipeStep`, `endRecipe` or `setSteamStep` on this hub
    /// ([`Self::hub_apply_relay_command`]) over JSON: the frame's method and
    /// args with this cut's facts in (none on the write-behind route), the
    /// transition out as for a tap here, or `{"refused": message}` for the
    /// remote's user.
    ///
    /// # Errors
    /// The message of a failed change; the shell halts recipe input on it.
    pub fn hub_apply_relay_command_json(&mut self, request: &str) -> Result<String, String> {
        refusal_as_result(self.hub_apply_relay_command_wire(request))
    }
    fn hub_apply_relay_command_wire(&mut self, request: &str) -> Result<String, RecipeActionError> {
        let r: RelayedRequest = parse(request)?;
        self.recipe_cut_authority(r.facts.as_ref())?;
        let facts = r.facts.as_ref();
        // That the evidence is the current run's comes after the tap's own
        // run check: a stale tap is a refusal, not a broken cut.
        Self::recipe_cut_evidence(facts, r.group_evidence.as_ref(), None)?;
        if let Some(picked) = r.picked {
            self.recipe_follow_start(picked);
        }
        let change = self.hub_apply_relay_command(
            &r.method,
            &r.args,
            r.at,
            self.recipe_brew_bag(facts),
            r.group_evidence.as_ref(),
        )?;
        self.recipe_transition_json(change, facts)
            .map_err(RecipeActionError::Failed)
    }
    /// Exact active detach; never an independent row edit. On the
    /// write-behind route it goes only when nothing waits to be saved, and
    /// its capture takes the next number (X66).
    pub fn recipe_detach_local_outcome_json(&mut self, request: &str) -> Result<String, String> {
        refusal_as_result(self.recipe_detach_wire(request))
    }
    fn recipe_detach_wire(&mut self, request: &str) -> Result<String, RecipeActionError> {
        let r: DetachRequest = parse(request)?;
        self.recipe_cut_authority(r.facts.as_ref())?;
        let change = self.recipe_detach_active_shot(&r.action, &r.shot_id, r.at.mono_ms)?;
        Ok(encode(&self.recipe_capture_now(change, r.facts.as_ref())?)?)
    }
    /// Only after the original ground receipt and its library marker have
    /// been durably acknowledged. A stale Undo keeps the ordinary raw row,
    /// never an old recipe checkpoint or a second ground effect. On the
    /// write-behind route it goes only when nothing waits to be saved, its
    /// facts are the library's alone, and its capture takes the next number
    /// (X66).
    pub fn recipe_keep_discard_json(
        &mut self,
        handle: &mut RecipeShotHandoff,
        request: &str,
    ) -> Result<String, String> {
        let r: KeepRequest = parse(request)?;
        let facts = r.facts.unwrap_or_default();
        facts.validate()?;
        let authority = match (&self.recipe_write_behind, &facts.authority) {
            (Some(route), None) => route.authority.clone(),
            (None, Some(authority)) => authority.clone(),
            _ => return Err("History facts don't fit this route".into()),
        };
        if handle.prepared.as_ref() != Some(&r.proof)
            || r.proof.stamp.authority != authority
            || !handle.capture.was_discarded
        {
            return Err("Discard's original ground receipt changed".into());
        }
        let mut shot = handle.capture.clone();
        let output = self.recipe_shot_kept(&mut shot, r.at.mono_ms)?;
        let result = if shot.shot.run.is_none() {
            json!({"capture":null,"ordinaryRowJson":shot.shot.to_json().map_err(|e| e.to_string())?,"output":output})
        } else {
            let run_id = shot
                .shot
                .run
                .as_ref()
                .map(|r| r.run_id.clone())
                .unwrap_or_default();
            let revision = self.recipe_number_next(&run_id);
            json!({"capture":physical_capture(&mut shot, revision.as_ref(), &facts, Some(r.proof))?,"ordinaryRowJson":null,"output":output})
        };
        handle.capture = shot;
        handle.prepared = None; // the original discard can never be kept twice
        encode(&result)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct OpenRouteRequest {
    authority: CaptureAuthority,
    checkpoint: Option<CaptureCheckpoint>,
    at: RunNow,
}
