//! Recipes between a hub and its remotes (recipes-unified §7.1): what the
//! hub's config snapshot carries, how a remote reads it, and which recipes a
//! remote may pick.
//!
//! A paired remote is a remote control of the hub (O1): it lists the hub's
//! recipes that need the DE1, shows the hub's run, and picks by id. It runs
//! no recipe of its own.
//!
//! - **The hub** builds [`RecipeRelayFields`] (`CremaCore::recipe_relay_fields`).
//!   The run goes out as [`relayed_run_view`]: only what changes on a discrete
//!   transition, so a running timer or a pour never makes a new snapshot.
//! - **A remote** reads the fields with [`recipe_relay_read`], never with its
//!   own decoder: a step kind, role or phase from a newer hub costs that
//!   value, not the run or the snapshot (Ext F6).
//! - **A pick** (`setActiveRecipe <id>`) is checked against the hub's library
//!   ([`recipe_relay_refusal`]), then goes through the pick gate
//!   ([`crate::pick_verdict`]).
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use typeshare::typeshare;

use crate::brew_selection::RecipeSummary;
use crate::container::DeviceRole;
use crate::recipe::{RecipeDoc, RecipeEntry, StepGroup};
use crate::recipe_lists::RECIPE_MENU_MAX;
use crate::recipe_pick::{PickLock, PickLockReason, RunEffect};
use crate::recipe_rules::{EndRule, StepEnd};
use crate::recipe_view::{
    ClockCounts, RecipePage, RecipeRunView, RunClock, RunPhase, StepActions, StepClock, StepStatus,
    StepView, UNKNOWN_GLYPH, recipe_needs,
};
use crate::water_pour::{WaterPourSource, WaterPourView};

/// Anchors closer than this are the same one: the hub reads its monotonic and
/// wall clocks one after the other on every tick, so they jitter.
const ANCHOR_SLACK_MS: u64 = 1_000;

/// The most the recipe fields may take of a snapshot's message
/// ([`RecipeRelayFields::fitted`]): a quarter of the relay's 1 MiB cap, over
/// which the hub couldn't send the snapshot at all. A drink of 20 steps and
/// its last run take about 40 KB.
pub const RECIPE_FIELDS_MAX_BYTES: usize = 256 * 1024;

/// What a text is cut to once the fields are over the limit, in characters.
const CUT_TEXT_CHARS: usize = 300;

/// The last moment a date can name (JavaScript's `Date`): an end past it
/// isn't a time.
const MAX_ENDED_AT_MS: u64 = 8_640_000_000_000_000;

/// The hub's last closed run.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecipeLastRun {
    /// `run:<uuid-v7>`.
    pub id: String,
    /// Its view as it closed: phase `Done`, or `Ended` for a partial run.
    pub view: RecipeRunView,
    /// When it closed, the hub's wall-clock ms: a relayed clock that stands
    /// still has no anchor. `None` from a hub before it, or one that doesn't
    /// know the time or sends none a date can name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[typeshare(serialized_as = "Option<I64>")]
    pub ended_at_ms: Option<u64>,
}

/// The armed recipe as Brew's Save button needs it: what a
/// [`crate::QuickSaveRecipe`] says, without the recipe.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecipeSaveTarget {
    /// The recipe's name.
    pub name: String,
    /// Save would change it.
    pub changed: bool,
    /// It is a built-in: Save makes a copy.
    #[serde(default)]
    pub copy: bool,
    /// [`crate::QuickSaveRecipe::recipe_only`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recipe_only: Option<bool>,
}

