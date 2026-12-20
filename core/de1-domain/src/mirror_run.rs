//! A remote's copy of a recipe run on its hub (`recipes-unified.md` §4.3,
//! §7.1). A remote runs no recipe, but its history keeps copies of the
//! hub's shots, so it keeps the run they belong to as well:
//!
//! - **A shot's copy names its run and step** ([`mirror_shot_ref`]), read
//!   from the hub's run as the shot starts.
//! - **The run's record** ([`mirror_run_record`]) comes from the view the
//!   hub relays once the run has closed. That view stays in the snapshot
//!   until the next run closes, so a remote that was away still gets it.
//!
//! Both name the run by an id of this device's own ([`mirror_run_id`]), as a
//! shot's copy has: the record says less than the hub's, so merging a
//! remote's backup into the hub must never put it in the hub's place.
//!
//! The record is marked `mirror` and is history only: nothing here debits a
//! bag, arms a recipe or reaches the hub. The recipe isn't relayed, so the
//! record keeps its id and name in its place, and the history leaves out
//! what each step asked.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::recipe::{RecipeEntry, StepKindName};
use crate::recipe_relay::{RecipeLastRun, recipe_relay_read};
use crate::recipe_run::end_reason;
use crate::recipe_view::{RecipeRunView, RunPhase, StepStatus, StepView};
use crate::run_record::{
    PartDetail, PartRecord, PartStatus, RunPart, RunRecord, RunRef, RunStatus,
};

/// A copy of one of the run's shots in this remote's history.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MirrorShot {
    /// The step it was pulled for, from its [`RunRef`].
    pub step_id: String,
    /// Its row's id here, not the hub's.
    pub shot_id: String,
}

/// The id of a remote's copy of the hub's run `hub_run_id`: the same each
/// time, and never the hub's.
#[must_use]
pub fn mirror_run_id(hub_run_id: &str) -> String {
    format!("mirror:{hub_run_id}")
}

/// The run (by its copy's id) and step a shot starting now on the hub is for: the first Shot
/// step still to do, as the hub counts it (§3.9). `None` when no run is open
/// or it has no such step.
#[must_use]
pub fn mirror_shot_ref(run: &RecipeRunView) -> Option<RunRef> {
    if !matches!(
        run.phase,
        RunPhase::Armed | RunPhase::Running | RunPhase::Paused
    ) {
        return None;
    }
    let i = run.steps.iter().position(|s| {
        s.kind == Some(StepKindName::Shot)
            && matches!(s.status, StepStatus::Pending | StepStatus::Current)
    })?;
    Some(RunRef {
        run_id: mirror_run_id(run.run_id.as_deref().filter(|id| !id.trim().is_empty())?),
        step_id: run.steps[i].id.clone(),
        step_no: u32::try_from(i + 1).ok()?,
        step_count: u32::try_from(run.steps.len()).ok()?,
    })
}

/// The record of the hub's closed run `last`, with this remote's copies of
/// its `shots` in the order they were pulled: a step's last one is its
/// result, as after a Redo on the hub.
///
/// `seen_at_ms` is this device's wall clock, for a hub that doesn't say when
/// the run ended. A later call with another shot makes a newer version of
/// the same record, and the same call makes the same record, so writing it
/// again is safe.
///
/// `None` for a view that isn't a closed run's.
#[must_use]
pub fn mirror_run_record(
    last: &RecipeLastRun,
    shots: &[MirrorShot],
    seen_at_ms: u64,
) -> Option<RunRecord> {
    let view = &last.view;
    let status = match view.phase {
        RunPhase::Done => RunStatus::Complete,
        RunPhase::Ended => RunStatus::Partial,
        RunPhase::Armed
        | RunPhase::Running
        | RunPhase::Paused
        | RunPhase::Parked
        | RunPhase::Unknown => return None,
    };
    if last.id.trim().is_empty() {
        return None;
    }
    let ended = last.ended_at_ms.unwrap_or(seen_at_ms);
    let wall = |ms: u64| i64::try_from(ms).unwrap_or(i64::MAX);
    let parts: Vec<RunPart> = view.steps.iter().map(|s| part(s, shots)).collect();
    Some(RunRecord {
        id: mirror_run_id(&last.id),
        recipe_id: view.recipe_id.clone(),
        recipe_name: view.recipe_name.clone(),
        recipe: RecipeEntry::Opaque(json!({"id": view.recipe_id, "name": view.recipe_name})),
        drinker: None,
        started_at: wall(ended.saturating_sub(view.clock.elapsed_ms)),
        ended_at: Some(wall(ended)),
        end_reason: (status == RunStatus::Complete).then(|| end_reason::DONE.to_owned()),
        status,
        parts,
        summary_shot_id: None,
        resolved_brew: None,
        summary_brew_live: false,
        measured: Vec::new(),
        mirror: true,
        // The store keeps the later version: the one that knows more shots, a
        // redone step's second one too.
        updated_at: wall(ended.saturating_add(shots.len() as u64)),
        extra: Map::new(),
    })
}

