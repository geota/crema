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
use crate::recipe::{RecipeEntry, StepGroup};
use crate::recipe_lists::RECIPE_MENU_MAX;
use crate::recipe_pick::{PickLock, PickLockReason, RunEffect};
use crate::recipe_rules::{EndRule, StepEnd};
use crate::recipe_view::{
    ClockCounts, RecipePage, RecipeRunView, RunClock, StepActions, StepClock, StepStatus, StepView,
    UNKNOWN_GLYPH, recipe_needs,
};

/// Anchors closer than this are the same one: the hub reads its monotonic and
/// wall clocks one after the other on every tick, so they jitter.
const ANCHOR_SLACK_MS: u64 = 1_000;

/// The hub's last closed run.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecipeLastRun {
    /// `run:<uuid-v7>`.
    pub id: String,
    /// Its view as it closed: phase `Done`, or `Ended` for a partial run.
    pub view: RecipeRunView,
}

/// The recipe fields of the hub's config snapshot. The hub embeds them as
/// they are, under these names.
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
        Some(RecipeEntry::Doc(doc)) => {
            (!recipe_needs(&doc).contains(&DeviceRole::De1)).then(|| {
                format!(
                    "That recipe doesn\u{2019}t use the machine, so it can only be picked on {hub}"
                )
            })
        }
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
/// `recipeRun`, `lastRun` and `pickLock`, as received. What this build can't
/// read is dropped at the smallest level it can be: a step of an unknown kind
/// keeps its words and shows as "made on a newer Crema"; a run is dropped
/// only without its recipe, its steps or a phase this build knows. A lock
/// always stays a lock.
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
            })
        }),
        pick_lock: fields
            .get("pickLock")
            .filter(|l| l.is_object())
            .map(read_lock),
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
    if let Ok(view) = serde_json::from_value(v.clone()) {
        return Some(view);
    }
    Some(RecipeRunView {
        run_id: text(v, "runId"),
        recipe_id: text(v, "recipeId")?,
        recipe_name: text(v, "recipeName").unwrap_or_default(),
        phase: soft(v, "phase")?,
        page: soft(v, "page").unwrap_or(RecipePage::Espresso),
        weighs_on: soft(v, "weighsOn").unwrap_or_default(),
        scale_note: soft(v, "scaleNote"),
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
        start_note: text(v, "startNote"),
        armed_by: soft(v, "armedBy"),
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
    use crate::recipe::StepKindName;
    use crate::recipe_view::{RunPhase, ViewUnits, recipe_armed_view};
    use crate::{RecipeDoc, ResolveCup};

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
        f["lastRun"]["view"]["phase"] = json!("composting");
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
        assert_eq!(read.last_run, None, "no phase to draw it in");
        let lock = read.pick_lock.unwrap();
        assert_eq!(lock.note, "Finish steaming first", "still locked");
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
                // Within the run, only its own name, phase and steps drop it.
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