/// The recipe fields of the hub's config snapshot. The hub embeds them as
/// they are, under these names.
///
/// The profile a Shot step would run isn't among them, and the snapshot's
/// active profile can be another: a remote's ready card draws no curve.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecipeRelayFields {
    /// The hub's pinned and recent recipes that need the DE1, at most
    /// [`RECIPE_MENU_MAX`]. `None` = a hub from before relayed recipes: it
    /// doesn't know `setActiveRecipe` either, so a remote offers none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recipe_menu: Option<Vec<RecipeSummary>>,
    /// The hub's run, armed or in progress.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recipe_run: Option<RecipeRunView>,
    /// The last run that closed, kept until the next one closes, so a remote
    /// that was away still gets it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_run: Option<RecipeLastRun>,
    /// Why the hub refuses every pick now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pick_lock: Option<PickLock>,
    /// The recipe Brew's Save on the hub writes to now (#1390); `None` =
    /// Save is the profile's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recipe_save: Option<RecipeSaveTarget>,
    /// The hot water pouring on the hub, a recipe's or not. Its amount moves
    /// about once a second. `None` = none pours, or an older hub.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub water_pour: Option<WaterPourView>,
}

impl RecipeRelayFields {
    /// The fields in at most `max` bytes of the snapshot's message, so that a
    /// recipe with very long texts or very many steps (neither has a limit)
    /// never keeps the rest of the snapshot from a remote.
    ///
    /// What goes, in order, until they fit: the last run, the run's long
    /// texts, the menu's, the run, and the menu's last rows. The lock stays.
    #[must_use]
    pub fn fitted(mut self, max: usize) -> Self {
        let fits = |f: &Self| f.message_bytes() <= max;
        if fits(&self) {
            return self;
        }
        if let Some(save) = &mut self.recipe_save {
            cut(&mut save.name);
        }
        self.last_run = None;
        if fits(&self) {
            return self;
        }
        if let Some(run) = &mut self.recipe_run {
            cut_run_texts(run);
        }
        if fits(&self) {
            return self;
        }
        for row in self.recipe_menu.iter_mut().flatten() {
            cut(&mut row.name);
            row.chain.clear();
        }
        if fits(&self) {
            return self;
        }
        self.recipe_run = None;
        while !fits(&self) && self.recipe_menu.as_mut().is_some_and(|m| m.pop().is_some()) {}
        self
    }

    /// Their size in the message: the snapshot is JSON in a JSON string, so
    /// its quotes and backslashes count twice.
    fn message_bytes(&self) -> usize {
        serde_json::to_string(self)
            .and_then(|json| serde_json::to_string(&json))
            .map_or(usize::MAX, |text| text.len())
    }
}

fn cut(text: &mut String) {
    if let Some((at, _)) = text.char_indices().nth(CUT_TEXT_CHARS) {
        text.truncate(at);
        text.push('\u{2026}');
    }
}

fn cut_run_texts(run: &mut RecipeRunView) {
    cut(&mut run.recipe_name);
    for step in &mut run.steps {
        cut(&mut step.label);
        for text in [
            &mut step.prep,
            &mut step.body,
            &mut step.primary,
            &mut step.secondary,
            &mut step.refusal_note,
            &mut step.note,
        ] {
            text.iter_mut().for_each(cut);
        }
        step.issues.iter_mut().for_each(|i| cut(&mut i.text));
    }
    if let Some(done) = &mut run.done {
        done.lines.iter_mut().for_each(cut);
    }
}

/// What the hub answers a remote's recipe pick.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "content", rename_all = "camelCase")]
pub enum RelayRecipePick {
    /// Nothing changed; `message` is for the remote's user.
    Refused { message: String },
    /// The hub picks it, as its own picker would.
    Allowed {
        #[serde(rename = "runEffect")]
        run_effect: RunEffect,
        #[serde(rename = "offerUndo")]
        offer_undo: bool,
    },
}

/// `view` as the hub relays it: without what changes between transitions.
///
/// Progress and the hub's own wake time are left out, and every clock is
/// anchored where it reads the same for as long as it runs, so two builds
/// with no transition between them are equal. `last` is the run as relayed
/// before: an anchor that only jittered keeps its old value.
#[must_use]
pub fn relayed_run_view(mut view: RecipeRunView, last: Option<&RecipeRunView>) -> RecipeRunView {
    let last = last.filter(|l| l.run_id == view.run_id && l.phase == view.phase);
    for step in &mut view.steps {
        step.progress = None;
    }
    view.next_wake_ms = None;
    view.clock = settled_clock(view.clock, last.map(|l| l.clock));
    let last_step = last
        .filter(|l| l.current == view.current)
        .and_then(|l| l.step_clock);
    let base = view.clock;
    view.step_clock = view
        .step_clock
        .map(|clock| settled_step_clock(clock, base, last_step));
    view
}