fn part(step: &StepView, shots: &[MirrorShot]) -> RunPart {
    let status = match step.status {
        StepStatus::Done => PartStatus::Done,
        StepStatus::Redone => PartStatus::Redone,
        StepStatus::Skipped => PartStatus::Skipped,
        StepStatus::Unconfirmed => PartStatus::Unconfirmed,
        StepStatus::Pending | StepStatus::Current | StepStatus::NotRun => PartStatus::NotRun,
    };
    let detail = match step.kind {
        Some(StepKindName::Shot) => PartDetail::Shot {
            shot_id: shots
                .iter()
                .rfind(|s| s.step_id == step.id)
                .map(|s| s.shot_id.clone()),
            previous_profile: false,
        },
        Some(StepKindName::Steam) => PartDetail::Steam {
            target_g: None,
            weighed_g: None,
            set_s: None,
            ran_s: None,
            time_source: None,
            milk: None,
            finish_c: None,
            finish_measured_c: None,
            vessel_id: None,
        },
        Some(StepKindName::Water) => PartDetail::Water {
            asked_g: None,
            basis: None,
            measured_g: None,
            source: None,
            temp_c: None,
        },
        // A hand step, or one made on a newer Crema: its words.
        _ => PartDetail::Manual {
            title: Some(step.label.clone()),
            target: None,
            reached_g: None,
            took_s: None,
        },
    };
    RunPart::Known(PartRecord {
        step_id: step.id.clone(),
        status,
        measured: Vec::new(),
        detail,
        extra: Map::new(),
    })
}

