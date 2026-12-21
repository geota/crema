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

/// Facts from the current writable authority and one local library cut.
/// The authoritative predecessor is supplied, never guessed by the core.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct LocalFacts {
    authority: CaptureAuthority,
    expected: Option<CaptureRevision>,
    marker: Option<RecipeCaptureEffectMarker>,
    bags: Vec<BrewDebitBag>,
    fallback_dose_g: Option<f32>,
}
impl LocalFacts {
    fn validate(&self) -> Result<(), String> {
        if self.authority.epoch.trim().is_empty()
            || self.expected.as_ref().is_some_and(|s| {
                s.authority != self.authority
                    || s.revision == 0
                    || s.lineage.trim().is_empty()
                    || s.revision == u64::MAX
            })
            || self
                .marker
                .as_ref()
                .is_some_and(|m| m.stamp.authority != self.authority)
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
    fn checkpoint(
        &self,
        run_id: &str,
        open_run: Option<OpenRunProjection>,
        session_json: String,
    ) -> CaptureCheckpoint {
        CaptureCheckpoint {
            stamp: CaptureRevision {
                authority: self.authority.clone(),
                lineage: self
                    .expected
                    .as_ref()
                    .map_or_else(|| run_id.to_owned(), |s| s.lineage.clone()),
                revision: self.expected.as_ref().map_or(1, |s| s.revision + 1),
            },
            open_run,
            session_json,
        }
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
    change: RecipeSessionChange,
    facts: &LocalFacts,
) -> Result<RecipeCaptureCommit, String> {
    Ok(RecipeCaptureCommit {
        expected: facts.expected.clone(),
        checkpoint: facts.checkpoint(&change.run_id, change.open_run, change.session_json),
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
    })
}

// Return runner cues/samples and the ordinary core output, not another
// runner or legacy BrewSessionCompleted (which would log a second row).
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

fn transition_json(change: RecipeHandChange, facts: &LocalFacts) -> Result<String, String> {
    match change {
        RecipeHandChange::Observed(events) => encode(
            &json!({"capture":null,"output":CoreOutput::default(),"events":hand_events(&events)}),
        ),
        RecipeHandChange::Machine(output) => {
            encode(&json!({"capture":null,"output":output,"events":[]}))
        }
        RecipeHandChange::Checkpoint { change, output } => {
            let events = hand_events(&change.events);
            encode(
                &json!({"capture":session_capture(*change, facts)?,"output":output,"events":events}),
            )
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AtFacts {
    facts: LocalFacts,
    at: RunNow,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ArmRequest {
    facts: LocalFacts,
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
    facts: LocalFacts,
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
    facts: LocalFacts,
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
    facts: LocalFacts,
    at: RunNow,
    input: HandInput,
    #[serde(default)]
    group_evidence: Option<RecipeCaptureGroupEvidence>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RunnerActionRequest {
    facts: LocalFacts,
    at: RunNow,
    action: RunAction,
    group_evidence: Option<RecipeCaptureGroupEvidence>,
}
/// A remote's `control` frame on the hub, as it came.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RelayedRequest {
    facts: LocalFacts,
    at: RunNow,
    method: String,
    args: String,
    group_evidence: Option<RecipeCaptureGroupEvidence>,
}
/// Start on a machine step, with no history facts (X62): it changes no
/// checkpoint and debits nothing, so the shell needn't take its history cut.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StartMachineRequest {
    at: RunNow,
    action: RunAction,
}
/// A remote's Start on a machine step, as the `control` frame came (X62).
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RelayedStartRequest {
    at: RunNow,
    method: String,
    args: String,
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
    facts: LocalFacts,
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
            RecipeCaptureEntry::Shot { capture, .. } => Ok(Self {
                capture: *capture,
                prepared: None,
            }),
            _ => Err("Not an attributed shot entry".into()),
        }
    }
    #[cfg(test)]
    pub(crate) fn from_capture(capture: RecipeCapturedShot) -> Self {
        Self {
            capture,
            prepared: None,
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
        let capture = physical_capture(&mut candidate, &facts, None)?;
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
        RecipeCaptureEntry::Session { change, .. } => encode(&session_capture(*change, &facts)?),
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
    Ok(RecipeCaptureCommit {
        expected: facts.expected.clone(),
        checkpoint: facts.checkpoint(&run_id, shot.open_run.clone(), shot.session_json.clone()),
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
            PendingRecipeHandoff::Session(c, _) if !c.session_json.is_empty() => {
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
    /// Whether the local runner owns recipe capture; legacy shells stay off.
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
        if std::mem::take(&mut self.user_session.recipe_attribution) {
            self.set_recipe_run(None);
            self.user_session.recipe_reading_seq = None;
            self.user_session.recipe_brew_selections = None;
        }
        self.user_session.recipe_last_run = None;
        self.user_session.recipe_relayed_run = None;
        dropped
    }
    /// Arm locally against the supplied real history authority.
    pub fn recipe_arm_local_json(&mut self, request: &str) -> Result<String, String> {
        let r: ArmRequest = parse(request)?;
        r.facts.validate()?;
        let recipe = RecipeDoc::from_value(r.recipe).map_err(|e| e.to_string())?;
        let change = self.recipe_attributed_arm_with_profiles(
            recipe,
            r.arm,
            r.shot_profiles,
            &r.validation,
            &r.facts.authority,
            r.at,
        )?;
        encode(&session_capture(change, &r.facts)?)
    }
    /// [`Self::recipe_arm_local_json`] with an expected refusal (a flow on
    /// the DE1, a recipe already running: [`Self::recipe_arm_refusal`]) as
    /// an ordinary result, `{"refused": message}`; any other error stays one.
    pub fn recipe_arm_local_outcome_json(&mut self, request: &str) -> Result<String, String> {
        if let Some(refusal) = self.recipe_arm_refusal() {
            return encode(&json!({ "refused": refusal }));
        }
        self.recipe_arm_local_json(request)
    }
    /// Arm from MQTT, Home Assistant or the widget: arm-only (§3.8).
    pub fn recipe_arm_headless_json(&mut self, request: &str) -> Result<String, String> {
        let r: HeadlessArmRequest = parse(request)?;
        r.facts.validate()?;
        let recipe = RecipeDoc::from_value(r.recipe).map_err(|e| e.to_string())?;
        let change = self.recipe_arm_headless(
            super::HeadlessArm {
                source: r.source,
                recipe,
                plan: r.arm,
                shot_profiles: r.shot_profiles,
            },
            &r.validation,
            &r.facts.authority,
            r.at,
        )?;
        encode(&session_capture(change, &r.facts)?)
    }
    /// Persist a discrete local checkpoint after selection/other state edits.
    pub fn recipe_checkpoint_local_json(&self, request: &str) -> Result<String, String> {
        let r: AtFacts = parse(request)?;
        r.facts.validate()?;
        encode(&session_capture(
            self.recipe_local_checkpoint(r.at)?,
            &r.facts,
        )?)
    }
    /// Checked restore of the exact durable local checkpoint only.
    pub fn recipe_resume_local_json(&mut self, request: &str) -> Result<String, String> {
        let r: ResumeRequest = parse(request)?;
        r.facts.validate()?;
        let expected = r
            .facts
            .expected
            .as_ref()
            .ok_or("Missing restore predecessor")?;
        let change = self.recipe_resume_local(&r.checkpoint, expected, r.at)?;
        encode(&change.map(|c| session_capture(c, &r.facts)).transpose()?)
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
        Ok(self
            .take_recipe_captured_shot(ctx)
            .map(|capture| RecipeShotHandoff {
                capture,
                prepared: None,
            }))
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
        encode(
            &self
                .take_recipe_session_change()
                .map(|c| session_capture(c, &facts))
                .transpose()?,
        )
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
        r.facts.validate()?;
        if r.group_evidence
            .as_ref()
            .is_some_and(|g| r.facts.expected.as_ref() != Some(&g.stamp))
        {
            return Err("Linked group evidence changed".into());
        }
        let bean = self
            .user_session
            .recipe_brew_selections
            .as_ref()
            .and_then(|s| s.bean.as_ref())
            .and_then(|b| b.bean_id.as_deref());
        let bag = r.facts.bag(bean);
        transition_json(
            self.recipe_live_hand_input_with_evidence(
                r.input.into(),
                r.at,
                bag,
                r.group_evidence.as_ref(),
            )?,
            &r.facts,
        )
        .map_err(RecipeActionError::Failed)
    }
    /// Actual navigation/recovery action on the runner, including machine
    /// steps. No synthetic flow start or physical command is sent.
    pub fn recipe_runner_action_json(&mut self, request: &str) -> Result<String, String> {
        let r: RunnerActionRequest = parse(request)?;
        r.facts.validate()?;
        if r.group_evidence.as_ref().is_some_and(|g| {
            r.facts.expected.as_ref() != Some(&g.stamp) || g.run_id != r.action.run_id
        }) {
            return Err("Linked group evidence changed".into());
        }
        let bean = self
            .user_session
            .recipe_brew_selections
            .as_ref()
            .and_then(|s| s.bean.as_ref())
            .and_then(|b| b.bean_id.as_deref());
        let bag = r.facts.bag(bean);
        transition_json(
            self.recipe_live_runner_action(r.action, r.at, bag, r.group_evidence.as_ref())?,
            &r.facts,
        )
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
        r.facts.validate()?;
        if r.group_evidence.as_ref().is_some_and(|g| {
            r.facts.expected.as_ref() != Some(&g.stamp) || g.run_id != r.action.run_id
        }) {
            return Err("Linked group evidence changed".into());
        }
        let bean = self
            .user_session
            .recipe_brew_selections
            .as_ref()
            .and_then(|s| s.bean.as_ref())
            .and_then(|b| b.bean_id.as_deref());
        let bag = r.facts.bag(bean);
        transition_json(
            self.recipe_action(
                r.action,
                &super::ActionOrigin::LocalTap,
                r.at,
                bag,
                r.group_evidence.as_ref(),
            )?,
            &r.facts,
        )
        .map_err(RecipeActionError::Failed)
    }
    /// A Start waits for no save, but not for a completion the shell hasn't
    /// stored yet (on its way to the inbox, or its intake failed): that shot
    /// isn't kept, so nothing starts.
    fn recipe_start_after_saved(&self) -> Result<(), RecipeActionError> {
        if self.recipe_pending_kind().is_some() {
            return Err(RecipeActionError::refused(super::STILL_SAVING));
        }
        Ok(())
    }
    /// Start on a machine step from this app's UI, with no history facts
    /// (X62, `{at, action}`). The answer is [`Self::recipe_action_outcome_json`]'s
    /// for the same Start: a Start moves no checkpoint and debits nothing, so
    /// it needn't wait for the shell's history cut. While a finished shot
    /// is still queued for the shell ([`Self::recipe_pending_kind`]) it is
    /// refused with [`super::STILL_SAVING`].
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
        self.recipe_start_after_saved()?;
        start_json(self.recipe_action(
            r.action,
            &super::ActionOrigin::LocalTap,
            r.at,
            None,
            None,
        )?)
    }
    /// A remote's Start on a machine step (`recipeStep …,startMachine,…`),
    /// with no history facts (X62, `{at, method, args}`): the answer is
    /// [`Self::hub_apply_relay_command_json`]'s for the same frame.
    ///
    /// # Errors
    /// Any other frame (the shell sends those with its cut), or a failed
    /// change.
    pub fn hub_relay_start_machine_outcome_json(
        &mut self,
        request: &str,
    ) -> Result<String, String> {
        refusal_as_result(self.hub_relay_start_machine_wire(request))
    }
    fn hub_relay_start_machine_wire(&mut self, request: &str) -> Result<String, RecipeActionError> {
        let r: RelayedStartRequest = parse(request)?;
        if !super::relayed::is_relayed_start_machine(&r.method, &r.args) {
            return Err("Not a remote's Start on a machine step".into());
        }
        self.recipe_start_after_saved()?;
        start_json(self.hub_apply_relay_command(&r.method, &r.args, r.at, None, None)?)
    }
    /// A remote's `recipeStep` or `endRecipe` on this hub
    /// ([`Self::hub_apply_relay_command`]) over JSON: the frame's method and
    /// args with this cut's facts in, the transition out as for a tap here,
    /// or `{"refused": message}` for the remote's user.
    ///
    /// # Errors
    /// The message of a failed change; the shell halts recipe input on it.
    pub fn hub_apply_relay_command_json(&mut self, request: &str) -> Result<String, String> {
        refusal_as_result(self.hub_apply_relay_command_wire(request))
    }
    fn hub_apply_relay_command_wire(&mut self, request: &str) -> Result<String, RecipeActionError> {
        let r: RelayedRequest = parse(request)?;
        r.facts.validate()?;
        // That the evidence is the current run's comes after the tap's own
        // run check: a stale tap is a refusal, not a broken cut.
        if r.group_evidence
            .as_ref()
            .is_some_and(|g| r.facts.expected.as_ref() != Some(&g.stamp))
        {
            return Err("Linked group evidence changed".into());
        }
        let bean = self
            .user_session
            .recipe_brew_selections
            .as_ref()
            .and_then(|s| s.bean.as_ref())
            .and_then(|b| b.bean_id.as_deref());
        let bag = r.facts.bag(bean);
        transition_json(
            self.hub_apply_relay_command(&r.method, &r.args, r.at, bag, r.group_evidence.as_ref())?,
            &r.facts,
        )
        .map_err(RecipeActionError::Failed)
    }
    /// Exact active detach; never an independent row edit.
    pub fn recipe_detach_local_outcome_json(&mut self, request: &str) -> Result<String, String> {
        refusal_as_result(self.recipe_detach_wire(request))
    }
    fn recipe_detach_wire(&mut self, request: &str) -> Result<String, RecipeActionError> {
        let r: DetachRequest = parse(request)?;
        r.facts.validate()?;
        let change = self.recipe_detach_active_shot(&r.action, &r.shot_id, r.at.mono_ms)?;
        Ok(encode(&session_capture(change, &r.facts)?)?)
    }
    /// Only after the original ground receipt and its library marker have
    /// been durably acknowledged. A stale Undo keeps the ordinary raw row,
    /// never an old recipe checkpoint or a second ground effect.
    pub fn recipe_keep_discard_json(
        &mut self,
        handle: &mut RecipeShotHandoff,
        request: &str,
    ) -> Result<String, String> {
        let r: KeepRequest = parse(request)?;
        r.facts.validate()?;
        if handle.prepared.as_ref() != Some(&r.proof)
            || r.proof.stamp.authority != r.facts.authority
            || !handle.capture.was_discarded
        {
            return Err("Discard's original ground receipt changed".into());
        }
        let mut shot = handle.capture.clone();
        let output = self.recipe_shot_kept(&mut shot, r.at.mono_ms)?;
        let result = if shot.shot.run.is_none() {
            json!({"capture":null,"ordinaryRowJson":shot.shot.to_json().map_err(|e| e.to_string())?,"output":output})
        } else {
            json!({"capture":physical_capture(&mut shot, &r.facts, Some(r.proof))?,"ordinaryRowJson":null,"output":output})
        };
        handle.capture = shot;
        handle.prepared = None; // the original discard can never be kept twice
        encode(&result)
    }
}