fn settled_clock(c: RunClock, last: Option<RunClock>) -> RunClock {
    if !c.running {
        return RunClock { at_ms: 0, ..c };
    }
    // A hub that doesn't know the wall time yet (0) has no anchor to move.
    let Some(at_ms) = c.at_ms.checked_sub(c.elapsed_ms) else {
        return c;
    };
    let new = RunClock {
        elapsed_ms: 0,
        at_ms,
        running: true,
    };
    last.filter(|l| l.running && l.elapsed_ms == 0 && l.at_ms.abs_diff(at_ms) <= ANCHOR_SLACK_MS)
        .unwrap_or(new)
}

fn settled_step_clock(c: StepClock, run: RunClock, last: Option<StepClock>) -> StepClock {
    if !c.running {
        return StepClock { at_ms: 0, ..c };
    }
    // What doesn't move while it runs: when it started (up), or ends (down).
    let fixed = |c: &StepClock| match c.counts {
        ClockCounts::Up => c.at_ms.checked_sub(c.remaining_ms),
        ClockCounts::Down => c.at_ms.checked_add(c.remaining_ms),
    };
    let Some(point) = fixed(&c) else { return c };
    let same = |l: &StepClock| {
        l.running
            && l.counts == c.counts
            && fixed(l).is_some_and(|p| p.abs_diff(point) <= ANCHOR_SLACK_MS)
    };
    if let Some(l) = last.filter(same) {
        return l;
    }
    match c.counts {
        ClockCounts::Up => StepClock {
            remaining_ms: 0,
            at_ms: point,
            ..c
        },
        // Counted from the run's own anchor, which is no later than now.
        ClockCounts::Down if run.running && run.elapsed_ms == 0 && run.at_ms <= c.at_ms => {
            StepClock {
                remaining_ms: point - run.at_ms,
                at_ms: run.at_ms,
                ..c
            }
        }
        ClockCounts::Down => c,
    }
}

/// Whether a remote lists, shows and picks this recipe (O1): one that needs
/// the DE1. The others are made where they are picked.
#[must_use]
pub fn needs_de1(doc: &RecipeDoc) -> bool {
    recipe_needs(doc).contains(&DeviceRole::De1)
}

/// Why a remote can't pick recipe `id` from the hub's `records`, or `None`:
/// it isn't there (or is deleted), it needs a newer Crema, or nothing in it
/// needs the DE1 (O1: those are made where they are picked). `hub` is the
/// hub's name, for the remote's user.
#[must_use]
pub fn recipe_relay_refusal(records: &[Value], id: &str, hub: &str) -> Option<String> {
    let entry = records
        .iter()
        .filter(|v| v.get("id").and_then(Value::as_str) == Some(id))
        .filter(|v| v.get("deletedAt").is_none_or(Value::is_null))
        .map(|v| RecipeEntry::from_value(v.clone()))
        .next();
    match entry {
        None => Some(format!("That recipe isn\u{2019}t on {hub}")),
        Some(RecipeEntry::Opaque(_)) => Some(format!("That recipe needs a newer Crema on {hub}")),
        Some(RecipeEntry::Doc(doc)) => (!needs_de1(&doc)).then(|| {
            format!("That recipe doesn\u{2019}t use the machine, so it can only be picked on {hub}")
        }),
    }
}

// ── The remote's side ──

/// The field `key` of `v`, or `None` when it is absent or this build can't
/// read it.
fn soft<T: DeserializeOwned>(v: &Value, key: &str) -> Option<T> {
    serde_json::from_value(v.get(key)?.clone()).ok()
}