/// [`mirror_shot_ref`] over JSON: the hub's recipe fields as received
/// (`{ recipeRun }`) in, a [`RunRef`] or `null` out.
///
/// # Errors
/// The input isn't JSON.
pub fn mirror_shot_ref_json(input_json: &str) -> Result<String, String> {
    let fields: Value = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    let run = recipe_relay_read(&fields).recipe_run;
    to_json(&run.as_ref().and_then(mirror_shot_ref))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Input {
    last_run: Value,
    shots: Vec<MirrorShot>,
    seen_at_ms: u64,
}

/// [`mirror_run_record`] over JSON: `{ lastRun, shots, seenAtMs }`, `lastRun`
/// as received, in; the record for the history store, or `null`, out.
///
/// # Errors
/// Malformed input. A `lastRun` this build can't read is a `null`.
pub fn mirror_run_record_json(input_json: &str) -> Result<String, String> {
    let i: Input = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    let last = recipe_relay_read(&json!({ "lastRun": i.last_run })).last_run;
    to_json(&last.and_then(|l| mirror_run_record(&l, &i.shots, i.seen_at_ms)))
}

fn to_json(v: &impl Serialize) -> Result<String, String> {
    serde_json::to_string(v).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        RecipeDoc, RecipeRun, RunAction, RunActionKind, RunArm, RunDetailRecipe, RunEvent, RunNow,
        ViewUnits, run_detail_view, run_row_view,
    };

    fn now(ms: u64) -> RunNow {
        RunNow {
            mono_ms: ms,
            wall_ms: 1_796_000_000_000 + ms,
        }
    }

    /// A run on the hub: the first hand step done, the rest as `then` says.
    /// Its own record, and the last run it relays.
    fn closed_on_the_hub(then: RunActionKind) -> (RunRecord, RecipeLastRun) {
        let doc = RecipeDoc::from_value(json!({
            "v": 1, "id": "recipe:d", "name": " Example drink ", "createdAt": 1, "updatedAt": 1,
            "steps": [
                {"id": "s_grind001", "kind": "instruction", "text": "Grind"},
                {"id": "s_water001", "kind": "water", "amount": {"mode": "grams", "value": 100}},
                {"id": "s_shot0001", "kind": "shot", "profile": {"type": "profile", "id": "p", "name": "Example"}},
                {"id": "s_steam001", "kind": "steam", "milkG": 130}
            ]
        }))
        .unwrap();
        let mut run = RecipeRun::arm(doc, RunArm::default(), "run:one".into(), now(1_000));
        let mut at = 10_000;
        let mut closed = None;
        for action in [RunActionKind::Start, RunActionKind::Next, then, then, then] {
            let step_id = run
                .current_index()
                .map(|i| run.doc().steps[i].id.clone())
                .filter(|_| action != RunActionKind::Start);
            let act = RunAction {
                run_id: "run:one".into(),
                step_id,
                action,
            };
            closed = run.action(&act, now(at)).into_iter().find_map(|e| match e {
                RunEvent::Closed(c) => Some(c.record),
                _ => None,
            });
            if closed.is_some() {
                break;
            }
            at += 20_000;
        }
        let last = run.last_run().expect("a run that uses the DE1 is relayed");
        (closed.expect("closed"), (*last).clone())
    }

    /// What the remote can know is what the hub recorded: which recipe, when,
    /// how it ended and what became of each step. Under an id of its own: the
    /// store keeps the later version of an id, and the hub's record must stay.
    #[test]
    fn the_copy_agrees_with_the_hubs_own_record() {
        for (then, status) in [
            (RunActionKind::Skip, RunStatus::Complete),
            (RunActionKind::End, RunStatus::Partial),
        ] {
            let (hub, last) = closed_on_the_hub(then);
            assert_eq!(hub.status, status);
            // As it arrives: over the wire, through the remote's reader.
            let wire = json!({"lastRun": last, "shots": [], "seenAtMs": 5});
            let text = mirror_run_record_json(&wire.to_string()).unwrap();
            let copy = RunRecord::from_value(serde_json::from_str(&text).unwrap()).unwrap();
            assert!(copy.mirror && !hub.mirror);
            assert_eq!(
                (&copy.recipe_id, &copy.recipe_name, &copy.status),
                (&hub.recipe_id, &hub.recipe_name, &hub.status)
            );
            assert_eq!(copy.id, mirror_run_id(&hub.id));
            assert_ne!(copy.id, hub.id);
            assert_eq!(
                (copy.started_at, copy.ended_at),
                (hub.started_at, hub.ended_at)
            );
            let steps = |r: &RunRecord| -> Vec<_> {
                r.parts
                    .iter()
                    .map(|p| match p {
                        RunPart::Known(p) => (p.step_id.clone(), p.status),
                        RunPart::Unknown(v) => panic!("{v}"),
                    })
                    .collect()
            };
            assert_eq!(steps(&copy), steps(&hub));
        }
    }

    /// The store keeps the later `updated_at`, so a shot's copy that is
    /// stored after the record still gets in, a redone step's too.
    #[test]
    fn a_later_shot_makes_a_later_version() {
        let (_, last) = closed_on_the_hub(RunActionKind::Skip);
        let shot = |id: &str| MirrorShot {
            step_id: "s_shot0001".into(),
            shot_id: id.into(),
        };
        let at = |shots: &[MirrorShot]| mirror_run_record(&last, shots, 5).unwrap();
        let (none, one, two) = (at(&[]), at(&[shot("a")]), at(&[shot("a"), shot("b")]));
        assert!(none.updated_at < one.updated_at && one.updated_at < two.updated_at);
        assert_eq!(at(&[shot("a")]), one);
    }

    /// The hub's recipe isn't in this device's library, which says nothing
    /// about it: not that it was deleted, and there is nothing to make again.
    #[test]
    fn history_never_calls_the_hubs_recipe_deleted() {
        let (hub, last) = closed_on_the_hub(RunActionKind::Skip);
        let copy = mirror_run_record(&last, &[], 5).unwrap();
        let library: [RunDetailRecipe; 0] = [];
        let units = ViewUnits::default();
        let row = json!({"id": "shot-a"});
        for (run, says) in [(&hub, true), (&copy, false)] {
            let view = run_detail_view(run, &[], Some(&library), &units);
            assert_eq!(view.deleted, says);
            assert_eq!(view.make_again, None);
            let tags = run_row_view(&row, run, Some(&library), &units).tags;
            assert_eq!(tags.iter().any(|t| t.text == "recipe deleted"), says);
        }
    }
}