fn text(v: &Value, key: &str) -> Option<String> {
    v.get(key)?.as_str().map(str::to_owned)
}

/// Read the hub's recipe fields, whatever their version.
///
/// `fields` is an object with any of the snapshot's `recipeMenu`,
/// `recipeRun`, `lastRun`, `pickLock`, `recipeSave` and `waterPour`, as
/// received. What this build can't read is dropped at the smallest level it can be: a step of an unknown kind
/// keeps its words and shows as "made on a newer Crema"; a run in an unknown
/// phase shows its steps, with nothing to do on them; a run is dropped only
/// without its recipe or its steps. A lock always stays a lock.
#[must_use]
pub fn recipe_relay_read(fields: &Value) -> RecipeRelayFields {
    RecipeRelayFields {
        recipe_menu: fields.get("recipeMenu").and_then(Value::as_array).map(|m| {
            m.iter()
                .filter_map(read_summary)
                .take(RECIPE_MENU_MAX)
                .collect()
        }),
        recipe_run: fields.get("recipeRun").and_then(read_run),
        last_run: fields.get("lastRun").and_then(|l| {
            Some(RecipeLastRun {
                id: text(l, "id")?,
                view: read_run(l.get("view")?)?,
                ended_at_ms: soft(l, "endedAtMs").filter(|ms| (1..=MAX_ENDED_AT_MS).contains(ms)),
            })
        }),
        pick_lock: fields
            .get("pickLock")
            .filter(|l| l.is_object())
            .map(read_lock),
        recipe_save: soft(fields, "recipeSave"),
        water_pour: fields
            .get("waterPour")
            .filter(|w| w.is_object())
            .map(read_water_pour),
    }
}

/// An amount from a source this build doesn't know is an estimate.
fn read_water_pour(v: &Value) -> WaterPourView {
    let added_g: Option<f32> = soft(v, "addedG");
    WaterPourView {
        target_g: soft(v, "targetG"),
        target_s: soft(v, "targetS"),
        added_g,
        source: added_g.map(|_| soft(v, "source").unwrap_or(WaterPourSource::Estimate)),
        status: soft(v, "status"),
    }
}

fn read_lock(v: &Value) -> PickLock {
    let reason = soft(v, "reason").unwrap_or(PickLockReason::Brew);
    PickLock {
        reason,
        note: text(v, "note").unwrap_or_else(|| reason.message().to_owned()),
    }
}

fn read_summary(v: &Value) -> Option<RecipeSummary> {
    if let Ok(s) = serde_json::from_value(v.clone()) {
        return Some(s);
    }
    Some(RecipeSummary {
        id: text(v, "id")?,
        name: text(v, "name")?,
        method: text(v, "method").unwrap_or_default(),
        dose_g: soft(v, "doseG").unwrap_or_default(),
        water_g: soft(v, "waterG").unwrap_or_default(),
        temp_c: soft(v, "tempC"),
        estimated: soft(v, "estimated"),
        step_count: soft(v, "stepCount").unwrap_or_default(),
        icon: soft(v, "icon"),
        chain: soft(v, "chain").unwrap_or_default(),
        needs: v
            .get("needs")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|r| serde_json::from_value(r.clone()).ok())
            .collect(),
    })
}

fn read_run(v: &Value) -> Option<RecipeRunView> {
    let mut run = read_run_fields(v)?;
    if run.phase == RunPhase::Unknown {
        // What an action would do in that phase isn't known here.
        for step in &mut run.steps {
            step.actions = StepActions::default();
        }
        run.detach_offer = None;
    }
    Some(run)
}

fn read_run_fields(v: &Value) -> Option<RecipeRunView> {
    if let Ok(view) = serde_json::from_value(v.clone()) {
        return Some(view);
    }
    Some(RecipeRunView {
        run_id: text(v, "runId"),
        recipe_id: text(v, "recipeId")?,
        recipe_name: text(v, "recipeName").unwrap_or_default(),
        phase: soft(v, "phase").unwrap_or(RunPhase::Unknown),
        page: soft(v, "page").unwrap_or(RecipePage::Espresso),
        weighs_on: soft(v, "weighsOn").unwrap_or_default(),
        scale_note: soft(v, "scaleNote"),
        brew: soft(v, "brew"),
        brew_dose: soft(v, "brewDose"),
        current: text(v, "current"),
        steps: v
            .get("steps")?
            .as_array()?
            .iter()
            .enumerate()
            .map(|(i, s)| read_step(i, s))
            .collect(),
        clock: soft(v, "clock").unwrap_or_default(),
        step_clock: soft(v, "stepClock"),
        holds: soft(v, "holds").unwrap_or_default(),
        next_wake_ms: None,
        done: soft(v, "done"),
        detach_offer: soft(v, "detachOffer"),
        starts_on_pour: soft(v, "startsOnPour").unwrap_or_default(),
        start_note: text(v, "startNote"),
        armed_by: soft(v, "armedBy"),
        flow_running: soft(v, "flowRunning").unwrap_or_default(),
        starting: soft(v, "starting"),
        shot: soft(v, "shot"),
        steam: None,
        water_follow: soft(v, "waterFollow"),
        lead: soft(v, "lead"),
        waits_for_next: soft(v, "waitsForNext").unwrap_or_default(),
    })
}

/// A step from its envelope (§3.2). One of an unknown kind shows the unknown
/// glyph: this build has no drawing for the hub's.
fn read_step(index: usize, v: &Value) -> StepView {
    if let Ok(step) = serde_json::from_value(v.clone()) {
        return step;
    }
    let kind = soft(v, "kind");
    StepView {
        id: text(v, "id").unwrap_or_default(),
        number: soft(v, "number").unwrap_or_else(|| u32::try_from(index + 1).unwrap_or(u32::MAX)),
        group: soft(v, "group").unwrap_or(StepGroup::Machine),
        glyph: kind
            .and_then(|_| text(v, "glyph"))
            .unwrap_or_else(|| UNKNOWN_GLYPH.to_owned()),
        kind,
        label: text(v, "label").unwrap_or_else(|| "Step".to_owned()),
        label_is_default: soft(v, "labelIsDefault").unwrap_or_default(),
        prep: text(v, "prep"),
        body: text(v, "body"),
        primary: text(v, "primary"),
        secondary: text(v, "secondary"),
        target: soft(v, "target"),
        ends: soft(v, "ends").unwrap_or(StepEnd {
            rule: EndRule::Tap,
            stop_pouring: None,
            expected_s: None,
            holds_for_tap: true,
        }),
        progress: None,
        status: soft(v, "status").unwrap_or(StepStatus::Pending),
        actions: soft(v, "actions").unwrap_or_else(StepActions::default),
        refusal_note: text(v, "refusalNote"),
        note: text(v, "note"),
        issues: soft(v, "issues").unwrap_or_default(),
        detail: soft(v, "detail"),
        weighs_from_g: soft(v, "weighsFromG"),
        water_g: soft(v, "waterG"),
        target_met: soft(v, "targetMet").unwrap_or_default(),
        result: soft(v, "result"),
    }
}

/// [`recipe_relay_read`] over JSON: the hub's fields in, a
/// [`RecipeRelayFields`] out.
///
/// # Errors
/// The input isn't JSON.
pub fn recipe_relay_read_json(input_json: &str) -> Result<String, String> {
    let fields: Value = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&recipe_relay_read(&fields)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::ResolveCup;
    use crate::recipe::StepKindName;
    use crate::recipe_view::{ViewUnits, recipe_armed_view};

    /// An armed drink's fields as a hub sends them.
    fn fields() -> Value {
        let record = json!({
            "v": 1, "id": "recipe:d", "name": "Example drink", "createdAt": 1, "updatedAt": 1, "pinRank": 0,
            "steps": [
                {"id": "s_shot0001", "kind": "shot", "profile": {"type": "profile", "id": "p", "name": "Example"}, "doseG": 18},
                {"id": "s_steam001", "kind": "steam", "milkG": 130}
            ]
        });
        let run = recipe_armed_view(
            &RecipeDoc::from_value(record.clone()).unwrap(),
            &ResolveCup::default(),
            &ViewUnits::default(),
            Some("run:one".into()),
        );
        json!({
            "recipeMenu": crate::recipe_hub_menu(&[record]),
            "recipeRun": run,
            "lastRun": {"id": "run:zero", "view": run},
            "pickLock": {"reason": "steam", "note": "Finish steaming first"},
        })
    }

    #[test]
    fn an_older_hub_has_no_menu_and_a_new_one_with_no_recipes_an_empty_one() {
        assert_eq!(recipe_relay_read(&json!({})), RecipeRelayFields::default());
        let null =
            json!({"recipeMenu": null, "recipeRun": null, "lastRun": null, "pickLock": null});
        assert_eq!(recipe_relay_read(&null), RecipeRelayFields::default());
        let empty = recipe_relay_read(&json!({"recipeMenu": []}));
        assert_eq!(empty.recipe_menu, Some(vec![]));
    }

    /// An end no date can name is one the hub doesn't know; the run stays.
    #[test]
    fn a_last_runs_end_is_a_time_or_unknown() {
        for (sent, read) in [
            (json!(1), Some(1)),
            (
                json!(8_640_000_000_000_000_u64),
                Some(8_640_000_000_000_000),
            ),
            (json!(8_640_000_000_000_001_u64), None),
            (json!(u64::MAX), None),
            (json!(0), None),
            (json!(-5), None),
            (json!("5"), None),
            (json!(null), None),
        ] {
            let mut f = fields();
            f["lastRun"]["endedAtMs"] = sent.clone();
            let last = recipe_relay_read(&f).last_run.expect("the run stays");
            assert_eq!(last.ended_at_ms, read, "{sent}");
        }
    }

    /// The lead and what it stands on: an older hub sends none, and a newer
    /// one's costs that value alone.
    #[test]
    fn the_lead_and_the_pour_are_optional() {
        let old = recipe_relay_read(&fields());
        let run = old.recipe_run.unwrap();
        assert_eq!((run.lead, run.waits_for_next), (None, false));
        assert_eq!(run.starting, None);
        let step = &run.steps[0];
        assert_eq!(
            (step.weighs_from_g, step.target_met, step.result),
            (None, false, None)
        );
        assert_eq!(step.water_g, None);
        assert_eq!(old.water_pour, None);
        // Nor does this hub say it when there is nothing to say.
        let text = fields().to_string();
        for key in [
            "lead",
            "waitsForNext",
            "starting",
            "weighsFromG",
            "targetMet",
            "result",
        ] {
            assert!(!text.contains(&format!("\"{key}\"")), "{key}");
        }

        let mut f = fields();
        f["recipeRun"]["lead"] = json!("weight");
        f["recipeRun"]["waitsForNext"] = json!(true);
        f["recipeRun"]["starting"] = json!("water");
        f["recipeRun"]["steps"][0]["waterG"] = json!(109.0);
        f["recipeRun"]["steps"][0]["result"] = json!({"weightG": 36.5, "seconds": 28.0});
        f["waterPour"] = json!({"targetG": 165.0, "addedG": 62.0, "source": "scale"});
        let read = recipe_relay_read(&f);
        let run = read.recipe_run.unwrap();
        assert_eq!(run.lead, Some(crate::RunLead::Weight));
        assert!(run.waits_for_next);
        assert_eq!(run.starting, Some(crate::MachineSession::Water));
        assert_eq!(run.steps[0].water_g, Some(109.0));
        assert_eq!(run.steps[0].result.unwrap().weight_g, Some(36.5));
        let pour = read.water_pour.unwrap();
        assert_eq!((pour.target_g, pour.added_g), (Some(165.0), Some(62.0)));
        assert_eq!(pour.source, Some(WaterPourSource::Scale));

        f["recipeRun"]["lead"] = json!("grind");
        f["waterPour"]["source"] = json!("float");
        f["waterPour"]["status"] = json!("later");
        let read = recipe_relay_read(&f);
        let run = read.recipe_run.unwrap();
        assert_eq!((run.lead, run.waits_for_next), (None, true));
        assert_eq!(run.steps[0].result.unwrap().seconds, Some(28.0));
        let pour = read.water_pour.unwrap();
        assert_eq!((pour.added_g, pour.status), (Some(62.0), None));
        assert_eq!(pour.source, Some(WaterPourSource::Estimate));
    }

    /// Ext F6: what a newer hub adds costs that value, not the run.
    #[test]
    fn a_newer_hubs_step_kind_is_drawn_from_its_envelope() {
        let mut f = fields();
        let step = &mut f["recipeRun"]["steps"][1];
        step["kind"] = json!("froth");
        step["glyph"] = json!("froth");
        step["detail"] = json!({"type": "froth", "content": {"level": 3}});
        step["ends"] = json!({"rule": {"type": "froth"}});
        step["status"] = json!("resting");
        f["recipeRun"]["weighsOn"] = json!("bottomScale");
        f["recipeMenu"][0]["needs"] = json!(["de1", "frother"]);
        f["pickLock"]["reason"] = json!("frothing");
        let read = recipe_relay_read(&f);

        let run = read.recipe_run.unwrap();
        assert_eq!((run.phase, run.steps.len()), (RunPhase::Armed, 2));
        assert_eq!(run.steps[0].kind, Some(StepKindName::Shot), "untouched");
        let step = &run.steps[1];
        assert_eq!((step.kind, step.glyph.as_str()), (None, UNKNOWN_GLYPH));
        assert_eq!(step.primary.as_deref(), Some("130 g milk"));
        assert_eq!((step.number, step.status), (2, StepStatus::Pending));
        assert_eq!(step.detail, None);
        assert_eq!(read.recipe_menu.unwrap()[0].needs, [DeviceRole::De1]);
        let lock = read.pick_lock.unwrap();
        assert_eq!(lock.note, "Finish steaming first", "still locked");
    }

    /// A phase of a newer hub's: the run and its steps show, as does the last
    /// run, and nothing is offered on them.
    #[test]
    fn a_newer_hubs_phase_shows_the_run_with_nothing_to_do() {
        let mut f = fields();
        let offered =
            json!({"next": true, "skip": true, "back": true, "redo": true, "markDone": true});
        for run in ["/recipeRun", "/lastRun/view"] {
            let run = f.pointer_mut(run).unwrap();
            run["phase"] = json!("composting");
            run["steps"][0]["actions"] = offered.clone();
            run["brew"] = json!({"method": "pourover", "doseG": 16.2, "doseFrom": "scale",
                "waterG": 270, "factor": 1.08});
            run["detachOffer"] = json!({"runId": "run:zero", "stepId": "s_shot0001", "untilMs": 5});
        }
        let read = recipe_relay_read(&f);
        for run in [read.recipe_run.unwrap(), read.last_run.unwrap().view] {
            assert_eq!(
                (run.phase, run.steps.len(), run.recipe_name.as_str()),
                (RunPhase::Unknown, 2, "Example drink")
            );
            assert_eq!(run.steps[0].kind, Some(StepKindName::Shot));
            assert_eq!(run.steps[0].actions, StepActions::default());
            assert_eq!(run.detach_offer, None);
            assert_eq!(run.brew.map(|b| b.dose_g), Some(16.2));
        }
    }

    /// What goes first when a recipe is too big for the message, at the
    /// limit itself; the lock and the snapshot around it always go out.
    #[test]
    fn oversized_fields_give_up_the_last_run_then_long_texts() {
        let mut big: RecipeRelayFields = serde_json::from_value(fields()).unwrap();
        // Quotes, which the message escapes twice, and characters of 3 bytes.
        let long = "\"\u{2615}".repeat(2_000);
        let run = big.recipe_run.as_mut().unwrap();
        run.steps[0].body = Some(long.clone());
        let whole = big.message_bytes();
        let snapshot = json!({ "snapshot": serde_json::to_string(&big).unwrap() }).to_string();
        assert_eq!(snapshot.len(), whole + r#"{"snapshot":}"#.len());
        assert_eq!(big.clone().fitted(whole), big, "at the limit");

        let no_last = RecipeRelayFields {
            last_run: None,
            ..big.clone()
        };
        assert_eq!(big.clone().fitted(whole - 1), no_last);
        assert_eq!(big.clone().fitted(no_last.message_bytes()), no_last);

        let cut = big.clone().fitted(no_last.message_bytes() - 1);
        let run = cut.recipe_run.as_ref().unwrap();
        let body = run.steps[0].body.as_ref().unwrap();
        assert_eq!(body.chars().count(), CUT_TEXT_CHARS + 1);
        assert!(body.ends_with('\u{2026}'));
        assert_eq!(run.steps[1], no_last.recipe_run.as_ref().unwrap().steps[1]);
        assert_eq!(cut.recipe_menu, big.recipe_menu);

        // Too many steps for any text to matter, in the run and the menu.
        let step = run.steps[0].clone();
        big.recipe_run.as_mut().unwrap().steps = vec![step; 2_000];
        let row = &mut big.recipe_menu.as_mut().unwrap()[0];
        row.chain = vec![row.chain[0].clone(); 20_000];
        let fitted = big.clone().fitted(RECIPE_FIELDS_MAX_BYTES);
        assert!(fitted.message_bytes() <= RECIPE_FIELDS_MAX_BYTES);
        assert_eq!(fitted.recipe_run, None);
        assert_eq!(fitted.recipe_menu.as_ref().unwrap().len(), 1, "to pick it");
        assert_eq!(fitted.pick_lock, big.pick_lock);
        let least = big.fitted(200);
        assert_eq!(least.recipe_menu, Some(vec![]));
        assert!(least.pick_lock.is_some() && least.message_bytes() <= 200);
    }

    /// Any one value replaced by something this build can't read never fails
    /// the read, never changes another field, and never unlocks.
    #[test]
    fn no_single_value_breaks_the_read() {
        fn paths(v: &Value, at: &str, out: &mut Vec<String>) {
            out.push(at.to_owned());
            match v {
                Value::Object(o) => o
                    .iter()
                    .for_each(|(k, v)| paths(v, &format!("{at}/{k}"), out)),
                Value::Array(a) => a
                    .iter()
                    .enumerate()
                    .for_each(|(i, v)| paths(v, &format!("{at}/{i}"), out)),
                _ => {}
            }
        }
        let f = fields();
        let whole = recipe_relay_read(&f);
        let mut all = Vec::new();
        paths(&f, "", &mut all);
        assert!(all.len() > 100, "{}", all.len());
        for path in all.iter().filter(|p| !p.is_empty()) {
            for odd in [json!("odd"), json!({"odd": 1}), json!([-1]), Value::Null] {
                let mut changed = f.clone();
                *changed.pointer_mut(path).unwrap() = odd.clone();
                let read = recipe_relay_read(&changed);
                if !path.starts_with("/recipeRun") {
                    assert_eq!(read.recipe_run, whole.recipe_run, "{path} = {odd}");
                }
                if !path.starts_with("/lastRun") {
                    assert_eq!(read.last_run, whole.last_run, "{path} = {odd}");
                }
                if path != "/pickLock" {
                    assert!(read.pick_lock.is_some(), "{path} = {odd}");
                }
                // Within the run, only its recipe's id and its steps drop it.
                if path.starts_with("/recipeRun/steps/") {
                    assert_eq!(read.recipe_run.unwrap().steps.len(), 2, "{path} = {odd}");
                }
            }
        }
    }

    #[test]
    fn a_hub_that_doesnt_know_the_time_relays_its_clock_as_it_is() {
        let clock = RunClock {
            elapsed_ms: 5_000,
            at_ms: 0,
            running: true,
        };
        assert_eq!(settled_clock(clock, None), clock);
    }
}
